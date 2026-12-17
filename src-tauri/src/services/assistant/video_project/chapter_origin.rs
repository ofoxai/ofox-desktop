//! A chapter continues the visible parent's creative work. The model receives
//! just the goal. The local digest also covers any manual writing edits.
use super::super::{
    attachments,
    types::{validate_id, Attachment, VideoCreativeBrief},
};
use super::{VideoProject, INVALID};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

pub(super) struct Origin {
    pub goal: Option<Value>,
    digest: [u8; 32],
}

impl Origin {
    pub fn capture(parent: &VideoProject) -> Option<Self> {
        let chapter = parent.chapter.as_ref()?;
        let seconds = parent
            .shots
            .iter()
            .try_fold(0u32, |sum, shot| sum.checked_add(shot.duration))?;
        if chapter.seconds != seconds || super::script::validate(parent, seconds).is_err() {
            return None;
        }
        let digest = Self::digest(parent)?;
        let goal=parent.creative_brief.as_ref().map(|brief| json!({
            "audience":brief.audience,"change":brief.change,"claim":brief.claim,"locks":brief.locks
        }));
        Some(Self { goal, digest })
    }

    fn digest(parent: &VideoProject) -> Option<[u8; 32]> {
        let content = serde_json::to_vec(&(
            &parent.title,
            &parent.chapter,
            &parent.input_ids,
            &parent.shots,
            &parent.creative_brief,
            &parent.script,
            &parent.direction,
            &parent.visual_direction,
            &parent.reference_study,
            &parent.product,
            &parent.withdrawn,
            &parent.defaults,
            parent
                .production
                .as_ref()
                .and_then(|b| b.product.as_ref())
                .and_then(|p| p.verified_facts()),
        ))
        .ok()?;
        Some(Sha256::digest(content).into())
    }

    pub fn check(&self, parent: &VideoProject, next: &VideoProject) -> Result<(), String> {
        if Self::digest(parent) != Some(self.digest)
            || parent.apex != next.apex
            || parent.chapter.as_ref().and_then(|c| c.next()) != next.chapter
            || next.chapter.is_none()
        {
            return Err(format!("{INVALID}: the previous chapter changed"));
        }
        if let Some(old) = &parent.creative_brief {
            let new = next.creative_brief.as_ref().ok_or(INVALID)?;
            if goal(old) != goal(new) {
                return Err(format!(
                    "{INVALID}: keep the previous chapter's audience, change and claim"
                ));
            }
        }
        Ok(())
    }
}

fn goal(brief: &VideoCreativeBrief) -> (&str, &str, &str) {
    (&brief.audience, &brief.change, &brief.claim)
}

/// Do not read media into a continuation prompt. Recheck availability in the
/// save transaction, even when its attachment metadata still says ready.
pub(super) fn check_inputs(
    root: &Path,
    files: &[Attachment],
    ids: &[String],
) -> Result<(), String> {
    for id in ids {
        validate_id(id)?;
        let file = files
            .iter()
            .find(|a| a.id == *id && a.selectable())
            .ok_or(attachments::UNREADABLE)?;
        let (_, size) = attachments::open_written(&root.join(id), file.size_bytes)?;
        if size == 0 || size != file.size_bytes {
            return Err(attachments::UNREADABLE.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_chapter_rejects_goal_drift_stale_edits_missing_sources_and_invalid_tracks() {
        let parent:VideoProject=serde_json::from_value(json!({
            "apex":"ofox.ai","title":"Glass","chapter":super::super::VideoChapter::first(Some(75)),
            "creativeBrief":{"audience":"Learners","claim":"Look at the edge","change":"Check the frame","mechanism":"Show","support":[{"kind":"assumption","text":"Teach by example"}]},
            "shots":[{"duration":15,"composition":"Glass","camera":"Pan"},{"duration":15,"composition":"Leaf","camera":"Still"}],
            "script":{"beats":[{"startMs":0,"endMs":30000,"purpose":"Reveal","change":"Learn"}],
                "rows":[{"startMs":0,"endMs":30000,"visual":"Framing","silence":true}]}
        })).unwrap();
        let origin = Origin::capture(&parent).unwrap();
        assert_eq!(origin.goal.as_ref().unwrap()["claim"], "Look at the edge");
        let mut next = parent.clone();
        next.chapter = parent.chapter.as_ref().unwrap().next();
        next.shots[1].camera = "Tilt".into();
        origin.check(&parent, &next).unwrap();
        let mut changed = parent.clone();
        changed.shots[0].composition = "Bottle".into();
        assert!(origin.check(&changed, &next).is_err());
        changed.script.as_mut().unwrap().rows[0].end_ms = 30001;
        assert!(Origin::capture(&changed).is_none());
        next.creative_brief.as_mut().unwrap().change = "Get followers".into();
        assert!(origin.check(&parent, &next).is_err());
        let root = tempfile::tempdir().unwrap();
        let id = super::super::id();
        let file:Attachment=serde_json::from_value(json!({"id":id,"name":"shot.png","mimeType":"image/png","sizeBytes":5,"status":"ready"})).unwrap();
        let files = [file];
        let ids = [id.clone()];
        assert!(check_inputs(root.path(), &files, &ids).is_err());
        std::fs::write(root.path().join(&id), b"image").unwrap();
        check_inputs(root.path(), &files, &ids).unwrap();
        std::fs::write(root.path().join(&id), b"cut").unwrap();
        assert!(check_inputs(root.path(), &files, &ids).is_err());
    }
}
