//! Only join a completed generated clip to its own reviewed full-frame still.
//! Keep user trims, unrelated edits and explicit end frames untouched.
use super::{timeline, Action, TimelineClip, VideoProject};

#[derive(Clone, Copy, Debug)]
pub(super) struct Join {
    pub photo_index: usize,
    pub enter: bool,
    pub exit: bool,
}

pub(super) fn join(
    plan: &VideoProject,
    clips: &[TimelineClip],
    index: usize,
    action: Option<&Action>,
) -> Option<Join> {
    let clip = clips.get(index)?;
    let source = clip.source_id.as_deref()?;
    let budget = plan.production.as_ref()?;
    // ReplaceShot is host-only. Its new receipt is persisted *after* this
    // render. Later exports must also recognise the settled replacement.
    let from_film = budget.filming.as_ref()?.jobs.iter().any(|job| {
        job.shot_id == clip.shot_id
            && job.status == "completed"
            && job.output_id.as_deref() == Some(source)
    });
    let from_retake = budget
        .retakes
        .iter()
        .any(|r| r.offer.shot_id == clip.shot_id && r.output_id.as_deref() == Some(source));
    let replacing = matches!(
        action, Some(Action::ReplaceShot { shot_id, source_id, .. })
            if shot_id == &clip.shot_id && source_id == source
    );
    if !(from_film || from_retake || replacing) {
        return None;
    }
    shared_edges(plan, clips, index)
}

fn shared_edges(plan: &VideoProject, clips: &[TimelineClip], index: usize) -> Option<Join> {
    let clip = clips.get(index)?;
    let shot = plan.shots.iter().find(|s| s.id == clip.shot_id)?;
    if clip.photo_move.is_some()
        || clip.start_frame != 0
        || clip.frames != u64::from(shot.duration) * 24
    {
        return None;
    }
    let budget = plan.production.as_ref()?;
    let reference = timeline::reviewed(plan, &clip.shot_id)?;
    let frame = budget
        .review
        .as_ref()?
        .frames
        .iter()
        .find(|f| f.shot_id == clip.shot_id)?;
    if frame.end_id.is_some() {
        return None;
    }
    let same = |c: &TimelineClip| c.source_id.as_deref() == Some(reference) && c.start_frame == 0;
    let enter = index.checked_sub(1).is_some_and(|i| {
        let prev = &clips[i];
        same(prev)
            && prev.photo_move.is_some_and(|m| {
                // The renderer freezes the opening crop for a whole-shot hold.
                let locked = prev.frames <= 1 || prev.hold_frames >= prev.frames;
                (if locked { m.start_zoom } else { m.end_zoom }) == 100
            })
    });
    let exit = clips
        .get(index + 1)
        .is_some_and(|next| same(next) && next.photo_move.is_some_and(|m| m.start_zoom == 100));
    if !enter && !exit {
        return None;
    }
    Some(Join {
        photo_index: if enter { index - 1 } else { index + 1 },
        enter,
        exit,
    })
}

pub(in crate::services::assistant) struct StillChecks {
    pub sources: std::collections::HashSet<String>,
    pub ambient: bool,
    pub edges: bool,
}

// A retake must re-render the current cut, including free local repairs.
// Its original quote no longer describes the set of stills or filters.
pub(in crate::services::assistant) fn still_checks(
    plan: &VideoProject,
    retake: Option<&str>,
) -> Result<StillChecks, String> {
    let layout = plan
        .timeline
        .as_ref()
        .map(|t| t.framing)
        .unwrap_or_default();
    let (clips, layout) = if let Some(shot) = retake {
        let mut clips = plan.timeline.as_ref().ok_or(timeline::STALE)?.clips.clone();
        let target = clips
            .iter_mut()
            .find(|c| c.shot_id == shot)
            .ok_or(timeline::STALE)?;
        target.photo_move = None;
        target.source_id = None;
        (clips, layout)
    } else {
        (timeline::planned_clips(plan)?, layout.for_mixed_cut())
    };
    let mut checks = StillChecks {
        sources: Default::default(),
        ambient: false,
        edges: false,
    };
    for (i, clip) in clips.iter().enumerate() {
        if let Some(motion) = clip.photo_move {
            checks
                .sources
                .insert(clip.source_id.clone().ok_or(timeline::STALE)?);
            checks.ambient |= motion.ambient
                && clip
                    .frames
                    .saturating_sub(clip.hold_frames.saturating_sub(1))
                    > 2;
        } else if layout.match_edges() {
            checks.edges |= if clip.source_id.is_some() {
                join(plan, &clips, i, None).is_some()
            } else {
                shared_edges(plan, &clips, i).is_some()
            };
        }
    }
    Ok(checks)
}

