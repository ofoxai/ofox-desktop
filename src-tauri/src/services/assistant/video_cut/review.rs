//! Finished-cut evidence stays local. A deliberate change of scene can look
//! like a defect, so these observations never authorize edits or retakes.
use super::*;

#[derive(Debug, Serialize)]
pub(super) struct Checks {
    audio: &'static str,
    captions: &'static str,
    issues: Vec<Issue>,
}
#[derive(Debug, Serialize)]
struct Issue {
    kind: &'static str,
    shot: usize,
    frame: u64,
    value: u64,
}

impl Checks {
    fn push(&mut self, t: &Timeline, kind: &'static str, frame: u64, value: u64) {
        let mut end = 0;
        let shot = t
            .clips
            .iter()
            .position(|c| {
                end += c.frames;
                frame < end
            })
            .unwrap_or_default()
            + 1;
        self.issues.push(Issue {
            kind,
            shot,
            frame,
            value,
        });
    }
    fn cuts(&mut self, t: &Timeline, raw: &[u8]) {
        let mut at = 0;
        for w in t.clips.windows(2) {
            at += w[0].frames;
            let (jump, light) = boundary(
                raw,
                at as usize,
                w[0].frames.min(w[1].frames).min(3) as usize,
            );
            if jump > 24 {
                self.push(t, "jump", at, jump);
            }
            if light > 32 {
                self.push(t, "light", at, light);
            }
        }
    }
}

const SIZE: usize = 96 * 96;
// Remove the mean intensity change before measuring spatial discontinuity.
// A moving camera already has frame-to-frame differences on both sides.
fn boundary(raw: &[u8], at: usize, window: usize) -> (u64, u64) {
    let frame = |i: usize| &raw[i * SIZE..(i + 1) * SIZE];
    let mean = |a: &[u8]| a.iter().map(|&v| i64::from(v)).sum::<i64>() / a.len() as i64;
    let change = |i: usize| {
        let a = frame(i - 1);
        let b = frame(i);
        let delta = mean(a) - mean(b);
        a.iter()
            .zip(b)
            .map(|(&a, &b)| (i64::from(a) - i64::from(b) - delta).unsigned_abs())
            .sum::<u64>()
            / SIZE as u64
    };
    let base = if window > 1 {
        change(at - 1).max(change(at + 1))
    } else {
        0
    };
    let left = mean(&raw[(at - window) * SIZE..at * SIZE]);
    let right = mean(&raw[at * SIZE..(at + window) * SIZE]);
    (change(at).saturating_sub(base), left.abs_diff(right))
}

pub(super) fn expected(t: &Timeline) -> String {
    subtitles::srt(
        t.layer
            .iter()
            .flat_map(|l| &l.brand.captions)
            .map(|c| (c.start_frame, c.end_frame, c.text.as_str())),
    )
}
impl Project {
    pub(super) fn subtitle<'a>(
        &self,
        r: &'a SessionRecord,
        lib: &Library,
        t: &Timeline,
    ) -> Result<&'a Attachment, String> {
        let id = &lib
            .variants
            .get(t.output_id.as_ref().ok_or(FAILED)?)
            .ok_or(FAILED)?
            .srt_id;
        validate_id(id)?;
        let belongs = r
            .messages
            .iter()
            .any(|m| m.id == self.scope.message_id && m.attachments.iter().any(|f| &f.id == id));
        r.attachments
            .iter()
            .find(|f| {
                belongs
                    && &f.id == id
                    && f.status == "ready"
                    && f.source_message_id.as_ref() == Some(&self.scope.message_id)
                    && f.origin.as_deref() == Some("generated")
                    && f.mime_type == "text/plain"
                    && f.details.as_ref().is_some_and(|d| d["videoLayer"] == "srt")
            })
            .ok_or_else(|| FAILED.into())
    }
    fn check_captions(&self, t: &Timeline) -> Result<Option<(u64, u64)>, String> {
        let sid = &self.scope.session_id;
        let r = self.store.load_record(sid)?;
        let lib = self.collect(&r)?;
        if lib.timeline.as_ref() != Some(t) {
            return Err(timeline::STALE.into());
        }
        let file = self.subtitle(&r, &lib, t)?;
        let (srt, size) =
            attachments::open_written(&self.store.attachment_root(sid)?.join(&file.id), 64 * 1024)?;
        let mut text = String::new();
        srt.take(size + 1)
            .read_to_string(&mut text)
            .map_err(|_| FAILED)?;
        if size != text.len() as u64 {
            return Err(FAILED.into());
        }
        let planned = expected(t);
        if text == planned {
            return Ok(None);
        }
        let n = planned
            .split("\r\n\r\n")
            .zip(text.split("\r\n\r\n"))
            .take_while(|(a, b)| a == b)
            .count();
        let cues = &t.layer.as_ref().ok_or(FAILED)?.brand.captions;
        let n = n.min(cues.len().saturating_sub(1));
        Ok(Some((cues.get(n).ok_or(FAILED)?.start_frame, n as u64 + 1)))
    }
}
pub(super) async fn check(
    project: &Arc<Project>,
    stage: &Path,
    raw: &[u8],
    t: &Timeline,
) -> Checks {
    let mut result = Checks {
        audio: "manual",
        captions: "none",
        issues: vec![],
    };
    result.cuts(t, raw);
    if let Ok((ffmpeg, _)) = render::binaries() {
        match render::mismatch(&ffmpeg, stage, "video", (raw.len() / SIZE) as u64).await {
            Ok(Some((frame, ms))) => {
                result.audio = "mismatch";
                result.push(t, "audio", frame, ms);
            }
            Ok(None) => result.audio = "aligned",
            Err(_) => {}
        }
    }
    if t.layer
        .as_ref()
        .is_some_and(|l| !l.brand.captions.is_empty())
    {
        let host = project.clone();
        let saved = t.clone();
        match blocking(move || host.check_captions(&saved)).await {
            Ok(Some((frame, i))) => {
                result.captions = "mismatch";
                result.push(t, "subtitle", frame, i);
            }
            Ok(None) => result.captions = "aligned",
            Err(_) => result.captions = "manual",
        }
    }
    result.issues.sort_by_key(|i| i.frame);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_review_locates_a_cut_and_separates_brightness_from_spatial_change() {
        let mut raw = vec![40u8; SIZE * 6];
        assert_eq!(boundary(&raw, 3, 3), (0, 0));
        raw[SIZE * 3..].fill(141);
        assert_eq!(boundary(&raw, 3, 3), (0, 101));
        for frame in raw[SIZE * 3..].chunks_mut(SIZE) {
            frame[..SIZE / 2].fill(0);
            frame[SIZE / 2..].fill(80);
        }
        assert_eq!(boundary(&raw, 3, 3), (40, 0));
        assert_eq!(boundary(&raw, 4, 1), (0, 0));
    }
}
