//! What fighters do: `.pac` files with their motions and what those hit, and the tables of the program.
//!
//! Motions have numbers over all lists: 0 on the common ones of who is hit, 0x100 on how everybody walks, jumps and
//! guards, 0x200 on common blows, 0x300 on the fighter's own.
use crate::model::{f32_at, u16_at, u32_at};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Name, the disc's number, and where in the tables their walk and jumps and their blows are.
pub const FIGHTERS: [(&str, u8, usize, usize); 25] = [
    ("Ryu", 0x0c, 0x356e68, 0x3565b0),
    ("Ken", 0x0d, 0x3582e0, 0x357428),
    ("Chun-Li", 0x0e, 0x358f30, 0x3584c8),
    ("Zangief", 0x0f, 0x35ae50, 0x3591d8),
    ("Guile", 0x09, 0x354b10, 0x354120),
    ("Dhalsim", 0x0a, 0x355870, 0x3554c0),
    ("Blanka", 0x10, 0x35b9d8, 0x35b328),
    ("Sakura", 0x1e, 0x3625c0, 0x361f60),
    ("Vega", 0x11, 0x35cae0, 0x35c348),
    ("Sagat", 0x16, 0x35e598, 0x35db98),
    ("M. Bison", 0x15, 0x35d6d0, 0x35d028),
    ("Skullomania", 0x06, 0x352790, 0x3520c8),
    ("Hokuto", 0x01, 0x34d4d8, 0x34cee8),
    ("Kairi", 0x00, 0x34c218, 0x34ba70),
    ("Nanase", 0x02, 0x34ed28, 0x34dbd8),
    ("Doctrine Dark", 0x03, 0x34f4e8, 0x34ef18),
    ("Pullum Purna", 0x04, 0x350f90, 0x34fb40),
    ("Cracker Jack", 0x08, 0x353f10, 0x3536f8),
    ("Garuda", 0x0b, 0x355f40, 0x355b78),
    ("Shadow Geist", 0x07, 0x353060, 0x352a18),
    ("Sharon", 0x05, 0x351e20, 0x3514f8),
    ("Darun Mister", 0x17, 0x360000, 0x35e7c8),
    ("Vulcano Rosso", 0x18, 0x360b08, 0x3604a8),
    ("Area", 0x19, 0x3615d0, 0x360d50),
    ("Ace", 0x1f, 0x363ea0, 0x362fa8),
];
/// The tables' address.
const TABLES: usize = 0x30_6f80;
/// What a blow takes: 73 rows of 34 bytes, first the score, then by how hard the fight is; this is the middle one.
const DAMAGE: (usize, usize, usize) = (0x36_6328, 34, 2 + 10);
/// How many motions the list of what they hit has room for, and those of each common list in it.
const SCRIPTS: usize = 448;
const COMMON: usize = 64;

struct Lists<'a> {
    data: &'a [u8],
    at: [usize; 3],
}
impl<'a> Lists<'a> {
    fn open(data: &'a [u8]) -> Result<Self> {
        Ok(Self { data, at: [u32_at(data, 0)? as usize, u32_at(data, 4)? as usize, u32_at(data, 8)? as usize] })
    }
}

/// Poses, each 20 times three numbers: the place, and 19 turns.
#[derive(Default)]
struct Poses {
    data: Vec<u8>,
    known: BTreeMap<Vec<u8>, usize>,
}
impl Poses {
    fn add(&mut self, d: &[u8], at: usize, long: bool) -> Result<usize> {
        let n = if long { 63 } else { 60 };
        let v = (0..n).map(|k| u16_at(d, at + 2 * k)).collect::<Result<Vec<_>>>()?;
        let v = if long {
            // (first how far the fighter goes meanwhile, which is no part of the pose)
            v[3..6].iter().copied().chain([0; 3]).chain(v[9..].iter().copied()).collect()
        } else {
            v
        };
        let bytes: Vec<u8> = v.iter().flat_map(|w| w.to_le_bytes()).collect();
        let next = self.known.len();
        let n = *self.known.entry(bytes.clone()).or_insert(next);
        if n == next {
            self.data.extend(bytes);
        }
        Ok(n)
    }
}

