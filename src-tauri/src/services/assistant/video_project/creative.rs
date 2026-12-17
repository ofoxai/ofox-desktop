//! A concept selection carries only the earlier writing. A new proposal
//! cannot promote an assumption to a quote or inherit production approval.
use super::super::types::{Attachment, VideoCreativeBrief, VideoDirection, VideoSupportKind};
use super::{Message, VideoProject, INVALID};
use serde::Serialize;
use std::collections::HashSet;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Selection {
    pub direction: VideoDirection,
    pub creative_brief: Option<VideoCreativeBrief>,
}

pub(super) fn validate(plan: &VideoProject) -> Result<(), String> {
    // Old projects remain readable. Saving a *new* project separately
    // requires the brief at the tool boundary.
    let Some(brief) = &plan.creative_brief else {
        return Ok(());
    };
    let valid = |s: &str, limit| {
        !s.trim().is_empty() && s.chars().count() <= limit && !s.chars().any(char::is_control)
    };
    let mut locks = HashSet::new();
    if [
        &brief.audience,
        &brief.change,
        &brief.claim,
        &brief.mechanism,
    ]
    .iter()
    .any(|s| !valid(s, 240))
        || brief.tradeoff.as_deref().is_some_and(|s| !valid(s, 320))
        || brief.locks.len() > 8
        || brief
            .locks
            .iter()
            .any(|s| !valid(s, 240) || !locks.insert(s.trim()))
        || !(1..=8).contains(&brief.support.len())
        || brief.support.iter().any(|item| !valid(&item.text, 320))
    {
        return Err(INVALID.into());
    }
    if let Some(direction) = &plan.direction {
        let mut seen = HashSet::new();
        for concept in &direction.concepts {
            let mechanism = concept.mechanism.as_deref().ok_or(INVALID)?;
            if !valid(mechanism, 240) || !seen.insert(mechanism.trim().to_lowercase()) {
                return Err(format!(
                    "{INVALID}: give the concepts distinct narrative mechanisms"
                ));
            }
        }
        if direction
            .concepts
            .get(direction.recommended)
            .and_then(|c| c.mechanism.as_ref())
            != Some(&brief.mechanism)
        {
            return Err(format!("{INVALID}: expand the recommended mechanism"));
        }
    }
    Ok(())
}

pub(super) fn sources(
    plan: &mut VideoProject,
    current: &str,
    prior_reply: Option<&str>,
    history: &[Message],
    files: &[Attachment],
) -> Result<(), String> {
    let Some(brief) = &plan.creative_brief else {
        return Err(format!("{INVALID}: creativeBrief required"));
    };
    // The only earlier words eligible for citation are from this plan's
    // parent or its original request before the single clarification.
    let mut previous = None;
    let mut prior_text = "";
    if let Some(id) = prior_reply {
        let at = history
            .iter()
            .position(|m| {
                m.id == id && m.role == "assistant" && !m.superseded && m.status == "completed"
            })
            .ok_or(INVALID)?;
        previous = history[at]
            .video_project
            .as_ref()
            .and_then(|p| p.creative_brief.as_ref());
        if let Some(user) = history[..at]
            .iter()
            .rev()
            .find(|m| !m.superseded && m.role == "user")
        {
            prior_text = &user.content;
        }
    }
    let photos = plan
        .input_ids
        .iter()
        .filter(|id| {
            files.iter().any(|a| {
                a.id == **id
                    && matches!(
                        super::super::materials::Kind::of_mime(&a.mime_type),
                        Some(super::super::materials::Kind::Image)
                    )
            })
        })
        .count();
    if plan
        .shots
        .iter()
        .any(|s| s.photo.is_some_and(|n| usize::from(n) > photos))
    {
        return Err(format!("{INVALID}: choose only an attached image"));
    }
    check_support(
        brief,
        previous,
        [current, prior_text],
        photos,
        plan.reference_study.len(),
    )?;
    super::constraints::inherit_silence(plan, prior_text, current)?;
    for text in [prior_text, current] {
        super::review::require_visual(plan, &super::constraints::directions(text));
    }
    super::review::refresh(plan);
    Ok(())
}

fn check_support(
    brief: &VideoCreativeBrief,
    previous: Option<&VideoCreativeBrief>,
    user_text: [&str; 2],
    photos: usize,
    segments: usize,
) -> Result<(), String> {
    let quoted = |s: &str| user_text.iter().any(|text| text.contains(s));
    let protected = previous.map_or(&[][..], |b| b.locks.as_slice());
    if protected.iter().any(|s| !brief.locks.contains(s))
        || brief
            .locks
            .iter()
            .any(|s| !protected.contains(s) && !quoted(s))
    {
        return Err(format!("{INVALID}: preserve the user's exact locked text"));
    }
    for item in &brief.support {
        use VideoSupportKind::*;
        let ok = match (item.kind, item.photo, item.segment) {
            (User, None, None) => {
                quoted(&item.text)
                    || previous.is_some_and(|b| {
                        b.support
                            .iter()
                            .any(|old| old.kind == User && old.text == item.text)
                    })
            }
            (Observation, Some(n @ 1..=9), None) => n as usize <= photos,
            (Observation, None, Some(n)) => (1..=segments).contains(&n),
            (Assumption | Missing, None, None) => true,
            _ => false,
        };
        if !ok {
            return Err(format!(
                "{INVALID}: cite exact user words or one available photo or reference segment"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn video_project_support_must_be_grounded_in_the_current_sources() {
        let mut brief: VideoCreativeBrief = serde_json::from_value(json!({
            "audience":"People on the go","claim":"Identify the mark",
            "change":"Recognize the bottle","mechanism":"Reveal",
            "support":[{"kind":"user","text":"glass"},{"kind":"observation","photo":1,"text":"Front"},
                {"kind":"observation","segment":2,"text":"Slow pan"},{"kind":"assumption","text":"Morning"},
                {"kind":"missing","text":"Unverified date"}],"locks":["Front only"]
        })).unwrap();
        let words = ["Made of glass", "Front only"];
        check_support(&brief, None, words, 1, 2).unwrap();
        for (photos, segments) in [(0, 2), (1, 1)] {
            assert!(check_support(&brief, None, words, photos, segments).is_err());
        }
        let old = brief.clone();
        check_support(&brief, Some(&old), ["Choose B", ""], 1, 2).unwrap();
        brief.locks.clear();
        assert!(check_support(&brief, Some(&old), words, 1, 2).is_err());
        brief.support[0].text = "48 hours".into();
        assert!(check_support(&brief, None, words, 1, 2).is_err());
        brief.support[0].text = "glass".into();
        brief.support[1].segment = Some(1);
        assert!(check_support(&brief, None, words, 1, 2).is_err());
    }
}
