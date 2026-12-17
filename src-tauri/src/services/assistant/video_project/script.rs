//! Visual and audio cues may cross shot boundaries. A silent row is an
//! explicit choice. Never infer silence from a missing model response.
use super::{VideoProject, INVALID};

fn covers_chapter<T>(track: &[T], chapter_ms: u32, interval: impl Fn(&T) -> (u32, u32)) -> bool {
    if !(1..=120).contains(&track.len()) {
        return false;
    }
    let mut cursor = 0;
    for row in track {
        let (start, end) = interval(row);
        if start != cursor || start >= end || end > chapter_ms {
            return false;
        }
        cursor = end;
    }
    cursor == chapter_ms
}

pub(in crate::services::assistant) fn validate(
    plan: &VideoProject,
    total_seconds: u32,
) -> Result<(), String> {
    let Some(script) = &plan.script else {
        return Ok(());
    };
    let end = total_seconds.checked_mul(1000).ok_or(INVALID)?;
    if !covers_chapter(&script.beats, end, |b| (b.start_ms, b.end_ms))
        || !covers_chapter(&script.rows, end, |r| (r.start_ms, r.end_ms))
    {
        return Err(format!(
            "{INVALID}: beats and script rows must each cover 0..{end} ms with no gaps or overlaps"
        ));
    }
    let valid = |s: &str, max| !s.trim().is_empty() && s.chars().count() <= max;
    if script
        .beats
        .iter()
        .any(|b| !valid(&b.purpose, 240) || !valid(&b.change, 240))
    {
        return Err(INVALID.into());
    }
    for row in &script.rows {
        let audio = row.dialogue.is_some() || row.voiceover.is_some() || row.sound.is_some();
        if !valid(&row.visual, 500)
            || row.dialogue.as_deref().is_some_and(|s| !valid(s, 320))
            || row.voiceover.as_deref().is_some_and(|s| !valid(s, 320))
            || row.subtitle.as_deref().is_some_and(|s| !valid(s, 240))
            || row.sound.as_deref().is_some_and(|s| !valid(s, 240))
            || audio == row.silence.unwrap_or(false)
        {
            return Err(format!(
                "{INVALID}: at {} ms specify a visual with sound or explicit silence",
                row.start_ms
            ));
        }
    }
    Ok(())
}