/// The motions of a list: `{"keys": [[ticks, pose]..], "next"}`, by their number in it. The ticks are those that lead to
/// the pose: the first one, at tick 0, always has one, and a motion of n ticks shows its last pose at n - 1. "way": how far
/// the fighter goes along each key, if it takes them anywhere.
fn clips(d: &[u8], list: usize, poses: &mut Poses) -> Result<BTreeMap<usize, Value>> {
    let mut all = BTreeMap::new();
    let mut end = usize::MAX;
    let mut n = 0;
    while 4 * n < end && list + 4 * n + 4 <= d.len() {
        let at = u32_at(d, list + 4 * n)? as usize;
        n += 1;
        // (the first motion's head, which may be longer than its last word, is no place)
        if at == 0 || list + at + 16 > d.len() {
            continue;
        }
        end = end.min(at);
        let at = list + at;
        let kind = |back: usize| at.checked_sub(back).map_or(Ok(0), |a| u32_at(d, a));
        let next = if kind(12)? == 0x0800_0002 {
            Some(kind(4)?)
        } else {
            if !matches!(kind(4)?, 0x0800_0000 | 0x0800_0001) {
                continue;
            }
            None
        };
        let flags = u32_at(d, at + 4)?;
        let (mut keys, mut way) = (vec![], vec![]);
        loop {
            let k = at + 8 + 8 * keys.len();
            let long = u32_at(d, k)?;
            if long == 0 {
                break;
            }
            ensure!(keys.len() < 1000, "a motion without an end");
            let pose = list + u32_at(d, k + 4)? as usize;
            keys.push(json!([long & 0xffff, poses.add(d, pose, flags & 1 != 0)?]));
            if flags & 1 != 0 {
                way.push([0, 2, 4].map(|n| u16_at(d, pose + n).map(|v| v as i16)).into_iter().collect::<Result<Vec<_>>>()?);
            }
        }
        if !keys.is_empty() {
            let mut motion = json!({"keys": keys, "next": next});
            if way.iter().flatten().any(|v| *v != 0) {
                motion["way"] = json!(way);
            }
            all.insert(n - 1, motion);
        }
    }
    Ok(all)
}

/// Balls: a place on a part, the part and the size.
fn balls(d: &[u8], at: usize, n: usize) -> Result<Vec<[i32; 5]>> {
    (0..n)
        .map(|k| {
            let at = at + 8 * k;
            let axis = |k: usize| u16_at(d, at + 2 * k).map(|v| i32::from(v as i16));
            let [part, size] = u16_at(d, at + 6)?.to_le_bytes();
            Ok([axis(0)?, axis(1)?, axis(2)?, part.into(), size.into()])
        })
        .collect()
}

/// From when, how long and where they hit, and what with.
fn hits(d: &[u8], mut at: usize, damage: &dyn Fn(u8) -> Result<u8>) -> Result<Vec<Value>> {
    let mut all = vec![];
    while at + 4 <= d.len() && u32_at(d, at)? != u32::MAX {
        ensure!(all.len() < 200, "a motion that hits without an end");
        let (from, [long, n]) = (u16_at(d, at)?, u16_at(d, at + 2)?.to_le_bytes());
        let w = d.get(at + 4..at + 28).context("a blow ends too early")?;
        // "kind": whether it leaves the fighter, of what sort it is, what class of motion it is in, how strong it is
        // and which button's; "reaction": the common motion
        // of who is hit (from 65 on for throws); "guard": how it is guarded; "push": how strongly it pushes; "group": which of
        // some blows of one motion it is
        all.push(json!({"from": from, "long": long, "damage": damage(w[7])?, "kind": [w[0], w[1], w[15], w[17], w[18]],
            "reaction": w[6], "guard": w[8], "push": w[9], "group": w[12], "balls": balls(d, at + 28, n.into())?}));
        at += 28 + 8 * usize::from(n);
    }
    Ok(all)
}

/// From when, how long and what of the body is not hit: a bit each for the head, the chest, the hips, the arms and the
/// legs.
fn safe(d: &[u8], mut at: usize) -> Result<Vec<[u16; 3]>> {
    let mut all = vec![];
    while at + 4 <= d.len() && u32_at(d, at)? != u32::MAX {
        ensure!(all.len() < 200, "a motion without an end");
        let [long, parts] = u16_at(d, at + 2)?.to_le_bytes();
        all.push([u16_at(d, at)?, long.into(), parts.into()]);
        at += 4;
    }
    Ok(all)
}

