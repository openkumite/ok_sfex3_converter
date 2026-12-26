//! `ARIKA.DAT`, the list of the files in `PS2.DAT`.
//!
//! Its first 16 bytes are the key. Of each byte after them the two halves are exchanged, all bits inverted, and the
//! key's byte of its place (modulo 16) taken off. Then, from byte 32 on, each 32 bytes are a file: its name (20 bytes),
//! its first sector (of the disc), how many sectors it has and its size in bytes. The rest is filled with `@`.
use anyhow::{ensure, Result};

const KEY: usize = 16;
const ENTRY: usize = 32;
const FILLER: [u8; ENTRY] = [b'@'; ENTRY];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// With its folder: `stg/st06.mdt`.
    pub name: String,
    pub sector: u32,
    pub size: u32,
}

fn decode(data: &[u8]) -> Vec<u8> {
    let (key, rest) = data.split_at(KEY.min(data.len()));
    let plain = rest.iter().zip(key.iter().cycle()).map(|(c, k)| (!c.rotate_left(4)).wrapping_sub(*k));
    key.iter().copied().chain(plain).collect()
}

/// The files that `data` lists.
pub fn list(data: &[u8]) -> Result<Vec<Entry>> {
    ensure!(data.len() > ENTRY && data.starts_with(b"ARIKA"), "ARIKA.DAT is not the archive's list");
    let mut all = Vec::new();
    let end = data.as_chunks::<ENTRY>().0.iter().position(|e| *e == FILLER).map_or(data.len(), |k| k * ENTRY);
    ensure!(end > ENTRY, "the archive lists no files");
    for e in decode(&data[..end])[ENTRY..].as_chunks::<ENTRY>().0 {
        let word = |k: usize| u32::from_le_bytes([e[k], e[k + 1], e[k + 2], e[k + 3]]);
        let name: String = e[..20].iter().take_while(|&&c| c != 0).map(|&c| char::from(c)).collect();
        if name.is_empty() || word(24) == 0 {
            continue;
        }
        // (it becomes a file's name)
        let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || "_-./".contains(c));
        ensure!(plain && !name.starts_with('/') && !name.split('/').any(|p| p.is_empty() || p == ".."), "a file in the archive has no usable name: {name:?}");
        ensure!(word(28).div_ceil(2048) == word(24), "{name}: {} bytes in {} sectors", word(28), word(24));
        all.push(Entry { name, sector: word(20), size: word(28) });
    }
    ensure!(!all.is_empty(), "the archive lists no files");
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(entries: &[(&str, u32, u32, u32)]) -> Vec<u8> {
        let key = *b"ARIKA-SFEX3!!!!!";
        let mut plain = vec![0; 16];
        for (name, sector, sectors, size) in entries {
            let mut e = [0; 32];
            e[..name.len()].copy_from_slice(name.as_bytes());
            for (k, v) in [sector, sectors, size].into_iter().enumerate() {
                e[20 + k * 4..24 + k * 4].copy_from_slice(&v.to_le_bytes());
            }
            plain.extend(e);
        }
        let secret = plain.iter().enumerate().map(|(i, p)| (!p.wrapping_add(key[i % 16])).rotate_left(4));
        key.into_iter().chain(secret).chain([b'@'; 96]).collect()
    }

    #[test]
    fn files_are_listed() {
        let data = encoded(&[("stg/st06.mdt", 3000, 2, 2049), ("", 0, 0, 0), ("a.bin", 3002, 1, 2048)]);
        let entry = |name: &str, sector, size| Entry { name: name.into(), sector, size };
        assert_eq!(list(&data).unwrap(), [entry("stg/st06.mdt", 3000, 2049), entry("a.bin", 3002, 2048)]);
    }

    #[test]
    fn what_is_not_the_list_is_refused() {
        for wrong in [&[("../a", 1, 1, 1)][..], &[("/a", 1, 1, 1)], &[("a//b", 1, 1, 1)], &[("a", 1, 1, 2049)], &[]] {
            assert!(list(&encoded(wrong)).is_err(), "{wrong:?}");
        }
        assert!(list(b"").is_err());
        assert!(list(&[0; 64]).is_err());
    }
}
