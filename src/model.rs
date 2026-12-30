//! Models and pictures: `.mdt`, a list of `.mdl` models and `.tga` pictures (`.pac` ones with pictures alone too).
use anyhow::{ensure, Context, Result};

pub fn u16_at(d: &[u8], at: usize) -> Result<u16> {
    d.get(at..).and_then(|d| d.first_chunk()).map(|b| u16::from_le_bytes(*b)).context("the data ends too early")
}
pub fn u32_at(d: &[u8], at: usize) -> Result<u32> {
    d.get(at..).and_then(|d| d.first_chunk()).map(|b| u32::from_le_bytes(*b)).context("the data ends too early")
}
pub fn f32_at(d: &[u8], at: usize) -> Result<f32> {
    u32_at(d, at).map(f32::from_bits)
}

/// The files in a list: 16 bytes for each, its name and where it begins.
pub fn list(d: &[u8]) -> Result<Vec<(String, &[u8])>> {
    let name = |b: &[u8]| -> String { b.iter().take_while(|c| **c != 0).map(|c| char::from(*c)).collect() };
    let names = d.as_chunks::<16>().0.iter().map(|e| (name(&e[..12]), u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize));
    let all: Vec<_> = names.take_while(|e| e.0.is_ascii() && e.0.contains('.')).collect();
    ensure!(!all.is_empty(), "a list without files");
    let ends = all.iter().skip(1).map(|e| e.1).chain([d.len()]);
    all.iter().zip(ends).map(|((n, from), to)| Ok((n.clone(), d.get(*from..to).with_context(|| format!("{n} is not in its list"))?))).collect()
}

pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Targa as this game has it: also a kind of its own, with 256 colours of four bytes before 8-bit pixels.
pub fn tga(d: &[u8]) -> Result<Picture> {
    ensure!(d.len() > 18, "no picture");
    let (width, height) = (usize::from(u16_at(d, 12)?), usize::from(u16_at(d, 14)?));
    let (kind, bits) = (d[2], usize::from(d[16]));
    ensure!((1..=1024).contains(&width) && (1..=1024).contains(&height), "a picture of {width} by {height}");
    let colour = |c: &[u8]| -> Result<[u8; 4]> {
        Ok(match *c {
            [b, g, r, a] => [r, g, b, a],
            [b, g, r] => [r, g, b, 255],
            [lo, hi] => {
                let v = u16::from_le_bytes([lo, hi]);
                let part = |by: u16| ((v >> by & 31) * 8) as u8;
                [part(10), part(5), part(0), if v >> 15 == 1 { 255 } else { 0 }]
            }
            [v] => [v, v, v, 255],
            _ => anyhow::bail!("a picture of {bits} bits"),
        })
    };
    let own = kind == 2 && bits == 8;
    let (mut at, first, count, wide) = match () {
        _ if own => (18, 0, 256, 4),
        _ if d[1] != 0 => (18 + usize::from(d[0]), usize::from(u16_at(d, 3)?), usize::from(u16_at(d, 5)?), usize::from(d[7]).div_ceil(8)),
        _ => (18 + usize::from(d[0]), 0, 0, 0),
    };
    let mut palette = vec![];
    for _ in 0..count {
        palette.push(colour(d.get(at..at + wide).context("a picture without its colours")?)?);
        at += wide;
    }
    let n = bits.div_ceil(8);
    let pixel = |at: &mut usize| -> Result<[u8; 4]> {
        let c = d.get(*at..*at + n).context("a picture ends too early")?;
        *at += n;
        if palette.is_empty() {
            colour(c)
        } else {
            palette.get(usize::from(c[0]).wrapping_sub(first)).copied().context("no such colour")
        }
    };
    let mut all: Vec<[u8; 4]> = Vec::with_capacity(width * height);
    while all.len() < width * height {
        let run = if kind >= 8 { *d.get(at).context("a picture ends too early")? } else { 0 };
        at += usize::from(kind >= 8);
        let long = usize::from(run & 127) + 1;
        if run & 128 != 0 {
            let c = pixel(&mut at)?;
            all.extend(std::iter::repeat_n(c, long));
        } else {
            for _ in 0..long {
                all.push(pixel(&mut at)?);
            }
        }
    }
    all.truncate(width * height);
    if d[17] & 32 == 0 {
        all = all.chunks(width).rev().flatten().copied().collect();
    }
    Ok(Picture { width, height, rgba: all.into_flattened() })
}

