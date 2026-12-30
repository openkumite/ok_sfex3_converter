//! The pack for OpenKumite, files under `assets/`:
//!
//! ```text
//! manifest.json                 {"pack": "sfex3", "format": FORMAT, "source": {"image", "disc"}, "skipped",
//!                               "fighters": [{"name", "id" (the disc's, hex), "costumes": how many, "effects": [names]}..],
//!                               "arenas": [ids], "music": [the songs there are]}
//! assets/sfex3/fighters/NN.json     what fighter NN (hex) does (motion.rs), and "sounds": the P_T of theirs below
//! assets/sfex3/fighters/NN.poses    their poses
//! assets/sfex3/fighters/NN_K.model  costume K (model.rs)
//! assets/sfex3/effects/NN_efMM.model, NAME.png  what they throw, and pictures of effects
//! assets/sfex3/arenas/NN.model      in metres, +Y up; part 0 is the floor
//! assets/sfex3/faces/NN.png
//! assets/sfex3/sounds/NNs_P_T.flac  fighter NN's sounds, NNv_P_T.flac what they say, play_P_T.flac the common ones
//! assets/sfex3/music/N.flac
//! ```
use crate::model::{self, Group, Picture, JOINTS, PLAIN};
use crate::motion::{self, FIGHTERS};
use crate::{sound, Files, SERIAL};
use anyhow::{anyhow, ensure, Context, Result};
use ok_converter_common::disc::Iso;
use ok_converter_common::io::{Ctx, Sub, Vfs};
use ok_converter_common::psx::flac;
use serde_json::json;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

pub const FORMAT: u32 = 1;
pub const KIND: &str = "sfex3";
/// What a conversion can leave out (`skip`), and about how many bytes it is.
pub const OPTIONAL: [(&str, u64); 1] = [("music", 320_000_000)];
const PREFIX: &str = "assets/sfex3";

/// The parts of a body, and the one each hangs on.
const BODY: [(usize, usize); 15] = [(12, 12), (2, 12), (3, 2), (5, 2), (6, 5), (7, 6), (9, 2), (10, 9), (11, 10), (13, 12), (14, 13), (15, 14), (16, 12), (17, 16), (18, 17)];
/// What a fighter has besides, by the disc's number, and the part it is on.
const THINGS: [(u8, usize, usize); 18] = [
    (0x01, 34, 7), // a spear in two pieces
    (0x01, 35, 7),
    (0x02, 35, 7), // a staff
    (0x03, 20, 7), // dynamite, a knife
    (0x03, 23, 7),
    (0x05, 34, 7), // a rifle, for either hand
    (0x05, 34, 11),
    (0x07, 20, 7), // swords
    (0x0b, 21, 7),
    (0x08, 23, 7), // a bat
    (0x0b, 30, 7), // spikes
    (0x0b, 31, 11),
    (0x0b, 33, 2),
    (0x11, 34, 3), // a mask and a claw
    (0x11, 35, 7),
    (0x19, 36, 6), // a gun over the arm, and its end
    (0x19, 38, 6),
    (0x1f, 32, 7),
];
/// The songs of the arenas: of those in the file, which are for fighters, the first of each arena's own.
const SONGS: usize = 26;
const KEPT: usize = 13;
/// A metre in the fighters' units, by how tall Ryu is; the arenas are ten times smaller.
const UNIT: f32 = 0.0032;
const ARENA: f32 = 10.;
/// A floor's tile, and how many there are along it.
const TILE: f32 = 60.;
const ACROSS: usize = 32;

