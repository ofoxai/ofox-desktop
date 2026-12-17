//! Pixel measurements only. No model invocation or claim of text recognition.
pub const SIDE: usize = 96;
pub const PIXELS: usize = SIDE * SIDE;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Issue {
    pub kind: &'static str,
    pub frame: usize,
    pub severity: u8,
    pub value: i32,
    pub patch: Option<(usize, usize)>,
}
#[derive(Debug, Default)]
pub struct Analysis {
    pub issues: Vec<Issue>,
    pub zoom: Option<i32>,
    pub motion_verified: bool,
    pub residual: Option<i32>,
}
const CENTER: i32 = SIDE as i32 / 2;
const PATCH: usize = 12;
const FPS: usize = 24;

#[derive(Debug, Clone, Copy)]
struct Axis {
    scale: i32,
    shift: i32,
}
impl Axis {
    const IDENTITY: Self = Self {
        scale: 100,
        shift: 0,
    };
    fn inverse(self, x: usize) -> Option<usize> {
        let p = ((x as i32 - CENTER - self.shift) * 100 + self.scale * 100 + self.scale / 2)
            / self.scale
            - 100
            + CENTER;
        (0..SIDE as i32).contains(&p).then_some(p as usize)
    }
}
fn error(a: &[u8], b: &[u8], x: Axis, y: Axis, stride: usize) -> i32 {
    let mut delta = 0;
    let mut seen = 0;
    let mut total = 0;
    for j in (stride / 2..SIDE).step_by(stride) {
        let v = y.inverse(j);
        for i in (stride / 2..SIDE).step_by(stride) {
            total += 1;
            if let (Some(u), Some(v)) = (x.inverse(i), v) {
                seen += 1;
                delta += i32::from(a[v * SIDE + u].abs_diff(b[j * SIDE + i]).min(90));
            }
        }
    }
    if seen * 4 < total {
        return i32::MAX;
    }
    delta * 100 / seen
        + 700 * (total - seen) / total
        + (x.scale - 100).abs()
        + (y.scale - 100).abs()
        + 3 * (x.shift.abs() + y.shift.abs())
}
fn low_contrast(frame: &[u8]) -> bool {
    frame.iter().max().unwrap() - frame.iter().min().unwrap() < 40
}
fn fit(a: &[u8], b: &[u8]) -> Option<(Axis, Axis, i32)> {
    let mut pose = (Axis::IDENTITY, Axis::IDENTITY);
    for (scales, step, shifts, move_by, stride) in
        [(90, 10, 18, 6, 8), (12, 4, 4, 2, 5), (4, 1, 2, 1, 3)]
    {
        let (cx, cy) = pose;
        let mut best = error(a, b, cx, cy, stride);
        let choices = (cx.scale - scales..=cx.scale + scales)
            .step_by(step)
            .filter(|s| (50..=195).contains(s));
        for scale in choices {
            for dx in (-shifts..=shifts).step_by(move_by) {
                for dy in (-shifts..=shifts).step_by(move_by) {
                    let x = Axis {
                        scale,
                        shift: cx.shift + dx,
                    };
                    let y = Axis {
                        scale,
                        shift: cy.shift + dy,
                    };
                    let cost = error(a, b, x, y, stride);
                    if cost < best {
                        pose = (x, y);
                        best = cost;
                    }
                }
            }
        }
    }
    let (mut x, mut y) = pose;
    let uniform = error(a, b, x, y, 3);
    let mut best = uniform;
    for vertical in [false, true, false, true] {
        let old = if vertical { y } else { x };
        for scale in (old.scale - 50..=old.scale + 50)
            .step_by(4)
            .filter(|s| (50..=195).contains(s))
        {
            for shift in old.shift - 3..=old.shift + 3 {
                let axis = Axis { scale, shift };
                let (px, py) = if vertical { (x, axis) } else { (axis, y) };
                let cost = error(a, b, px, py, 3);
                if cost < best {
                    x = px;
                    y = py;
                    best = cost;
                }
            }
        }
    }
    if uniform - best < 500 {
        return (uniform < 3100).then_some((pose.0, pose.1, uniform));
    }
    (best < 2800).then_some((x, y, best))
}
// Retain one peak per class, with first occurrence winning a tie.
fn retain(issues: &mut Vec<Issue>, d: Issue) {
    if let Some(prev) = issues.iter_mut().find(|p| p.kind == d.kind) {
        if (d.severity, d.value.abs()) > (prev.severity, prev.value.abs()) {
            *prev = d;
        }
    } else {
        issues.push(d);
    }
}
fn flicker(raw: &[u8], issues: &mut Vec<Issue>) {
    let blocks: Vec<_> = raw
        .chunks_exact(PIXELS)
        .map(|frame| {
            let mut bins = [0i32; 36];
            for (i, &v) in frame.iter().enumerate() {
                bins[i / SIDE / 16 * 6 + i % SIDE / 16] += i32::from(v);
            }
            bins.map(|n| n / 256)
        })
        .collect();
    for start in 1..blocks.len().saturating_sub(1) {
        for end in start + 1..=(start + 5).min(blocks.len() - 1) {
            let mut change = 0;
            for (i, &before) in blocks[start - 1].iter().enumerate() {
                let after = blocks[end][i];
                if (before - after).abs() > 18 {
                    continue;
                }
                let d = blocks[start][i] - (before + after) / 2;
                if d.abs() > 35
                    && (start + 1..end).all(|f| (blocks[f][i] - before) * d.signum() > 22)
                {
                    change += d.abs();
                }
            }
            if change / 36 >= 18 {
                retain(
                    issues,
                    Issue {
                        kind: "flicker",
                        frame: start,
                        severity: 2,
                        value: change / 36,
                        patch: None,
                    },
                );
            }
        }
    }
}