pub fn png(p: &Picture) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, p.width as u32, p.height as u32);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()?.write_image_data(&p.rgba)?;
    Ok(out)
}

/// Where a model's parts are counted from.
const BASE: usize = 0xa94;
/// The first word of a model that is of a part, and that of how many names of pictures there are.
const PARTS: usize = 2;
const NAMES: usize = 164;
/// The last part a model of a fighter has of its own; the 17 after 66 hide the joints.
pub const PLAIN: usize = 62;
pub const JOINTS: usize = 65;

/// Faces of one part with one picture.
pub struct Group {
    pub part: usize,
    pub picture: usize,
    /// How it is seen through, by the disc's numbers: 0 to 2 not at all.
    pub clear: [u16; 2],
    pub points: Vec<Point>,
    pub faces: Vec<[u32; 3]>,
}
#[derive(Clone, Copy, PartialEq)]
pub struct Point {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// 0 to 1; white where the disc has none.
    pub colour: [f32; 4],
}

/// The parts of a model that `wanted` picks, and the names of its pictures.
pub fn mdl(d: &[u8], wanted: impl Fn(usize) -> bool) -> Result<(Vec<Group>, Vec<String>)> {
    let names = u32_at(d, NAMES * 4)? as usize;
    ensure!(names <= 126, "{names} pictures on a model");
    let name = |n: usize| {
        let at = (NAMES + 1 + 4 * n) * 4;
        let b = d.get(at..at + 16).context("a model without its names")?;
        Ok(b.iter().take_while(|c| **c != 0).map(|c| char::from(*c)).collect())
    };
    let names = (0..names).map(name).collect::<Result<Vec<String>>>()?;
    let mut groups = vec![];
    for part in (0..NAMES - PARTS).filter(|p| wanted(*p)) {
        let at = u32_at(d, (PARTS + part) * 4)?;
        if at != u32::MAX {
            groups.extend(read(d, BASE + at as usize, part).with_context(|| format!("part {part}"))?);
        }
    }
    Ok((groups, names))
}

fn read(d: &[u8], at: usize, part: usize) -> Result<Vec<Group>> {
    let word = |k: usize| u32_at(d, at + 4 * k).map(|w| at + w as usize);
    // (the first is a count)
    let materials = u32_at(d, at)? as usize;
    ensure!(materials <= 256, "{materials} materials");
    let [strips, points, normals, colours, uvs, end] = [word(1)?, word(2)?, word(3)?, word(4)?, word(5)?, word(6)?];
    ensure!(strips <= points && points <= normals && normals <= colours && colours <= uvs && uvs <= end && end <= d.len(), "a part in disorder");
    let count = (normals - points) / 12;
    let floats = |at: usize, n: usize, size: usize| -> Result<Vec<f32>> { (0..size).map(|k| f32_at(d, at + (n * size + k) * 4)).collect() };
    let plain = colours - normals < count * 12;
    let painted = uvs - colours >= count * 16;
    let mut all = Vec::with_capacity(count);
    for n in 0..count {
        let three = |v: Vec<f32>| [v[0], v[1], v[2]];
        let uv = floats(uvs, n, 2)?;
        all.push(Point {
            pos: three(floats(points, n, 3)?),
            normal: if plain { [0.; 3] } else { three(floats(normals, n, 3)?) },
            uv: [uv[0], uv[1]],
            colour: if painted { floats(colours, n, 4)?.try_into().map(|c: [f32; 4]| c.map(|c| c / 255.)).unwrap_or([1.; 4]) } else { [1.; 4] },
        });
    }
    let mut at_strip = strips;
    let mut next = || -> Result<usize> {
        let v = u16_at(d, at_strip)?;
        at_strip += 2;
        Ok(usize::from(v))
    };
    let mut groups = vec![];
    for m in 0..materials {
        let m = at + 28 + 36 * m;
        let mut g = Group { part, picture: usize::from(u16_at(d, m)?), clear: [u16_at(d, m + 4)?, u16_at(d, m + 6)?], points: vec![], faces: vec![] };
        let mut place = vec![u32::MAX; count];
        for _ in 0..u16_at(d, m + 32)? {
            let strip = (0..next()?).map(|_| next()).collect::<Result<Vec<_>>>()?;
            ensure!(strip.iter().all(|i| *i < count), "a face without its points");
            for (k, w) in strip.windows(3).enumerate() {
                let face = if k % 2 == 0 { [w[0], w[1], w[2]] } else { [w[1], w[0], w[2]] };
                if face[0] == face[1] || face[1] == face[2] || face[0] == face[2] {
                    continue;
                }
                g.faces.push(face.map(|i| {
                    if place[i] == u32::MAX {
                        place[i] = g.points.len() as u32;
                        g.points.push(all[i]);
                    }
                    place[i]
                }));
            }
        }
        if !g.faces.is_empty() {
            groups.push(g);
        }
    }
    Ok(groups)
}