/// `f` of each item, on `jobs` threads (1: this one), in order; the first error ends it. A panic in it is an error too.
fn each<T: Sync, R: Send>(jobs: usize, items: &[T], f: impl Fn(&T) -> Result<R> + Sync) -> Result<Vec<R>> {
    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, R)>> {
        let mut done = Vec::new();
        loop {
            let n = next.fetch_add(1, Relaxed);
            let Some(item) = items.get(n) else { return Ok(done) };
            let r = catch_unwind(AssertUnwindSafe(|| f(item))).unwrap_or_else(|_| Err(anyhow!("unexpected data")));
            if r.is_err() {
                next.store(items.len(), Relaxed);
            }
            done.push((n, r?));
        }
    };
    let mut all = if jobs <= 1 {
        work()?
    } else {
        std::thread::scope(|s| {
            let threads: Vec<_> = (0..jobs).map(|_| s.spawn(work)).collect();
            let each = threads.into_iter().map(|t| t.join().unwrap_or_else(|_| Err(anyhow!("a thread stopped"))));
            each.collect::<Result<Vec<_>>>()
        })?
        .into_iter()
        .flatten()
        .collect()
    };
    all.sort_by_key(|r| r.0);
    Ok(all.into_iter().map(|r| r.1).collect())
}

struct Source<'a> {
    iso: Mutex<&'a mut Iso>,
    files: Files,
}
impl Source<'_> {
    fn has(&self, name: &str) -> bool {
        self.files.entries.iter().any(|e| e.name == name)
    }
    fn read(&self, name: &str) -> Result<Vec<u8>> {
        let e = self.files.entries.iter().find(|e| e.name == name).with_context(|| format!("no {name}"))?;
        self.files.read(&mut self.iso.lock().unwrap_or_else(PoisonError::into_inner), e)
    }
    fn tables(&self) -> Result<Vec<u8>> {
        self.files.tables(&mut self.iso.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// The pictures of a model, of the files it is with. One that is not there is white.
fn pictures(names: &[String], files: &[(String, &[u8])]) -> Result<Vec<Vec<u8>>> {
    let white = || Picture { width: 1, height: 1, rgba: vec![255; 4] };
    let one = |name: &String| {
        let file = files.iter().find(|f| f.0.eq_ignore_ascii_case(name));
        model::png(&file.map_or_else(|| Ok(white()), |f| model::tga(f.1).with_context(|| name.clone()))?)
    };
    names.iter().map(one).collect()
}
fn one<'a>(files: &[(String, &'a [u8])], name: &str) -> Result<&'a [u8]> {
    files.iter().find(|f| f.0.eq_ignore_ascii_case(name)).map(|f| f.1).with_context(|| format!("no {name}"))
}

/// A costume: each point on the joint of its part, by its place in [`BODY`].
fn costume(id: u8, d: &[u8]) -> Result<Vec<u8>> {
    let files = model::list(d)?;
    let is_body = |p: usize| BODY.iter().any(|b| b.0 == p);
    let is_thing = |p: usize| THINGS.iter().any(|t| (t.0, t.1) == (id, p));
    let (all, names) = model::mdl(files[0].1, |p| if p <= PLAIN { is_body(p) || is_thing(p) } else { p.checked_sub(JOINTS).is_some_and(is_body) })?;
    let bits = |p: [f32; 3]| p.map(f32::to_bits);
    let mut places: BTreeMap<usize, Vec<[u32; 3]>> = BTreeMap::new();
    for g in all.iter().filter(|g| is_body(g.part)) {
        places.entry(g.part).or_default().extend(g.points.iter().map(|p| bits(p.pos)));
    }
    let slot = |part: usize| BODY.iter().position(|b| b.0 == part).unwrap_or(0);
    // what covers a joint has points of both parts
    let cover = |part: usize, n: usize, g: &Group| {
        let on = |p: usize| places.get(&p).is_some_and(|l| l.contains(&bits(g.points[n].pos)));
        if on(part) {
            return part;
        }
        // (the one under it, and some the one over it)
        BODY.iter().filter(|b| b.1 == part).map(|b| b.0).chain([BODY[slot(part)].1]).find(|&p| on(p)).unwrap_or(part)
    };
    // a thing for two places is there twice
    let mut groups = vec![];
    let mut on = vec![];
    for g in all {
        let places: Vec<usize> = match g.part {
            p if is_body(p) => vec![p],
            p if p > PLAIN => vec![p - JOINTS],
            p => THINGS.iter().filter(|t| (t.0, t.1) == (id, p)).map(|t| t.2).collect(),
        };
        for p in places {
            // (its number tells where it is: 100 for each part)
            let part = if is_thing(g.part) { p * 100 + g.part } else { g.part };
            on.push(p);
            groups.push(Group { part, points: g.points.clone(), faces: g.faces.clone(), ..g });
        }
    }
    let joint = |g: &Group, n: usize| {
        let place = groups.iter().position(|x| std::ptr::eq(x, g)).map_or(0, |i| on[i]);
        slot(if (PLAIN..100).contains(&g.part) { cover(place, n, g) } else { place })
    };
    Ok(model::file(&groups, joint, &pictures(&names, &files)?))
}

