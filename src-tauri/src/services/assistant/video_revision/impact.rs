//! A local change describes additional work, never a new order. Keep old
//! receipts and asset IDs, but only a fresh review can approve another run.
use super::super::video_budget::{amount, Budget, ReviewState};
use super::{Deserialize, Serialize, VideoProject, STALE};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Impact {
    #[serde(default)]
    basis: Option<Basis>,
    pub visual: Vec<String>,
    pub neighbors: Vec<String>,
    pub voice: bool,
    #[serde(default)]
    pub speech_rows: Vec<usize>,
    pub quotes: Vec<Line>,
    pub history: Vec<Archive>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub shot_id: String,
    pub usd: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Archive {
    pub quoted_at: i64,
    pub costs: Vec<String>,
    pub original_ids: Vec<String>,
    pub planning_usd: Option<String>,
    pub selections: Vec<(String, String)>,
    pub limit_usd: Option<String>,
}

fn archive(q: &Budget) -> Result<Archive, String> {
    let mut old = Archive {
        quoted_at: q.quoted_at,
        costs: vec![],
        original_ids: vec![],
        planning_usd: q.planning_usd.clone(),
        selections: q
            .rows
            .iter()
            .filter_map(|r| Some((r.shot_id.clone(), r.requested_model.clone()?)))
            .collect(),
        limit_usd: q.custom_limit.then(|| q.limit_usd.clone()),
    };
    let mut record = |value: Option<&String>| -> Result<(), String> {
        let value = value.ok_or(STALE)?;
        amount(value)?;
        old.costs.push(value.clone());
        Ok(())
    };
    if let Some(r) = &q.review {
        if matches!(r.state, ReviewState::Making | ReviewState::Paused) {
            return Err(STALE.into());
        }
        record(Some(&r.spent_usd))?;
        for f in &r.frames {
            old.original_ids.push(f.attachment_id.clone());
            old.original_ids.extend(f.end_id.clone());
        }
    }
    if let Some(f) = &q.filming {
        if !matches!(f.state.as_str(), "completed" | "cancelled") {
            return Err(STALE.into());
        }
        old.original_ids.extend(f.output_id.clone());
        for job in &f.jobs {
            if !matches!(
                job.status.as_str(),
                "completed" | "cancelled" | "failed" | "stopped"
            ) {
                return Err(STALE.into());
            }
            record(job.cost_usd.as_ref())?;
            old.original_ids.extend(job.output_id.clone());
        }
    }
    if let Some(n) = &q.narration {
        if n.status != "planned" {
            // A finished recording can exceed the slot, and a confirmed
            // rejection can cost zero. Both still require a known receipt.
            if !matches!(n.status.as_str(), "completed" | "tooLong" | "failed") {
                return Err(STALE.into());
            }
            record(n.cost_usd.as_ref())?;
            old.original_ids.extend(n.output_id.clone());
        }
    }
    for r in &q.retakes {
        // Match the settled states used for a subsequent retake. An
        // outstanding query or download must still be resolved in place.
        if !matches!(r.status.as_str(), "completed" | "paused") {
            return Err(STALE.into());
        }
        record(r.cost_usd.as_ref())?;
        old.original_ids.extend(r.output_id.clone());
        old.original_ids.extend(r.cut_id.clone());
    }
    Ok(old)
}

// Compare against the last produced (or initial) draft, not just the
// previous keystroke. A later caption edit must not clear a pending reshoot.
// Keep only digests so withdrawn copy cannot be fed into a new production.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Basis {
    shots: Vec<(String, String)>,
    speech: String,
    #[serde(default)]
    lines: Vec<String>,
    narration_removed: bool,
}

fn digest(value: impl Serialize) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&value).map_err(|_| STALE)?)
    ))
}

