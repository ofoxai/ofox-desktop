use super::VideoProject;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    #[serde(default)]
    pub visual_required: bool,
    pub findings: Vec<Finding>,
    pub speech_ms: Vec<u32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub kind: String,
    pub start_ms: u32,
    pub end_ms: u32,
    pub evidence: String,
    pub blocking: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot_id: Option<String>,
}
use super::super::types::VideoSupportKind;
use regex::Regex;
use std::sync::LazyLock;

// Estimate the two languages independently in mixed text. This is a pacing
// check, not a claim that a voice has been recorded or a subtitle rendered.
fn estimate(line: &str, caption: bool) -> u32 {
    static UNITS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}0-9]|[\p{Latin}\p{Cyrillic}]+(?:['’][\p{Latin}\p{Cyrillic}]+)*"
    ).expect("timing units")
    });
    UNITS
        .find_iter(line)
        .map(|v| {
            let glyph = v.as_str().starts_with(|c: char| {
                c.is_ascii_digit()
                    || ('\u{2e80}'..='\u{9fff}').contains(&c)
                    || ('\u{ac00}'..='\u{d7af}').contains(&c)
            });
            match (glyph, caption) {
                (true, false) | (false, true) => 250,
                (false, false) => 400,
                (true, true) => 125,
            }
        })
        .sum()
}

fn overlap(a: &str, b: &str) -> bool {
    let words = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };
    let visible = words(b);
    let phrase = words(a).replace("如何", "").replace("怎么", "");
    if phrase.is_empty() {
        return true;
    }
    if visible.contains(&phrase) {
        return true;
    }
    let chars = phrase.chars().collect::<Vec<_>>();
    let n = if phrase.is_ascii() { 5 } else { 2 };
    chars
        .windows(n)
        .any(|part| visible.contains(&part.iter().collect::<String>()))
}

pub(crate) fn require_visual(project: &mut VideoProject, text: &str) {
    static VISUAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)(?:静音|无声|关闭声音)(?:观看|播放|时|下)?(?:也|仍|必须|要|能|可)*(?:看懂|理解|懂|读懂)|(?:legible|readable|understandable) (?:on mute|without (?:sound|audio))|無音でも(?:伝わ|わか|分か)"
    ).expect("explicit silent viewing request")
    });
    if project.script.is_some() && VISUAL.is_match(text) {
        project
            .creative_review
            .get_or_insert_with(Report::default)
            .visual_required = true;
    }
}