/// The pack's own file of a model: how many pictures and groups, then of each group its picture, its part and how it is
/// seen through (two numbers), and how many points and faces, all as words; each group's points (place, normal, place on the
/// picture, colour, and which joint: 13 numbers) and faces; and each picture's size in bytes and PNG.
pub fn file(groups: &[Group], joint: impl Fn(&Group, usize) -> usize, pictures: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![];
    let mut words = |all: &[usize]| all.iter().for_each(|w| out.extend((*w as u32).to_le_bytes()));
    words(&[pictures.len(), groups.len()]);
    for g in groups {
        words(&[g.picture, g.part, usize::from(g.clear[0]), usize::from(g.clear[1]), g.points.len(), g.faces.len()]);
    }
    for g in groups {
        for (n, p) in g.points.iter().enumerate() {
            let floats = p.pos.iter().chain(&p.normal).chain(&p.uv).chain(&p.colour);
            floats.for_each(|f| out.extend(f.to_le_bytes()));
            out.extend((joint(g, n) as u32).to_le_bytes());
        }
        g.faces.iter().flatten().for_each(|i| out.extend(i.to_le_bytes()));
    }
    for p in pictures {
        out.extend((p.len() as u32).to_le_bytes());
        out.extend(p);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn pictures_of_both_kinds() {
        // two colours, bottom row first, in runs
        let mut d = vec![0, 1, 9, 0, 0, 2, 0, 24, 0, 0, 0, 0, 2, 0, 2, 0, 8, 0];
        d.extend([1, 2, 3, 4, 5, 6, 0x81, 1, 0x01, 0, 1]);
        let p = tga(&d).unwrap();
        assert_eq!(p.rgba, [[3, 2, 1, 255], [6, 5, 4, 255], [6, 5, 4, 255], [6, 5, 4, 255]].concat());
        assert!(tga(&d[..d.len() - 1]).is_err());
        let mut own = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 8, 32];
        own.extend((0..256).flat_map(|n| [n as u8, 0, 9, 128]));
        own.push(7);
        assert_eq!(tga(&own).unwrap().rgba, [9, 0, 7, 128]);
    }
    #[test]
    fn a_strip_is_faces_all_turned_one_way() {
        let mut d = vec![0; BASE];
        d[4 * PARTS..BASE].fill(0xff);
        d[4 * NAMES..4 * NAMES + 4].copy_from_slice(&1u32.to_le_bytes());
        d[4 * PARTS..4 * PARTS + 4].copy_from_slice(&0u32.to_le_bytes());
        let (strips, points) = (28 + 36, 28 + 36 + 12);
        let ends = [1, strips, points, points + 48, points + 96, points + 96, points + 128];
        ends.iter().for_each(|w| d.extend((*w as u32).to_le_bytes()));
        let mut material = [0; 36];
        material[32] = 1;
        d.extend(material);
        [4u16, 0, 1, 2, 3, 0].iter().for_each(|i| d.extend(i.to_le_bytes()));
        (0..32).for_each(|n| d.extend((n as f32).to_le_bytes()));
        let (g, names) = mdl(&d, |_| true).unwrap();
        assert_eq!((g.len(), names.len(), g[0].part), (1, 1, 0));
        assert_eq!(g[0].faces, [[0, 1, 2], [2, 1, 3]]);
        assert_eq!(g[0].points[3].pos, [9., 10., 11.]);
        assert!(mdl(&d[..d.len() - 4], |_| true).is_err());
    }
}
