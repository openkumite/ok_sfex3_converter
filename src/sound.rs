//! Sounds: banks of the PlayStation's format (`.vh` what there is, `.vb` the samples) and music in the same samples.
use crate::model::{u16_at, u32_at};
use anyhow::{ensure, Context, Result};
use ok_converter_common::psx::Pcm;

/// The rate of the music, and that of a note on its own key.
const RATE: u32 = 44100;
/// Samples of the music come in blocks of so many bytes, one of each side of each song by turns.
pub const BLOCK: usize = 0x8000;

/// Samples of blocks of 16 bytes, which hold 28 each. `past`: the last two.
fn samples(d: &[u8], past: &mut [i32; 2], out: &mut Vec<i16>) {
    const WAYS: [[i32; 2]; 5] = [[0, 0], [60, 0], [115, -52], [98, -55], [122, -60]];
    for b in d.as_chunks::<16>().0 {
        let (shift, [near, far]) = (b[0] & 15, WAYS[usize::from(b[0] >> 4).min(4)]);
        for half in b[2..].iter().flat_map(|b| [b & 15, b >> 4]) {
            let v = (i32::from(half) << 28 >> 16 >> shift) + ((past[0] * near + past[1] * far + 32) >> 6);
            let v = v.clamp(-0x8000, 0x7fff);
            *past = [v, past[0]];
            out.push(v as i16);
        }
    }
}

/// The sounds of a bank, by their program and place in it.
pub fn bank(head: &[u8], body: &[u8]) -> Result<Vec<([usize; 2], Pcm)>> {
    ensure!(head.starts_with(b"pBAV") && u32_at(head, 4)? == 7, "not a bank of sounds");
    let programs = usize::from(u16_at(head, 0x12)?);
    ensure!(programs <= 128, "{programs} programs");
    let tones = 32 + 128 * 16;
    let sizes = tones + programs * 16 * 32;
    let mut all = vec![];
    for program in 0..programs {
        for n in 0..usize::from(*head.get(32 + 16 * program).context("a bank ends too early")?).min(16) {
            let tone = tones + (program * 16 + n) * 32;
            let [key, fine] = u16_at(head, tone + 4)?.to_le_bytes();
            let which = usize::from(u16_at(head, tone + 22)?);
            ensure!(which < 256, "no such sound");
            let size = |k: usize| u16_at(head, sizes + 2 * k).map(|s| usize::from(s) * 8);
            let from = (0..which).map(size).sum::<Result<usize>>()?;
            let data = body.get(from..from + size(which)?).context("a bank without its samples")?;
            // (some are left empty)
            if data.len() > 64 {
                let mut out = vec![];
                samples(data, &mut [0; 2], &mut out);
                let rate = f64::from(RATE) * 2f64.powf((60. - f64::from(key) + f64::from(fine) / 128.) / 12.);
                all.push(([program, n], Pcm { rate: rate.round() as u32, channels: 1, samples: out }));
            }
        }
    }
    Ok(all)
}

/// Song `n` of the `songs` in a file, without the silence that makes them equally long.
pub fn song(d: &[u8], n: usize, songs: usize) -> Pcm {
    let side = |s: usize| {
        let mut out = vec![];
        let mut past = [0; 2];
        d.as_chunks::<BLOCK>().0.iter().skip(2 * n + s).step_by(2 * songs).for_each(|b| samples(b, &mut past, &mut out));
        out
    };
    let (left, right) = (side(0), side(1));
    let mut samples: Vec<i16> = left.iter().zip(&right).flat_map(|(l, r)| [*l, *r]).collect();
    let end = samples.as_chunks::<2>().0.iter().rposition(|s| s.iter().any(|v| v.unsigned_abs() > 8)).map_or(0, |n| n + 1);
    samples.truncate(2 * end);
    Pcm { rate: RATE, channels: 2, samples }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_go_on_from_the_last_two() {
        let mut d = [0; 16];
        (d[0], d[2]) = (0x1c, 0xf1); // 1 and -1, a sixteenth of a sample each, on 60/64 of the last
        let mut out = vec![];
        samples(&d, &mut [64, 0], &mut out);
        assert_eq!(out[..3], [61, 56, 53]);
        assert_eq!(out.len(), 28);
    }
    #[test]
    fn songs_take_turns() {
        // three songs of a block a side, each with its own first sample
        let mut d = vec![0; 6 * BLOCK];
        (0..6).for_each(|n| d[n * BLOCK + 2] = n as u8);
        let s = song(&d, 1, 3);
        assert_eq!(s.samples, [2 << 12, 3 << 12]);
    }
}