fn basis(p: &VideoProject) -> Result<Basis, String> {
    let mut shots = vec![];
    let rows = p
        .script
        .as_ref()
        .map(|s| s.rows.as_slice())
        .unwrap_or_default();
    let premise = p
        .direction
        .as_ref()
        .and_then(|d| d.concepts.get(d.recommended))
        .map(|c| c.premise.as_str());
    let mut time = 0u32;
    for (index, shot) in p.shots.iter().enumerate() {
        let start = time;
        time = time
            .checked_add(shot.duration.checked_mul(1000).ok_or(STALE)?)
            .ok_or(STALE)?;
        let visuals = rows
            .iter()
            .filter(|r| r.start_ms < time && r.end_ms > start)
            .map(|r| &r.visual)
            .collect::<Vec<_>>();
        let scene = (&p.title, premise, &p.product, shot, visuals);
        let hash = if let Some(direction) = &p.visual_direction {
            // Compare the actual cast of this shot. Another appearance being
            // added or removed elsewhere does not change this shot's cast.
            let cast = direction
                .characters
                .iter()
                .filter(|actor| actor.shots.contains(&(index + 1)))
                .map(|actor| (&actor.name, &actor.appearance))
                .collect::<Vec<_>>();
            digest((
                scene,
                &direction.styles,
                &direction.skills,
                &direction.look,
                cast,
            ))?
        } else {
            // Existing projects already store digests of this exact tuple.
            digest(scene)?
        };
        shots.push((shot.id.clone(), hash));
    }
    let speech = digest(
        rows.iter()
            .map(|r| (&r.dialogue, &r.voiceover))
            .collect::<Vec<_>>(),
    )?;
    Ok(Basis {
        shots,
        speech,
        lines: rows
            .iter()
            .map(|r| digest((&r.dialogue, &r.voiceover)))
            .collect::<Result<_, _>>()?,
        narration_removed: false,
    })
}

