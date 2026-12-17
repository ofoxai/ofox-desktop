//! Use a 12 Hz, 48x27 probe. Keep all times relative to the start of the reference.
pub(super) const FPS: u32 = 12;
pub(super) const BYTES: usize = 48 * 27 * 3;

fn distance(first: &[u8], second: &[u8]) -> u32 {
    first
        .iter()
        .zip(second)
        .map(|(x, y)| x.abs_diff(*y) as u32)
        .sum::<u32>()
        / BYTES as u32
}

pub(super) fn boundaries(bytes: &[u8]) -> Vec<u32> {
    let frames: Vec<_> = bytes.chunks_exact(BYTES).collect();
    let mut changes = vec![0];
    changes.extend(frames.windows(2).map(|f| distance(f[0], f[1])));
    let mut cuts = vec![0];
    // A local peak suppresses pans and dissolves. Two strong adjacent
    // changes are ambiguous (e.g. a flash); require two usable samples.
    for n in 2..frames.len().saturating_sub(1) {
        let level = changes[n];
        if level >= 18 && level > 2 * changes[n - 1].max(changes[n + 1]) {
            cuts.push(n as u32);
        }
    }
    cuts.push(frames.len() as u32);
    cuts
}

/// Local PCM at 8 kHz. Energy in dBFS, timestamp of peak 50 ms window.
/// Omit the accent if the whole interval is effectively silent.
pub(super) fn levels(pcm: &[u8], start_ms: u32, end_ms: u32) -> Option<(i32, Option<u32>)> {
    let begin = start_ms as usize * 16;
    let end = (end_ms as usize * 16).min(pcm.len());
    let samples = pcm.get(begin..end).filter(|s| s.len() >= 2)?;
    let mut total = 0.;
    let mut peak = (0., None);
    for (i, window) in samples.chunks(800).enumerate() {
        let power: f64 = window
            .chunks_exact(2)
            .map(|x| (i16::from_le_bytes([x[0], x[1]]) as f64 / 32768.).powi(2))
            .sum();
        total += power;
        let mean = power / (window.len() / 2) as f64;
        if mean > peak.0 && mean > 1e-6 {
            peak = (mean, Some(start_ms + i as u32 * 50));
        }
    }
    let db = 10. * (total / (samples.len() / 2) as f64).max(1e-9).log10();
    Some((db.round() as i32, peak.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_audio_uses_absolute_times_and_detects_silence() {
        let mut pcm = vec![0; 16_000];
        for pair in pcm[12_000..12_800].chunks_mut(2) {
            pair.copy_from_slice(&16384_i16.to_le_bytes());
        }
        assert_eq!(levels(&pcm, 0, 500), Some((-90, None)));
        assert_eq!(levels(&pcm, 500, 1000), Some((-16, Some(750))));
        assert_eq!(levels(&pcm, 1000, 1500), None);
    }
    #[test]
    fn reference_finds_a_short_shot_missed_by_one_second_sampling() {
        let mut frames = vec![];
        for (value, count) in [(5, 16), (160, 6), (80, 15)] {
            frames.extend(vec![value; BYTES * count]);
        }
        let fixed: Vec<_> = frames
            .chunks_exact(BYTES)
            .step_by(FPS as usize)
            .map(|f| f[0])
            .collect();
        assert_eq!(fixed, [5, 5, 80, 80]);
        assert_eq!(boundaries(&frames), [0, 16, 22, 37]);
    }
    #[test]
    fn reference_ignores_a_smooth_gradient_and_a_single_frame_flash() {
        let frames: Vec<_> = (0..24)
            .flat_map(|n| vec![if n == 10 { 255 } else { n * 5 }; BYTES])
            .collect();
        assert_eq!(boundaries(&frames), [0, 24]);
    }
}