// Synthesize a small luma-only matte. The protected central 76% of each
// axis receives zero gain. Both endpoints and the entire hold are unlit.
// Compute the curve on the matte rather than evaluating it at HD per pixel.
pub(super) fn edge_light(w: u32, h: u32, frames: u64, active: u64, index: usize) -> String {
    let last = active.saturating_sub(1).max(1);
    let edge = "clip((max(abs(2*X/(W-1)-1),abs(2*Y/(H-1)-1))-0.76)/0.24,0,1)";
    format!("[base{index}];nullsrc=s=160x160:r=24,trim=end_frame={frames},geq=lum='6*(1-cos(2*PI*min(N/{last},1)))*({edge})^2':cb=128:cr=128,scale={w}:{h}:flags=bilinear,format=yuv420p[light{index}];[base{index}][light{index}]blend=c0_mode=addition:shortest=1")
}

// Only normalize codec-size rounding, never a genuinely different aspect
// ratio. Preserve every source pixel and extend the outside rows/columns
// into the gap. No stretch or crop of packaging or text.
pub(super) fn match_size(source: (u32, u32), target: (u32, u32)) -> Option<String> {
    let (w, h) = target;
    let (x, y) = (
        u64::from(source.0) * u64::from(h),
        u64::from(source.1) * u64::from(w),
    );
    if x.abs_diff(y) * 100 > x.max(y) * 3 {
        return None;
    }
    let (sw, sh) = if x > y {
        (w, (u64::from(h) * y / x) as u32 & !1)
    } else {
        ((u64::from(w) * x / y) as u32 & !1, h)
    };
    let mut fit = format!("scale={sw}:{sh}");
    if sw < w || sh < h {
        let left = ((w - sw) / 2) & !1;
        let top = ((h - sh) / 2) & !1;
        let right = w - sw - left;
        let bottom = h - sh - top;
        fit.push_str(&format!(",format=yuv420p,pad={w}:{h}:{left}:{top},fillborders=left={left}:right={right}:top={top}:bottom={bottom}:mode=smear"));
    }
    Some(fit)
}

impl Join {
    // A short opacity ramp inside the existing slot. Neither audio nor any
    // later cut moves. Complete a return before cloning a requested hold.
    pub(super) fn blend(self, index: usize, active: u64, size: (u32, u32)) -> String {
        let fade = ((active - 1) / 3).min(6);
        let mut graph = String::from(",setpts=N/(24*TB),format=yuva420p");
        if self.enter {
            graph.push_str(&format!(",fade=in:s=0:n={fade}:alpha=1"));
        }
        if self.exit {
            let start = active - 1 - fade;
            graph.push_str(&format!(",fade=out:s={start}:n={fade}:alpha=1"));
        }
        let r = self.photo_index;
        let (w, h) = size;
        graph.push_str(&format!("[shot{index}];[{r}:v:0]trim=end_frame=1,setpts=PTS-STARTPTS,scale={w}*3:{h}*3:flags=bicubic,format=yuv444p,zoompan=z=1:d={active}:s={w}x{h}:fps=24,setsar=1,format=yuv420p[ref{index}];[ref{index}][shot{index}]overlay=shortest=1,format=yuv420p"));
        graph
    }
}