fn inspect(project: &VideoProject) -> Option<Report> {
    let script = project.script.as_ref()?;
    let visual_required = project
        .creative_review
        .as_ref()
        .is_some_and(|r| r.visual_required);
    let mut result = Report {
        visual_required,
        ..Default::default()
    };
    let mut flag = |kind: &str, start_ms: u32, end_ms: u32, evidence: &str, blocking: bool| {
        result.findings.push(Finding {
            kind: kind.to_owned(),
            start_ms,
            end_ms,
            evidence: evidence.chars().take(160).collect(),
            blocking,
            shot_id: None,
        });
    };
    static PROMISE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)销量第一|全网第一|百分之百|永久有效|零风险|保证见效|限量[0-9]+|(?:优惠|折扣|提升|降价|立减|好评率|有效率|满意度|save |discount )\s*[0-9]+(?:\.[0-9]+)?\s*[%％]|",
        r"\bbest[- ]selling\b|\bguaranteed\b|\brisk[- ]free\b|売上(?:第一|1)位|必ず効く"
    )).expect("claims requiring evidence")
    });
    let supported = |claim: &str| {
        project.creative_brief.as_ref().is_some_and(|brief| {
            brief.support.iter().any(|s| {
                matches!(
                    s.kind,
                    VideoSupportKind::User | VideoSupportKind::Observation
                ) && s.text.contains(claim)
            })
        })
    };
    let check_claim = |part: &str| {
        PROMISE.find_iter(part).any(|m| {
            let prefix = part[..m.start()].trim_end();
            ![
                "不承诺",
                "没有",
                "不提供",
                "不写",
                "未证实",
                "不要",
                "不得",
                "禁止",
                "not ",
                "no ",
            ]
            .iter()
            .any(|word| prefix.ends_with(word.trim()))
                && !supported(m.as_str())
        })
    };
    for (i, row) in script.rows.iter().enumerate() {
        let start = row.start_ms;
        let end = row.end_ms;
        let duration = end.saturating_sub(start);
        let speech = [row.dialogue.as_deref(), row.voiceover.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let estimated = estimate(&speech, false);
        result.speech_ms.push(estimated);
        if estimated > duration {
            flag(
                "overrun",
                start,
                end,
                &speech,
                estimated > duration.saturating_add((duration / 2).max(500)),
            );
        }
        let caption = row.subtitle.as_deref().unwrap_or_default();
        if row.visual == "…" && !project.withdrawn.is_empty() {
            flag("missing", start, end, &row.visual, true);
        }
        if estimate(caption, true) > duration {
            flag("subtitle", start, end, caption, false);
        }
        let visible = format!("{} {caption}", row.visual);
        for line in [row.dialogue.as_deref(), row.voiceover.as_deref()]
            .into_iter()
            .flatten()
        {
            if !overlap(line, &visible) {
                flag("mute", start, end, line, visual_required);
            }
        }
        if let Some(part) = [row.visual.as_str(), caption, &speech]
            .into_iter()
            .find(|p| check_claim(p))
        {
            flag("claim", start, end, part, true);
        }
        if i == 0 {
            let opening = [caption, &speech, &row.visual]
                .into_iter()
                .find(|p| p.contains(['?', '？']));
            if let Some(hook) = opening {
                if !script.rows.iter().skip(1).any(|r| {
                    [
                        Some(r.visual.as_str()),
                        r.subtitle.as_deref(),
                        r.dialogue.as_deref(),
                        r.voiceover.as_deref(),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|p| overlap(hook, p))
                }) {
                    flag("hook", start, end, hook, false);
                }
            }
        }
    }
    let premise = project
        .direction
        .as_ref()
        .and_then(|d| d.concepts.get(d.recommended))
        .map(|c| c.premise.as_str());
    let mut start = 0u32;
    for shot in &project.shots {
        let end = start.saturating_add(shot.duration.saturating_mul(1000));
        if let Some(text) = [
            // Withdrawn context isn't editable as a shot. The host omits
            // these placeholders, while required shot fields need repair.
            Some(project.title.as_str()).filter(|v| *v != "…"),
            premise.filter(|v| *v != "…"),
            Some(&shot.composition),
            Some(&shot.camera),
            shot.purpose.as_deref(),
            shot.selling_point.as_deref(),
        ]
        .into_iter()
        .flatten()
        .find(|p| check_claim(p) || (*p == "…" && !project.withdrawn.is_empty()))
        {
            result.findings.push(Finding {
                start_ms: start,
                end_ms: end,
                kind: if text == "…" { "missing" } else { "claim" }.into(),
                evidence: text.chars().take(160).collect(),
                blocking: true,
                shot_id: Some(shot.id.clone()),
            });
        }
        start = end;
    }
    Some(result)
}
pub(crate) fn refresh(project: &mut VideoProject) {
    project.creative_review = inspect(project);
}