/// In metres and the right way up.
fn upright(g: &mut Group, scale: f32) {
    for p in &mut g.points {
        p.pos = [p.pos[0] * scale, -p.pos[1] * scale, -p.pos[2] * scale];
        p.normal = [p.normal[0], -p.normal[1], -p.normal[2]];
    }
}

fn arena(id: &str, d: &[u8]) -> Result<Vec<u8>> {
    let files = model::list(d)?;
    let mut names: Vec<String> = vec![];
    let mut groups: Vec<Group> = vec![];
    let scale = UNIT * if files.iter().any(|f| f.0.ends_with(".flr")) { ARENA } else { 1. };
    for (n, (name, d)) in files.iter().filter(|f| f.0.ends_with(".mdl")).enumerate() {
        let (all, its) = model::mdl(d, |_| true).with_context(|| name.clone())?;
        let floor = name.ends_with("00.mdl");
        let mut all = if floor { tiles(&all, one(&files, &format!("s{id}00.flr"))?)? } else { all };
        for g in &mut all {
            upright(g, scale);
            g.picture += names.len();
            g.part = if floor { 0 } else { (n + 1) * 1000 + g.part };
        }
        names.extend(its);
        groups.extend(all);
    }
    ensure!(!groups.is_empty(), "nothing in the arena");
    Ok(model::file(&groups, |_, _| 0, &pictures(&names, &files)?))
}

/// A floor of the tiles its map names, in one group for each group of a tile.
fn tiles(all: &[Group], map: &[u8]) -> Result<Vec<Group>> {
    ensure!(map.len() >= ACROSS * ACROSS, "a floor without its map");
    let make = |g: &Group| {
        let mut out = Group { part: 0, picture: g.picture, clear: g.clear, points: vec![], faces: vec![] };
        for (k, _) in map[..ACROSS * ACROSS].iter().enumerate().filter(|(_, t)| usize::from(**t) == g.part) {
            let at = |n: usize| (n as f32 + 0.5 - ACROSS as f32 / 2.) * TILE;
            let base = out.points.len() as u32;
            out.points.extend(g.points.iter().map(|p| model::Point { pos: [p.pos[0] + at(k % ACROSS), p.pos[1], p.pos[2] + at(k / ACROSS)], ..*p }));
            out.faces.extend(g.faces.iter().map(|f| f.map(|i| i + base)));
        }
        out
    };
    Ok(all.iter().map(make).filter(|g| !g.faces.is_empty()).collect())
}

