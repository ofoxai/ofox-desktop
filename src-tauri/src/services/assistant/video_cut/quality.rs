//! Offline evidence for a single model output or a revision of the current
//! timeline. Severity describes a measurable deviation, never a semantic
//! verdict. A person must still check small text, product facts and intent.
mod input;
mod metadata;
mod signal;
use super::*;
use crate::services::assistant::types::VideoShot;
use regex::Regex;
use signal::{Analysis, PIXELS};
use std::sync::LazyLock;
use tokio::{
    sync::Semaphore,
    time::{timeout, Duration},
};
static SLOT: Semaphore = Semaphore::const_new(1);
const QUALITY: &str = "assistant_video_quality_unavailable";

/// Only unambiguous, timed instructions for the end of the shot. A locked
/// focus, a still at the beginning or a hold of unknown length is insufficient.
pub(super) fn closing_hold_frames(shot: &VideoShot) -> Option<usize> {
    static HOLD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?ix)(?:",
            r"(?:最[后後]の?|末尾の?|片尾|结尾|ラスト|^后)\s*([0-9]{1,2}|[一二两三四五六七八九十])\s*秒(?:間)?\s*",
            r"(?:は|を|完全|稳定|稳稳|保持|画面|镜头|静止)*\s*(?:锁定(?:镜头|画面)?|定格(?:不动)?|固定|静止(?:する)?|フリーズ)",
            r"|(?:片尾|结尾|末尾|最后)\s*(?:定格|静止)\s*([0-9]{1,2}|[一二两三四五六七八九十])\s*秒",
            r"|\b(?:last|final)\s+([0-9]{1,2}|one|two|three)\s*s(?:ec(?:ond)?s?)?\s+(?:are\s+)?",
            r"(?:held\s*still|locked\s+off|static|frozen|hold\s*still|freeze)",
            r"|\b(?:hold(?:\s+still)?|freeze)(?:\s+for)?\s+(?:the\s+)?(?:last|final)\s+",
            r"([0-9]{1,2}|one|two|three)\s*s(?:ec(?:ond)?s?)?",
            r"|\b(?:hold|freeze)\s+(?:the\s+)?(?:last|final)\s+frame\s+for\s+",
            r"([0-9]{1,2}|one|two|three)\s*s(?:ec(?:ond)?s?)?",
            r"|\b(?:hold\s+still|freeze)\s+for\s+([0-9]{1,2}|one|two|three)\s*s(?:ec(?:ond)?s?)?\s+at\s+the\s+end",
            r")\s*$",
        )).expect("timed closing hold")
    });
    static NEGATED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:不(?:要|应|再|必|用|需要|能|可)?|禁止|避免|取消|无需)\s*(?:在)?\s*",
            r"(?:(?:最后|末尾|片尾|结尾)(?:\s*\S{1,2}\s*秒)?)?\s*",
            r"(?:完全|稳定|稳稳|保持|画面|镜头)*\s*(?:定格|静止|固定|锁定(?:镜头|画面|\s*$))",
            r"|(?:静止|固定|フリーズ)(?:なし|しない|せず)",
            r"|\b(?:not|never|no|avoid|don't|don’t)\s+(?:a\s+)?",
            r"(?:hold|freeze|frozen|static|(?:keep\s+)?(?:the\s+)?(?:last|final)\s+\S{1,6}\s*(?:seconds?|s)\b)",
        )).expect("negated hold")
    });
    let mut timed = None;
    for text in [&shot.camera, &shot.composition] {
        for clause in text.split(['。', '、', '，', '；', ',', ';', '.', '\n']) {
            if NEGATED.is_match(clause) {
                return None;
            }
            let Some(captures) = HOLD.captures(clause.trim()) else {
                continue;
            };
            let digits = captures.iter().skip(1).flatten().next()?.as_str();
            let seconds = match digits.to_ascii_lowercase().as_str() {
                "一" | "one" => 1,
                "二" | "两" | "two" => 2,
                "三" | "three" => 3,
                "四" => 4,
                "五" => 5,
                "六" => 6,
                "七" => 7,
                "八" => 8,
                "九" => 9,
                "十" => 10,
                _ => digits.parse::<u32>().ok()?,
            };
            if !(1..=shot.duration).contains(&seconds) || timed.is_some_and(|s| s != seconds) {
                return None;
            }
            timed = Some(seconds);
        }
    }
    timed.map(|s| s as usize * 24)
}

