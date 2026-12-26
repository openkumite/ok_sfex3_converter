//! Writes the files of a Street Fighter EX3 disc into a new folder.
use anyhow::{ensure, Context, Result};
use ok_converter_common::disc::{Disc, Iso};
use ok_sfex3_converter::{Files, SERIAL};
use std::{fs, path::PathBuf};

const USAGE: &str = "Usage: okconv-sfex3 <the disc's image: .cue, .iso, .chd or a .zip of it> <a new folder>";

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let input = args.next().context(USAGE)?;
    if input == "-h" || input == "--help" {
        println!("{USAGE}");
        return Ok(());
    }
    let out = PathBuf::from(args.next().context(USAGE)?);
    ensure!(args.next().is_none(), USAGE);
    ensure!(!out.try_exists()?, "{} is there already: choose a new folder", out.display());
    let disc = Disc::open_path(input.as_ref())?;
    let mut iso = Iso::open(disc.data()?)?;
    let files = Files::open(&mut iso)?;
    eprintln!("{SERIAL}: {} files", files.entries.len());
    fs::create_dir_all(&out)?;
    fs::write(out.join("tables.bin"), files.tables(&mut iso)?)?;
    for e in &files.entries {
        let to = out.join("disc").join(&e.name);
        fs::create_dir_all(to.parent().context("no folder")?)?;
        fs::write(to, files.read(&mut iso, e)?)?;
    }
    Ok(())
}