/// Writes the pack of the disc, in place of an earlier one, without the parts `skip` names.
pub fn convert(ctx: &Ctx, iso: &mut Iso, image: &str, skip: &[&str]) -> Result<()> {
    if let Some(s) = skip.iter().find(|s| !OPTIONAL.iter().any(|o| o.0 == **s)) {
        return Err(anyhow!("cannot leave out {s:?}; the parts that can be are {:?}", OPTIONAL.map(|o| o.0)));
    }
    let files = Files::open(iso)?;
    let src = &Source { iso: Mutex::new(iso), files };
    let tables = src.tables()?;
    let common = src.read("pl/common.pac")?;
    ctx.out.remove_all("manifest.json")?;
    ctx.out.remove_all(PREFIX)?;
    let out = &Sub { inner: ctx.out, prefix: PREFIX.into() };

    let menu = src.read("tga/tga2.pac")?;
    let menu = model::list(&menu)?;
    let numbers: Vec<usize> = (0..FIGHTERS.len()).collect();
    let fighters = each(ctx.jobs, &numbers, |&n| {
        let (name, id, ..) = FIGHTERS[n];
        let id_ = format!("{id:02x}");
        let (mut about, poses) = motion::fighter(n, &tables, &common, &src.read(&format!("p{id_}/p{id_}.pac"))?).with_context(|| name)?;
        out.write(&format!("fighters/{id_}.poses"), &poses)?;
        let costumes: Vec<_> = ('a'..='f').map(|c| format!("p{id_}/p{id_}{c}.mdt")).filter(|f| src.has(f)).collect();
        let mut effects = vec![];
        for (k, file) in costumes.iter().enumerate() {
            let d = src.read(file)?;
            out.write(&format!("fighters/{id_}_{k}.model"), &costume(id, &d).with_context(|| file.clone())?)?;
            if k == 0 {
                let files = model::list(&d)?;
                for (name, d) in files.iter().filter(|f| f.0.starts_with("ef")) {
                    let Some(name) = name.strip_suffix(".mdl") else {
                        let name = name.trim_end_matches(".tga");
                        out.write(&format!("effects/{id_}_{name}.png"), &model::png(&model::tga(d)?)?)?;
                        continue;
                    };
                    let (groups, names) = model::mdl(d, |p| p <= PLAIN)?;
                    out.write(&format!("effects/{id_}_{name}.model"), &model::file(&groups, |_, _| 0, &pictures(&names, &files)?))?;
                    effects.push(name.to_string());
                }
            }
        }
        out.write(&format!("faces/{id_}.png"), &model::png(&model::tga(one(&menu, &format!("pl{id_}.tga"))?)?)?)?;
        let mut own = vec![];
        for kind in ["s", "v"] {
            let file = |end: &str| src.read(&format!("snd/pl{id_}{kind}.{end}"));
            for ([p, t], pcm) in sound::bank(&file("vh")?, &file("vb")?).with_context(|| format!("the sounds of {name}"))? {
                out.write(&format!("sounds/{id_}{kind}_{p}_{t}.flac"), &flac(&pcm)?)?;
                if kind == "s" {
                    own.push(format!("{p}_{t}"));
                }
            }
        }
        about["sounds"] = json!(own);
        out.write(&format!("fighters/{id_}.json"), &serde_json::to_vec(&about)?)?;
        Ok(json!({"name": name, "id": id_, "costumes": costumes.len(), "effects": effects}))
    })?;
    ctx.log(&format!("fighters: {}", fighters.len()));

    for ([p, t], pcm) in sound::bank(&src.read("snd/play.vh")?, &src.read("snd/play.vb")?)? {
        out.write(&format!("sounds/play_{p}_{t}.flac"), &flac(&pcm)?)?;
    }
    for (name, d) in model::list(&src.read("tga/eff.pac")?)? {
        out.write(&format!("effects/{}.png", name.trim_end_matches(".tga")), &model::png(&model::tga(d)?)?)?;
    }

    let arenas: Vec<String> = (0..16).map(|n| format!("{n:02x}")).filter(|n| src.has(&format!("stg/st{n}.mdt"))).collect();
    each(ctx.jobs, &arenas, |id| {
        let d = src.read(&format!("stg/st{id}.mdt"))?;
        out.write(&format!("arenas/{id}.model"), &arena(id, &d).with_context(|| format!("arena {id}"))?)
    })?;
    ctx.log(&format!("arenas: {}", arenas.len()));

    let mut music = vec![];
    if !skip.contains(&"music") {
        let all = src.read("zmus/vs/vs.mus")?;
        music = (0..KEPT).collect();
        each(ctx.jobs, &music, |&n| out.write(&format!("music/{n}.flac"), &flac(&sound::song(&all, n, SONGS))?))?;
        ctx.log(&format!("music: {}", music.len()));
    }
    // last: a pack with a manifest is a whole one
    let manifest = json!({"pack": KIND, "format": FORMAT, "source": {"image": image, "disc": SERIAL}, "fighters": fighters, "arenas": arenas, "music": music, "skipped": skip});
    ctx.out.write("manifest.json", &serde_json::to_vec(&manifest)?)
}