// Search for isolated, high-contrast changes in the registered image.
// The evidence points at a patch. Reading letters still requires a person.
fn changed_mark(a: &[u8], b: &[u8]) -> Option<(i32, (usize, usize))> {
    let mut best = (0, (0, 0));
    for y in (12..SIDE - PATCH - 10).step_by(6) {
        for x in (12..SIDE - PATCH - 10).step_by(6) {
            let mut count = 0;
            let mut edges = 0;
            for v in y..y + PATCH {
                for u in x..x + PATCH {
                    let i = v * SIDE + u;
                    edges +=
                        i32::from(a[i].abs_diff(a[i + 1]) > 55 || a[i].abs_diff(a[i + SIDE]) > 55);
                    if [i - SIDE, i + SIDE, i - 1, i, i + 1]
                        .iter()
                        .all(|&j| a[i].abs_diff(b[j]) >= 75)
                    {
                        count += 1;
                    }
                }
            }
            if edges >= 10 && count > best.0 {
                best = (count, (x, y));
            }
        }
    }
    (best.0 >= 12).then_some(best)
}
// Return excess zoom in percentage points and whether the shot should be locked.
fn motion_error(camera: &str, zoom: i32) -> Option<(i32, bool)> {
    let camera = camera.to_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|s| camera.contains(s));
    let percent = camera
        .split_once(['%', '％'])
        .and_then(|(s, _)| {
            s.rsplit(|c: char| !c.is_ascii_digit())
                .next()?
                .parse::<i32>()
                .ok()
        })
        .filter(|n| (1..=80).contains(n));
    let push = has(&[
        "push",
        "zoom in",
        "dolly in",
        "推近",
        "推进",
        "寄る",
        "ズームイン",
    ]);
    let pull = has(&[
        "pull",
        "zoom out",
        "dolly out",
        "拉远",
        "回拉",
        "拉开",
        "后退",
        "引く",
        "ズームアウト",
    ]);
    if push && pull {
        return None;
    }
    if push || pull {
        let travel = if push { zoom } else { -zoom };
        let excess = percent.map_or(4 - travel, |n| (travel - n).abs() - 10);
        Some((excess.max(0), false))
    } else if has(&["hold", "static", "fixed", "locked", "固定", "静止"]) {
        Some(((zoom.abs() - 8).max(0), true))
    } else {
        None
    }
}
pub fn compare_reference(analysis: &mut Analysis, approved: &[u8], actual: &[u8], frame: usize) {
    if approved.len() != PIXELS
        || actual.len() != PIXELS
        || approved == actual
        || low_contrast(approved)
        || low_contrast(actual)
    {
        return;
    }
    let Some((x, y, cost)) = fit(approved, actual) else {
        return;
    };
    let difference = (x.scale - y.scale).abs();
    if difference > 18 && cost < 2000 {
        retain(
            &mut analysis.issues,
            Issue {
                kind: "shape",
                severity: 1,
                frame,
                value: difference,
                patch: None,
            },
        );
    }
    if x.shift == 0 && y.shift == 0 && (x.scale - 100).abs() <= 2 && (y.scale - 100).abs() <= 2 {
        if let Some((value, patch)) = changed_mark(approved, actual) {
            retain(
                &mut analysis.issues,
                Issue {
                    kind: "lettering",
                    severity: 1,
                    frame,
                    value,
                    patch: Some(patch),
                },
            );
        }
    }
}
pub fn analyze(raw: &[u8], camera: &str) -> Analysis {
    let mut result = Analysis::default();
    let frames: Vec<_> = raw.chunks_exact(PIXELS).collect();
    let Some(&a) = frames.first() else {
        return result;
    };
    flicker(raw, &mut result.issues);
    if low_contrast(a) {
        return result;
    }
    let last = frames.len() - 1;
    let mut motion = None;
    let mut peak_shift = (0, 0);
    let mut unmatched = 0;
    for n in (1..last).filter(|i| i % (FPS / 4) == 0).chain([last]) {
        let b = frames[n];
        if low_contrast(b) {
            unmatched = 0;
            continue;
        }
        let pose = fit(a, b);
        let cost = pose.map(|(_, _, c)| c).unwrap_or(3100);
        unmatched = if cost > 2750 { unmatched + 1 } else { 0 };
        if unmatched >= 3 {
            retain(
                &mut result.issues,
                Issue {
                    kind: "appearance",
                    severity: 1,
                    frame: n,
                    value: cost / 100,
                    patch: None,
                },
            );
        }
        let Some((x, y, cost)) = pose else {
            continue;
        };
        result.residual = Some(cost.max(result.residual.unwrap_or_default()));
        let zoom = (x.scale + y.scale) / 2 - 100;
        let ratio = (x.scale - y.scale).abs();
        if ratio > 18 && cost < 2000 {
            retain(
                &mut result.issues,
                Issue {
                    kind: "shape",
                    severity: 1,
                    value: ratio,
                    frame: n,
                    patch: None,
                },
            );
        }
        if zoom.abs() <= 2 && x.shift == 0 && y.shift == 0 && ratio <= 4 {
            if let Some((value, patch)) = changed_mark(a, b) {
                retain(
                    &mut result.issues,
                    Issue {
                        kind: "lettering",
                        frame: n,
                        severity: 1,
                        value,
                        patch: Some(patch),
                    },
                );
            }
        }
        let shift = x.shift.abs().max(y.shift.abs());
        if cost < 2200 && ratio < 16 && shift > peak_shift.1 {
            peak_shift = (n, shift);
        }
        if cost < 2200
            && n > 0
            && ratio < 16
            && motion.is_none_or(|(_, old): (usize, i32)| zoom.abs() >= old.abs())
        {
            motion = Some((n, zoom));
        }
    }
    if let Some((n, zoom)) = motion {
        result.zoom = Some(zoom);
        let Some((delta, locked)) = motion_error(camera, zoom) else {
            return result;
        };
        if locked && peak_shift.1 > 8 {
            retain(
                &mut result.issues,
                Issue {
                    kind: "drift",
                    severity: 1,
                    frame: peak_shift.0,
                    value: peak_shift.1 * 100 / SIDE as i32,
                    patch: None,
                },
            );
        }
        {
            result.motion_verified = true;
            if delta > 0 {
                retain(
                    &mut result.issues,
                    Issue {
                        kind: "camera",
                        severity: if delta >= 12 { 2 } else { 1 },
                        frame: n,
                        value: zoom,
                        patch: None,
                    },
                );
            }
        }
    }
    result
}