/// Called after checking the enclosing message, owner and region.
pub(super) fn matches_output(f: &Attachment, t: &Timeline) -> bool {
    let Some(cut) = f.details.as_ref().and_then(|d| d.get("videoCut")) else {
        return false;
    };
    let ids = t
        .clips
        .iter()
        .map(|c| c.source_id.as_deref())
        .collect::<Option<Vec<_>>>();
    ids.is_some()
        && t.output_id.as_ref() == Some(&f.id)
        && metadata::matches(
            cut,
            &json!({"sourceIds":ids,"clips":t.clips,"mix":t.mix,"layer":t.layer,"framing":t.framing}),
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    #[serde(flatten)]
    pub scope: Scope,
    pub version: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reference {
    id: String,
    kind: &'static str,
    #[serde(skip)]
    format: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    difference: Option<i32>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub kind: &'static str,
    pub severity: u8,
    pub frame: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    compare_frame: Option<usize>,
    pub value: i32,
    pub patch: Option<(usize, usize)>,
    pub cut: bool,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub shot_id: String,
    pub source_id: String,
    pub severity: u8,
    pub penalty: u32,
    pub manual: Vec<String>,
    pub issues: Vec<Issue>,
    pub references: Vec<Reference>,
    pub zoom: Option<i32>,
    pub frames: usize,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    version: String,
    budget_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    review: Option<review::Checks>,
    output_id: Option<String>,
    reports: Vec<Report>,
}
fn append(
    report: &mut Report,
    analysis: Analysis,
    offset: Option<usize>,
    hold_start: Option<usize>,
) {
    if offset.is_none() {
        if !analysis.motion_verified {
            report.manual.push("movement".into());
        }
        report.zoom = analysis.zoom;
        report.penalty += analysis.residual.unwrap_or(3100) as u32;
    }
    for item in analysis.issues {
        report.issues.push(Issue {
            kind: item.kind,
            severity: item.severity,
            frame: item.frame + offset.unwrap_or_default(),
            compare_frame: hold_start.filter(|_| item.kind == "hold"),
            value: item.value,
            patch: item.patch,
            cut: offset.is_some(),
        });
    }
    report.severity = report
        .issues
        .iter()
        .map(|i| i.severity)
        .max()
        .unwrap_or_default();
    if offset.is_none() {
        for issue in &report.issues {
            report.penalty += 10_000 * u32::from(issue.severity) + issue.value.unsigned_abs();
        }
    }
}
async fn inspect(
    project: Arc<Project>,
    shot_id: String,
    source_id: String,
    range: Option<(u64, u64)>,
) -> Result<Report, String> {
    let sample = blocking({
        let shot = shot_id.clone();
        let source = source_id.clone();
        move || project.sample(&shot, &source)
    })
    .await?;
    let mut raw = sample.decode("video", "mov", sample.frames).await?;
    // Compare exactly the kept interval. Hidden frames, including unused
    // endpoints, cannot affect which take replaces a user's current cut.
    let (start, requested) = range.unwrap_or((0, sample.frames as u64));
    let end = start
        .checked_add(requested)
        .filter(|&v| v <= sample.frames as u64)
        .ok_or(QUALITY)?;
    let (start, requested) = (start as usize, requested as usize);
    if start >= raw.len() / PIXELS || requested == 0 {
        return Err(QUALITY.into());
    }
    raw.truncate((end as usize) * PIXELS);
    raw.drain(..start * PIXELS);
    let frames = raw.len() / PIXELS;
    let mut report = Report {
        shot_id,
        source_id,
        severity: 0,
        penalty: 0,
        issues: vec![],
        manual: vec!["lettering".into(), "productDetails".into()],
        references: vec![],
        zoom: None,
        frames,
    };
    if frames + 1 < requested {
        report.issues.push(Issue {
            kind: "short",
            severity: 2,
            frame: frames - 1,
            compare_frame: None,
            value: (requested - frames) as i32,
            patch: None,
            cut: false,
        });
    }
    let mut approved = Vec::new();
    for mut r in sample.reference.clone() {
        if (r.kind == "ending" && end < sample.frames as u64) || (r.kind == "opening" && start != 0)
        {
            continue;
        }
        let data = sample.decode(r.kind, r.format, 1).await?;
        let index = if r.kind == "ending" { frames - 1 } else { 0 };
        let difference = signal::difference(&data, &raw[index * PIXELS..]);
        r.difference = Some(difference);
        report.penalty += difference as u32;
        let threshold = if r.kind == "product" { 55 } else { 32 };
        if difference > threshold {
            report.issues.push(Issue {
                kind: r.kind,
                severity: 1,
                frame: index,
                compare_frame: None,
                value: difference,
                patch: None,
                cut: false,
            });
        }
        approved.push((data, index));
        report.references.push(r);
    }
    if !report.references.iter().any(|r| r.kind == "product") {
        report.manual.push("noProduct".into());
    }
    let analysis = blocking(move || {
        let mut result = signal::analyze(&raw, &sample.camera);
        for (reference, index) in approved {
            signal::compare_reference(
                &mut result,
                &reference,
                &raw[index * PIXELS..(index + 1) * PIXELS],
                index,
            );
        }
        Ok(result)
    })
    .await?;
    append(&mut report, analysis, None, None);
    for issue in &mut report.issues {
        issue.frame += start;
    }
    Ok(report)
}

/// Compare only reports sharing the same shot and reference set. Lower
/// penalties describe less measured divergence. No score waives review.
pub(in crate::services::assistant) async fn candidate(
    store: AssistantStore,
    scope: Scope,
    apex: String,
    shot_id: String,
    source_id: String,
    range: Option<(u64, u64)>,
) -> Result<Report, String> {
    let project = Arc::new(Project { store, scope, apex });
    let _permit = SLOT.acquire().await.map_err(|_| QUALITY)?;
    timeout(
        Duration::from_secs(120),
        inspect(project, shot_id, source_id, range),
    )
    .await
    .map_err(|_| QUALITY)?
}

impl AssistantHost {
    pub async fn video_quality(self: &Arc<Self>, request: Request) -> Result<Review, String> {
        let scope = request.scope;
        let identity = self.identity().await?;
        let generation = scope.expected_generation;
        if scope.expected_owner != identity.owner {
            return Err(IDENTITY_CHANGED.into());
        }
        self.ensure_current(&identity, generation).await?;
        for s in [&scope.session_id, &scope.message_id, &request.version] {
            validate_id(s)?;
        }
        let mut revoke = self.video_revocation.subscribe();
        let project = Arc::new(Project {
            store: self.store(&identity.owner)?,
            scope,
            apex: identity.apex.clone(),
        });
        let scan = async {
            let input::Output {
                timeline,
                sample,
                budget_version,
                mut cues,
            } = blocking({
                let project = project.clone();
                let version = request.version.clone();
                move || project.output_sample(&version)
            })
            .await?;
            let mut reports = Vec::new();
            for (clip, cue) in timeline.clips.iter().zip(&mut cues) {
                self.ensure_current(&identity, generation).await?;
                let source = clip.source_id.clone().ok_or(QUALITY)?;
                if clip.photo_move.is_some() {
                    // Local image moves have no model video to inspect. Read
                    // the actual cut below and show only authorized photos.
                    let mut manual = vec!["lettering".into(), "productDetails".into()];
                    if cue.photo.is_none() {
                        manual.push("noProduct".into());
                    }
                    reports.push(Report {
                        shot_id: clip.shot_id.clone(),
                        source_id: source,
                        severity: 0,
                        penalty: 0,
                        manual,
                        issues: vec![],
                        references: cue.photo.take().into_iter().collect(),
                        zoom: None,
                        frames: 0,
                    });
                    continue;
                }
                let result = candidate(
                    project.store.clone(),
                    project.scope.clone(),
                    project.apex.clone(),
                    clip.shot_id.clone(),
                    source.clone(),
                    None,
                )
                .await;
                // User-edited clips may have no approved AI source. Never
                // silently substitute another clip or imply it passed.
                reports.push(result.unwrap_or_else(|_| Report {
                    shot_id: clip.shot_id.clone(),
                    source_id: source,
                    severity: 0,
                    penalty: 0,
                    manual: vec!["unavailable".into()],
                    issues: vec![],
                    references: vec![],
                    zoom: None,
                    frames: 0,
                }));
            }
            let mut review = None;
            if let Some(sample) = sample {
                let _permit = SLOT.acquire().await.map_err(|_| QUALITY)?;
                let raw = sample.decode("video", "mov", sample.frames).await?;
                if raw.len() / PIXELS != sample.frames {
                    return Err(QUALITY.into());
                }
                review = Some(review::check(&project, sample.work_dir(), &raw, &timeline).await);
                let lengths = timeline
                    .clips
                    .iter()
                    .map(|c| c.frames as usize)
                    .collect::<Vec<_>>();
                reports = blocking(move || {
                    let mut start = 0;
                    for ((report, len), cue) in reports.iter_mut().zip(lengths).zip(cues) {
                        let end = start + len;
                        let pixels = &raw[start * PIXELS..end * PIXELS];
                        let mut scan = signal::analyze(pixels, "");
                        signal::check_hold(pixels, cue.hold, &mut scan);
                        append(report, scan, Some(start), Some(end - cue.hold));
                        start = end;
                    }
                    Ok(reports)
                })
                .await?;
            }
            self.ensure_current(&identity, generation).await?;
            let result = Review {
                version: request.version,
                budget_version,
                output_id: timeline.output_id,
                review,
                reports,
            };
            let current = blocking(move || {
                let record = project.store.load_record(&project.scope.session_id)?;
                let plan = project.plan(&record)?;
                if timeline::version(plan) != Some(&result.version)
                    || plan.production.as_ref().map(|q| &q.version)
                        != result.budget_version.as_ref()
                {
                    return Err(timeline::STALE.into());
                }
                Ok(result)
            })
            .await?;
            self.ensure_current(&identity, generation).await?;
            Ok(current)
        };
        tokio::select! {
            _=revoke.changed()=>Err(IDENTITY_CHANGED.into()),
            result=timeout(Duration::from_secs(300),scan)=>result.map_err(|_|QUALITY)?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hold(camera: &str, composition: &str) -> Option<usize> {
        let shot: VideoShot = serde_json::from_value(json!({
            "duration": 5,
            "camera": camera,
            "composition": composition,
        }))
        .unwrap();
        closing_hold_frames(&shot)
    }

    #[test]
    fn video_quality_only_explicit_closing_holds_are_timed() {
        for camera in [
            "前3秒轻柔回拉并稳定在完整瓶身正面，后2秒完全锁定。保持焦点清晰、不旋转，以静止帧收尾。",
            "最后两秒稳稳定格",
            "拉远，片尾定格 2 秒。",
            "先推近，再拉远，最后 2 秒定格不动。",
            "最后 2 秒锁定镜头。",
            "Hold still for the final 2 seconds.",
            "Hold the final frame for 2 seconds.",
            "Freeze for 2s at the end.",
            "The last 2s are locked off",
            "最後の2秒は静止",
        ] {
            assert_eq!(hold(camera, ""), Some(48), "{camera}");
        }
        assert_eq!(hold("前3秒轻回拉", "最后2秒稳定定格"), Some(48));
        assert_eq!(hold("最后3秒定格", "最后2秒稳定定格"), None);
        assert_eq!(hold("最后两秒不要定格", "最后2秒保持静止"), None);
        assert_eq!(hold("Do not freeze.", "Hold still for the last 2s"), None);
        for camera in [
            "前两秒不动，再推近。",
            "最后两秒不要定格",
            "不用最后2秒定格",
            "不要最后两秒完全锁定",
            "不要片尾定格 2 秒",
            "不需要在最后两秒定格",
            "Do not keep the last 2s static",
            "最后两秒锁定焦点",
            "最后两秒保持不旋转",
            "最后两秒保持主体静止，镜头继续运动",
            "第3秒后2秒拉远",
            "最后20秒定格",
            "最后0秒定格",
            "Don't hold still for the final 2 seconds",
            "Hold for two seconds, then pull back",
            "最後の2秒は静止しない",
        ] {
            assert_eq!(hold(camera, ""), None, "{camera}");
        }
    }
}