// Recompute at the authority boundary. A saved report is a presentation
// snapshot. It must never grant production rights on its own.
pub(crate) fn blocked(project: &VideoProject, id: Option<&str>) -> bool {
    let Some(report) = inspect(project) else {
        return false;
    };
    let mut offset = 0u32;
    let span = id.and_then(|id| {
        project.shots.iter().find_map(|shot| {
            let start = offset;
            offset = offset.saturating_add(shot.duration.saturating_mul(1000));
            (shot.id == id).then_some((start, offset))
        })
    });
    report
        .findings
        .iter()
        .any(|f| f.blocking && span.is_none_or(|(start, end)| f.start_ms < end && start < f.end_ms))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn plan() -> VideoProject {
        serde_json::from_value(json!({
            "title":"A cut","shots":[
              {"id":"A","camera":"固定","composition":"一扇窗","duration":5},
              {"id":"B","camera":"固定","composition":"一张桌","duration":5},
              {"id":"C","camera":"固定","composition":"一张纸","duration":5}
            ],
            "creativeBrief":{"audience":"新手","change":"会折纸","claim":"演示","mechanism":"观察","support":[{"kind":"assumption","text":"销量第一"}]},
            "script":{"beats":[{"startMs":0,"endMs":7500,"purpose":"提出疑问","change":"期待答案"},{"startMs":7500,"endMs":15000,"purpose":"结果","change":"收尾"}],
            "rows":[
               {"startMs":0,"endMs":6000,"voiceover":"如何只用一张纸折出三角形？","visual":"窗外风景"},
               {"startMs":6000,"endMs":7000,"voiceover":"这句话无论如何也不能在一秒钟之内说完", "subtitle":"销量第一，立刻购买全新产品。","visual":"桌面"},
               {"startMs":7000,"endMs":15000,"silence":true,"visual":"留白"}
            ]}
        })).unwrap()
    }
    #[test]
    fn video_project_review_locates_risks_across_cuts_without_counting_pauses() {
        let mut p = plan();
        refresh(&mut p);
        let r = p.creative_review.as_ref().expect("review timed scripts");
        assert_eq!(r.speech_ms.len(), 3);
        assert_eq!(r.speech_ms[2], 0);
        assert!(r.speech_ms[0] < 6000 && r.speech_ms[1] > 1000);
        for kind in ["overrun", "subtitle", "claim"] {
            assert!(
                r.findings
                    .iter()
                    .any(|f| f.kind == kind && f.start_ms == 6000 && f.end_ms == 7000),
                "{kind}"
            );
        }
        assert!(r.findings.iter().any(|f| f.kind == "hook" && !f.blocking));
        assert!(r
            .findings
            .iter()
            .any(|f| f.kind == "mute" && f.start_ms == 0 && !f.blocking));
        assert!(blocked(&p, None) && blocked(&p, Some("B")));
        assert!(!blocked(&p, Some("A")) && !blocked(&p, Some("C")));
    }
    #[test]
    fn video_project_review_rechecks_after_correction_and_requires_visual_when_requested() {
        let mut p = plan();
        p.creative_review = Some(Report {
            visual_required: true,
            ..Default::default()
        });
        let row = &mut p.script.as_mut().unwrap().rows[1];
        row.voiceover = Some("折叠".into());
        row.subtitle = Some("折叠".into());
        refresh(&mut p);
        assert!(blocked(&p, Some("A")) && blocked(&p, Some("B")));
        let script = p.script.as_mut().unwrap();
        script.rows[0].subtitle = script.rows[0].voiceover.clone();
        script.rows[2].visual = "展示折出的三角形".into();
        refresh(&mut p);
        assert!(!blocked(&p, None));
        p.script = None;
        refresh(&mut p);
        assert!(p.creative_review.is_none());
    }

    #[test]
    fn video_project_review_checks_actual_prompt_and_does_not_treat_a_crop_as_a_claim() {
        let mut p = plan();
        p.script.as_mut().unwrap().rows[1].subtitle = None;
        p.script.as_mut().unwrap().rows[1].voiceover = Some("好".into());
        p.shots[0].composition = "上方预留 20% 留白".into();
        p.shots[0].camera = "镜头推进 5%".into();
        assert!(!blocked(&p, None));
        p.shots[2].purpose = Some("销量第一".into());
        assert!(blocked(&p, Some("C")) && !blocked(&p, Some("B")));
        p.title = "保证见效".into();
        assert!(blocked(&p, Some("B")));
    }
}