pub fn difference(a: &[u8], b: &[u8]) -> i32 {
    a.iter()
        .zip(b)
        .map(|(a, b)| i32::from(a.abs_diff(*b)))
        .sum::<i32>()
        / PIXELS as i32
}

// Compare each frame with the requested beginning of the hold. Consecutive
// frames alone miss a slow pull-back. This signal includes changing light or
// overlays, so it is only used to request review of the finished cut.
pub fn check_hold(raw: &[u8], hold_frames: usize, result: &mut Analysis) {
    let count = raw.len() / PIXELS;
    if !(2..=count).contains(&hold_frames) {
        return;
    }
    let start = count - hold_frames;
    let first = &raw[start * PIXELS..(start + 1) * PIXELS];
    for (frame, image) in raw.chunks_exact(PIXELS).enumerate().skip(start + 1) {
        let difference = difference(first, image);
        if difference >= 4 {
            retain(
                &mut result.issues,
                Issue {
                    kind: "hold",
                    frame,
                    severity: 1,
                    value: difference,
                    patch: None,
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // A bottle with a high-contrast outlined label and letter E.
    fn bottle(width: i32, height: i32, typo: bool) -> Vec<u8> {
        (0..PIXELS)
            .map(|i| {
                let x = 48 + ((i % SIDE) as i32 - 48) * 100 / width;
                let y = 48 + ((i / SIDE) as i32 - 48) * 100 / height;
                if (33..63).contains(&x) && (10..22).contains(&y) {
                    return 130;
                }
                if (24..72).contains(&x) && (24..84).contains(&y) {
                    if (36..60).contains(&x) && (38..60).contains(&y) {
                        if (41..45).contains(&x) && (41..57).contains(&y)
                            || (41..55).contains(&x)
                                && ((41..44).contains(&y)
                                    || (47..50).contains(&y)
                                    || (!typo && (54..57).contains(&y)))
                        {
                            return 10;
                        }
                        return 235;
                    }
                    return 50;
                }
                210
            })
            .collect()
    }
    fn sequence(other: Vec<u8>) -> Vec<u8> {
        [bottle(100, 100, false).repeat(12), other.repeat(12)].concat()
    }
    #[test]
    fn video_quality_compares_a_permanent_typo_to_the_approved_reference() {
        let frames = bottle(100, 100, true).repeat(24);
        let approved = bottle(100, 100, false);
        let mut a = analyze(&frames, "fixed");
        compare_reference(&mut a, &approved, &frames[..PIXELS], 0);
        assert!(
            a.issues
                .iter()
                .any(|d| d.kind == "lettering" && d.frame == 0 && d.patch.is_some()),
            "approved {} bytes, {a:?}",
            approved.len()
        );
    }
    #[test]
    fn video_quality_highlights_unplanned_motion_before_the_camera_returns() {
        let a = bottle(100, 100, false);
        let mut shifted = a.clone();
        for row in shifted.chunks_mut(SIDE) {
            row.rotate_right(12);
        }
        let raw = [a.repeat(12), shifted.repeat(12), a.repeat(12)].concat();
        let result = analyze(&raw, "static camera");
        assert!(
            result
                .issues
                .iter()
                .any(|i| i.kind == "drift" && i.frame >= 12 && i.frame < 24),
            "{result:?}"
        );
    }
    #[test]
    fn video_quality_flags_single_frame_flash_at_frame_seven() {
        let mut raw = bottle(100, 100, false).repeat(24);
        raw[7 * PIXELS..8 * PIXELS].fill(255);
        let a = analyze(&raw, "hold");
        assert!(
            a.issues.iter().any(|d| d.kind == "flicker" && d.frame == 7),
            "{a:?}"
        );
    }
    #[test]
    fn video_quality_detects_distortion_and_letter_change() {
        for (sample, kind) in [
            (bottle(136, 88, false), "shape"),
            (bottle(100, 100, true), "lettering"),
        ] {
            let a = analyze(&sequence(sample), "hold");
            assert!(
                a.issues.iter().any(|d| d.kind == kind && d.frame >= 12),
                "{a:?}"
            );
        }
    }
    #[test]
    fn video_quality_accepts_requested_push_and_rejects_opposite_move() {
        let raw = sequence(bottle(120, 120, false));
        let good = analyze(&raw, "Push in 20%");
        assert!(good.motion_verified && good.issues.is_empty(), "{good:?}");
        for camera in ["pull back", "ゆっくり引く", "向后拉远"] {
            let a = analyze(&raw, camera);
            assert!(a.issues.iter().any(|d| d.kind == "camera"), "{a:?}");
        }
    }
    #[test]
    fn video_quality_avoids_claims_for_flat_frames() {
        let a = analyze(&vec![90; PIXELS * 24], "slow push");
        assert!(a.issues.is_empty() && a.zoom.is_none() && !a.motion_verified);
    }

    #[test]
    fn video_quality_pull_back_then_hold_is_not_a_static_shot() {
        let still = [
            bottle(100, 100, false).repeat(72),
            bottle(80, 80, false).repeat(48),
        ]
        .concat();
        let planned = analyze(&still, "前3秒轻柔回拉，后2秒完全锁定，以静止帧收尾。");
        assert!(
            !planned.issues.iter().any(|i| i.kind == "camera"),
            "{planned:?}"
        );
    }

    #[test]
    fn video_quality_checks_only_the_requested_hold_and_reports_visible_drift() {
        let start = bottle(100, 100, false);
        let end = bottle(80, 80, false);
        let still = [start.repeat(72), end.repeat(48)].concat();
        let mut scan = Analysis::default();
        check_hold(&still, 48, &mut scan);
        assert!(scan.issues.is_empty());
        let moving = [
            start.repeat(72),
            end.repeat(12),
            bottle(76, 76, false).repeat(36),
        ]
        .concat();
        check_hold(&moving, 48, &mut scan);
        assert!(
            scan.issues
                .iter()
                .any(|i| i.kind == "hold" && i.frame == 84),
            "{scan:?}"
        );
    }

    #[test]
    fn video_quality_ignores_tiny_hold_noise_and_invalid_ranges() {
        let a = bottle(100, 100, false);
        let b = a.iter().map(|v| v + 1).collect::<Vec<_>>();
        let raw = [a, b].concat();
        let mut scan = Analysis::default();
        for frames in [0, 1, 2, usize::MAX] {
            check_hold(&raw, frames, &mut scan);
        }
        assert!(scan.issues.is_empty());
    }
}
