//! Reads the files of a Street Fighter EX3 disc (PlayStation 2, USA). The caller supplies the disc.
//!
//! The disc has the program and one large archive, `PS2.DAT`, whose list of files is `ARIKA.DAT` ([`archive`]).
pub mod archive;
mod model;
mod motion;
pub mod pack;
mod sound;

use anyhow::{ensure, Context, Result};
use archive::Entry;
use ok_converter_common::disc::Iso;

pub const SERIAL: &str = "SLUS-20130";
const PROGRAM: &str = "SLUS_201.30";
/// The one revision there is.
const PROGRAM_SIZE: u32 = 5_644_094;
/// Its data section, in the file: from address 0x306f80 on.
const TABLES: std::ops::Range<usize> = 0x20_7f80..0x2c_8260;

/// The disc's files.
pub struct Files {
    program: (u32, u32),
    pub entries: Vec<Entry>,
}

impl Files {
    /// Of this disc, if it is the game's.
    pub fn open(iso: &mut Iso) -> Result<Self> {
        let program = iso.find(PROGRAM).with_context(|| format!("this is not Street Fighter EX3 for the PlayStation 2, USA ({SERIAL}): it has no {PROGRAM}"))?;
        ensure!(program.1 == PROGRAM_SIZE, "{PROGRAM} is not the known one: {} bytes", program.1);
        let (list, size) = iso.find("ARIKA.DAT").context("no ARIKA.DAT")?;
        ensure!(size <= 1 << 20, "ARIKA.DAT is too large");
        let entries = archive::list(&iso.read_file(list, size)?)?;
        let (data, size) = iso.find("PS2.DAT").context("no PS2.DAT")?;
        let sectors = u64::from(data)..u64::from(data) + u64::from(size).div_ceil(2048);
        for e in &entries {
            let end = u64::from(e.sector) + u64::from(e.size).div_ceil(2048);
            ensure!(u64::from(e.sector) >= sectors.start && end <= sectors.end, "{} is outside PS2.DAT", e.name);
        }
        Ok(Self { program, entries })
    }

    /// The tables in the game's program: moves, commands, skeletons, damage. Its code is not among them.
    pub fn tables(&self, iso: &mut Iso) -> Result<Vec<u8>> {
        let bytes = iso.read_file(self.program.0, self.program.1)?;
        ensure!(bytes.starts_with(b"\x7fELF"), "{PROGRAM} is no program");
        Ok(bytes.get(TABLES).with_context(|| format!("{PROGRAM} is too short"))?.to_vec())
    }

    pub fn read(&self, iso: &mut Iso, e: &Entry) -> Result<Vec<u8>> {
        let bytes = iso.read_file(e.sector, e.size)?;
        ensure!(bytes.len() == e.size as usize, "the disc ends in {}", e.name);
        Ok(bytes)
    }
}