pub(super) fn invalidate(
    p: &mut VideoProject,
    before: &VideoProject,
    _ids: &[String],
) -> Result<(), String> {
    let mut result = Impact {
        history: before
            .revision_impact
            .as_ref()
            .map(|i| i.history.clone())
            .unwrap_or_default(),
        ..Default::default()
    };
    if let Some(q) = &before.production {
        result.history.push(archive(q)?);
    }
    let completed = before
        .production
        .as_ref()
        .and_then(|q| q.filming.as_ref())
        .is_some_and(|f| f.state == "completed");
    let mut original = match before
        .revision_impact
        .as_ref()
        .and_then(|v| v.basis.as_ref())
        .filter(|_| !completed)
    {
        Some(b) => b.clone(),
        None => basis(before)?,
    };
    original.narration_removed |= before
        .production
        .as_ref()
        .and_then(|b| b.narration.as_ref())
        .is_some_and(|n| super::withdrawal::contains(&n.script.text, &p.withdrawn));
    let current = basis(p)?;
    result.voice = original.narration_removed || current.speech != original.speech;
    if !original.lines.is_empty() {
        result.speech_rows = current
            .lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| (original.lines.get(i) != Some(line)).then_some(i))
            .collect();
    }
    for (shot_id, hash) in current.shots {
        let previous = original
            .shots
            .iter()
            .find(|(i, _)| i == &shot_id)
            .ok_or(STALE)?;
        if previous.1 != hash {
            let usd = if let Some(q) = &before.production {
                q.rows
                    .iter()
                    .find(|r| r.shot_id == shot_id)
                    .and_then(|r| r.selected.as_ref())
                    .and_then(|v| v.cost_usd.clone())
            } else {
                before
                    .revision_impact
                    .as_ref()
                    .and_then(|i| i.quotes.iter().find(|r| r.shot_id == shot_id))
                    .and_then(|r| r.usd.clone())
            };
            result.visual.push(shot_id.clone());
            result.quotes.push(Line { shot_id, usd });
        }
    }
    result.basis = Some(original);
    let order = before
        .timeline
        .as_ref()
        .map(|t| {
            t.clips
                .iter()
                .map(|s| s.shot_id.as_str())
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| before.shots.iter().map(|s| s.id.as_str()).collect());
    for pair in order.windows(2) {
        for (a, b) in [(pair[0], pair[1]), (pair[1], pair[0])] {
            if result.visual.iter().any(|v| v == a)
                && !result
                    .visual
                    .iter()
                    .chain(&result.neighbors)
                    .any(|v| v == b)
            {
                result.neighbors.push(b.to_owned());
            }
        }
    }
    p.revision_impact = Some(result);
    p.production = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn video_revision_visual_withdrawal_keeps_the_review_history_and_scopes_reshoots() {
        use super::super::withdrawal::{apply, Request};
        let original: VideoProject = serde_json::from_value(json!({
            "title":"Summer",
            "creativeBrief":{"audience":"Readers","mechanism":"Match","claim":"Summer","change":"Recall",
                "support":[{"kind":"user","text":"Moonstone earrings"},{"kind":"user","text":"Indigo light"}]},
            "visualDirection":{"styles":["anime"],"skills":["identity"],"look":"Indigo light",
                "characters":[{"name":"Rin","appearance":"Moonstone earrings","shots":[1,3]}]},
            "shots":(["a","b","c"].map(|id|json!({"id":id,"duration":5,"purpose":"show","composition":"front","camera":"hold"}))),
            "production":{"version":"old","quotedAt":1,"inputIds":[],"rows":[],"videoUsd":"1","firstUsd":"1","reserveUsd":"0.2",
                "limitUsd":"1.2","customLimit":true,"belowEstimate":false,"complete":true,
                "review":{"state":"ready","frames":[{"shotId":"a","attachmentId":"still"}],"spentUsd":"0.06"}}
        })).unwrap();
        let mut draft = original.clone();
        let ids = apply(
            &mut draft,
            &Request {
                text: "Moonstone earrings".into(),
            },
        )
        .unwrap();
        invalidate(&mut draft, &original, &ids).unwrap();
        let impact = draft.revision_impact.as_ref().unwrap();
        assert_eq!(impact.visual, ["a", "c"]);
        assert_eq!(impact.neighbors, ["b"]);
        assert!(!impact.voice && draft.production.is_none());
        assert!(!serde_json::to_string(impact).unwrap().contains("Moonstone"));

        let mut next = draft.clone();
        invalidate(&mut next, &draft, &[]).unwrap();
        assert_eq!(next.revision_impact.as_ref().unwrap().visual, ["a", "c"]);
        let ids = apply(
            &mut draft,
            &Request {
                text: "Indigo light".into(),
            },
        )
        .unwrap();
        invalidate(&mut draft, &next, &ids).unwrap();
        let final_impact = draft.revision_impact.unwrap();
        assert_eq!(final_impact.visual, ["a", "b", "c"]);
        assert_eq!(final_impact.history.len(), 1);
        assert_eq!(final_impact.history[0].costs, ["0.06"]);
        assert_eq!(final_impact.history[0].original_ids, ["still"]);
    }

    #[test]
    fn video_revision_visual_preserves_pre_direction_snapshot_digests() {
        let plan: VideoProject = serde_json::from_value(json!({
            "title":"Summer","shots":[{"id":"a","duration":5,"composition":"front","camera":"hold"}]
        }))
        .unwrap();
        let previous = digest((
            &plan.title,
            None::<&str>,
            &plan.product,
            &plan.shots[0],
            Vec::<&str>::new(),
        ))
        .unwrap();
        assert_eq!(basis(&plan).unwrap().shots[0].1, previous);
    }

    #[test]
    fn video_revision_archives_settled_rejections_but_never_unknown_work() {
        let mut saved = json!({
            "version":"q","quotedAt":1,"inputIds":[],"rows":[],"videoUsd":"1","firstUsd":"1","reserveUsd":"0.2",
            "limitUsd":"1.2","customLimit":true,"belowEstimate":false,"complete":true,
            "filming":{"state":"completed","jobs":[]},
            "retakes":[{"callId":"call","status":"paused","costUsd":"0","offer":{
                "timelineVersion":"cut","version":"q","number":1,"shotId":"s","sourceId":"media",
                "instruction":"pull back","title":"Bottle","model":"video","duration":5,
                "costUsd":"0.1","totalUsd":"1.1","limitUsd":"1.2","raise":false
            }}]
        });
        let inspect = |q: &serde_json::Value| archive(&serde_json::from_value(q.clone()).unwrap());
        assert_eq!(inspect(&saved).unwrap().costs, ["0"]);
        for state in ["queryPaused", "downloadFailed", "queued"] {
            saved["retakes"][0]["status"] = json!(state);
            assert!(inspect(&saved).is_err());
        }
        saved["retakes"][0]["status"] = json!("paused");
        saved["retakes"][0]["costUsd"] = json!(null);
        assert!(inspect(&saved).is_err());
        saved["retakes"] = json!([]);
        saved["filming"]["state"] = json!("cancelled");
        saved["narration"] = json!({
            "script":{"text":"intro","model":"voice","voice":"test","language":"en","offsetMs":0},
            "estimateUsd":"0.02","costUsd":"0.02","status":"tooLong","outputId":"recording"
        });
        let old = inspect(&saved).unwrap();
        assert_eq!(old.original_ids, ["recording"]);
        assert_eq!(old.costs, ["0.02"]);
        saved["narration"] = json!({
            "script":{"text":"intro","model":"voice","voice":"test","language":"en","offsetMs":0},
            "estimateUsd":"0.02","costUsd":"0","status":"failed"
        });
        assert_eq!(inspect(&saved).unwrap().costs, ["0"]);
        saved["narration"]["costUsd"] = json!(null);
        assert!(inspect(&saved).is_err());
        saved["narration"]["costUsd"] = json!("0");
        saved["filming"]["state"] = json!("paused");
        assert!(inspect(&saved).is_err());
    }

    #[test]
    fn video_revision_tracks_only_recording_lines_and_keeps_cancelled_receipts() {
        let p: VideoProject = serde_json::from_value(json!({
            "title":"Demo", "shots":[{"id":"a","duration":5,"composition":"city","camera":"pan"}],
            "script":{"beats":[],"rows":[
                {"visual":"street","startMs":0,"endMs":2500,"voiceover":"One"},
                {"visual":"river","startMs":2500,"endMs":5000,"dialogue":"Two"}
            ]},
            "production":{"version":"old","quotedAt":1,"inputIds":[],"rows":[],"videoUsd":"1","firstUsd":"1","reserveUsd":"0.2",
                "limitUsd":"1.2","customLimit":true,"belowEstimate":false,"complete":true,
                "filming":{"state":"cancelled","jobs":[{"shotId":"a","callId":"call","status":"stopped","heldUsd":"1","costUsd":"0.05"}]}}
        })).unwrap();
        let mut edit = p.clone();
        edit.script.as_mut().unwrap().rows[1].dialogue = Some("Revised".into());
        invalidate(&mut edit, &p, &[]).unwrap();
        let mut next = edit.clone();
        next.script.as_mut().unwrap().rows[0].subtitle = Some("One".into());
        invalidate(&mut next, &edit, &[]).unwrap();
        let result = next.revision_impact.unwrap();
        assert!(result.voice && result.visual.is_empty());
        assert_eq!(result.speech_rows, [1]);
        assert_eq!(result.history[0].costs, ["0.05"]);
        assert_eq!(result.history[0].limit_usd.as_deref(), Some("1.2"));
    }
    #[test]
    fn video_revision_invalidate_rejects_unsettled_jobs_and_preserves_receipts() {
        let mut p:VideoProject=serde_json::from_value(json!({"title":"Demo","shots":[{"id":"a","duration":3,"composition":"window","camera":"pan"},{"id":"b","duration":3,"composition":"bird","camera":"hold"}],
    "production":{"version":"old","quotedAt":1,"inputIds":[],"rows":[],"videoUsd":"1","firstUsd":"1","reserveUsd":"0.2","limitUsd":"1.2","customLimit":true,"belowEstimate":false,"complete":true,
    "filming":{"state":"completed","jobs":[{"shotId":"a","callId":"call","status":"completed","heldUsd":"1","outputId":"original"}]}}})).unwrap();
        let mut draft = p.clone();
        assert!(invalidate(&mut draft, &p, &[]).is_err());
        p.production
            .as_mut()
            .unwrap()
            .filming
            .as_mut()
            .unwrap()
            .jobs[0]
            .cost_usd = Some("1".into());
        draft.shots[1].camera = "pull back".into();
        invalidate(&mut draft, &p, &["b".into()]).unwrap();
        assert!(draft.production.is_none());
        let prev = draft.clone();
        invalidate(&mut draft, &prev, &[]).unwrap();
        let mut restored = draft.clone();
        restored.shots[1].camera = "hold".into();
        invalidate(&mut restored, &draft, &["b".into()]).unwrap();
        assert!(restored.revision_impact.unwrap().visual.is_empty());
        let effect = draft.revision_impact.unwrap();
        assert_eq!(effect.visual, ["b"]);
        assert_eq!(effect.neighbors, ["a"]);
        assert!(effect.quotes[0].usd.is_none());
        assert_eq!(effect.history[0].original_ids, ["original"]);
        assert_eq!(effect.history[0].costs, ["1"]);
    }
}