/// What the pack says of a fighter, and their poses. `common` and `own`: the files of motions.
pub fn fighter(n: usize, tables: &[u8], common: &[u8], own: &[u8]) -> Result<(Value, Vec<u8>)> {
    let (name, id, rates, blows) = FIGHTERS[n];
    let table = |at: usize| at - TABLES;
    let mut poses = Poses::default();
    let (shared, mine) = (Lists::open(common)?, Lists::open(own)?);
    let mut motions: BTreeMap<usize, Value> = BTreeMap::new();
    for (n, at) in shared.at.iter().enumerate() {
        motions.extend(clips(shared.data, *at, &mut poses)?.into_iter().map(|(k, v)| (n * 0x100 + k, v)));
    }
    motions.extend(clips(mine.data, mine.at[2], &mut poses)?.into_iter().map(|(k, v)| (0x300 + k, v)));

    let damage = |row: u8| {
        let (at, wide, column) = DAMAGE;
        tables.get(table(at) + usize::from(row) * wide + column).copied().context("no such damage")
    };
    let list = mine.at[0];
    let mut first = usize::MAX;
    for n in 0..SCRIPTS {
        let at = u32_at(own, list + 4 * n)? as usize;
        if at == 0 {
            continue;
        }
        first = first.min(at);
        let at = list + at;
        let part = |k: usize| u32_at(own, at + 4 * k).map(|o| at + o as usize);
        let id = if n < 3 * COMMON { n / COMMON * 0x100 + n % COMMON } else { 0x300 + n - 3 * COMMON };
        let Some(m) = motions.get_mut(&id) else { continue };
        m["hits"] = json!(hits(own, part(0)?, &damage)?);
        m["safe"] = json!(safe(own, part(2)?)?);
    }
    ensure!(first > 4 * SCRIPTS && first != usize::MAX, "nothing the fighter hits with");
    let body = balls(own, list + 4 * SCRIPTS, (first - 4 * SCRIPTS) / 8)?;

    let rate = (0..11).map(|k| f32_at(tables, table(rates) + 4 * k)).collect::<Result<Vec<_>>>()?;
    let blow = |k: usize| u16_at(tables, table(blows) + 2 * k).map(|v| v.to_le_bytes());
    let blows = (0..18).map(blow).collect::<Result<Vec<_>>>()?;
    let blows: Vec<_> = blows.into_iter().map(|[n, list]| usize::from(n) + if list == 2 { 0x200 } else { 0x300 }).collect();
    ensure!(blows.iter().all(|b| motions.contains_key(b)), "{name}: a blow without a motion");
    // walks ahead and back, then up, rise, fall and way of the jumps on the spot, ahead and back
    let v = json!({"name": name, "id": id, "body": body, "blows": blows, "walk": rate[..2], "jumps": [rate[2..5], rate[5..8], rate[8..11]],
        "motions": motions.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<serde_json::Map<_, _>>()});
    Ok((v, poses.data))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_motion_takes_the_fighter_along() {
        let mut d = vec![];
        let mut words = |w: &[u32]| w.iter().for_each(|w| d.extend(w.to_le_bytes()));
        words(&[8 + 4, 0, 0x0800_0000]);
        words(&[1, 1, 1, 52, 1, 52, 0, 0]);
        words(&[0; 2]);
        (0..63i16).for_each(|v| d.extend((v - 5).to_le_bytes()));
        let mut poses = Poses::default();
        let all = clips(&d, 0, &mut poses).unwrap();
        assert_eq!(all[&0]["way"], json!([[-5, -4, -3], [-5, -4, -3]]));
        assert_eq!(poses.data[..6], [-2i16, -1, 0].map(i16::to_le_bytes).concat());
    }

    #[test]
    fn a_motion_goes_on_with_another() {
        let mut d = vec![];
        let mut words = |w: &[u32]| w.iter().for_each(|w| d.extend(w.to_le_bytes()));
        words(&[8 + 12, 0]); // the list: one motion, and none
        words(&[0x0800_0002, 0, 0x105]);
        words(&[2, 2, 0x0007_0003, 60, 5, 60, 0, 0]);
        words(&[0; 2]);
        (0..60u16).for_each(|v| d.extend(v.to_le_bytes()));
        let mut poses = Poses::default();
        let all = clips(&d, 0, &mut poses).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[&0], json!({"keys": [[3, 0], [5, 0]], "next": 0x105}));
        assert_eq!(poses.data.len(), 120);
    }
}
