//! Retire a literal source from the current draft. The original message,
//! previous cuts, receipts and locally edited variants remain historical data.
use super::super::{types::VideoSupportKind, video_project::visual::visible_cues};
use super::{Deserialize, Serialize, VideoProject, INVALID};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub text: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Trace {
    pub source: String,
    pub spots: Vec<Spot>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Spot {
    field: String,
    index: usize,
    sample: String,
}

pub(in crate::services::assistant) fn contains(text: &str, terms: &[String]) -> bool {
    let text = text.to_lowercase();
    terms
        .iter()
        .any(|term| !term.trim().is_empty() && text.contains(&term.to_lowercase()))
}

// Only inspect current creative fields. Searching a serialized project would
// also reject every subsequent edit because its audit history contains them.
pub(in crate::services::assistant) fn validate(p: &VideoProject) -> Result<(), String> {
    if p.withdrawn.is_empty() {
        return Ok(());
    }
    fn invalid(value: &serde_json::Value, terms: &[String]) -> bool {
        use serde_json::Value;
        match value {
            Value::String(s) => contains(s, terms),
            Value::Array(a) => a.iter().any(|v| invalid(v, terms)),
            Value::Object(m) => m.iter().any(|(k, v)| {
                !matches!(
                    k.as_str(),
                    "kind" | "id" | "model" | "aspectRatio" | "resolution"
                ) && invalid(v, terms)
            }),
            _ => false,
        }
    }
    let fields = serde_json::to_value((
        &p.title,
        &p.shots,
        &p.script,
        &p.direction,
        p.visual_direction
            .as_ref()
            .map(|v| (&v.look, &v.characters)),
        &p.creative_brief,
        &p.product,
    ))
    .map_err(|_| INVALID)?;
    if invalid(&fields, &p.withdrawn) {
        return Err(INVALID.into());
    }
    Ok(())
}
impl Trace {
    fn mark(&mut self, field: &str, index: usize, text: &str) {
        self.spots.push(Spot {
            field: field.into(),
            index,
            sample: text.chars().take(500).collect(),
        });
    }
}

pub(super) fn apply(p: &mut VideoProject, request: &Request) -> Result<Vec<String>, String> {
    let source = &request.text;
    let brief = p.creative_brief.as_mut().ok_or(INVALID)?;
    if !brief.support.iter().any(|s| {
        matches!(
            s.kind,
            VideoSupportKind::User | VideoSupportKind::Observation
        ) && s.text == *source
    }) || source.trim().is_empty()
        || p.withdrawn.len() >= 64
    {
        return Err(INVALID.into());
    }
    let mut terms = vec![source.clone()];
    for part in source.split(['，', '。', '、', '；', ';', '\n', ',']) {
        let part = part.trim();
        if part.chars().count() >= 3 && part != source && !terms.iter().any(|s| s == part) {
            terms.push(part.to_owned());
        }
    }
    let hit = |s: &str| contains(s, &terms);
    // Once the actor is removed, the cast filter no longer protects inserts
    // from a shared title, premise or look that still mentions that actor.
    let retiring = p
        .visual_direction
        .iter()
        .flat_map(|v| &v.characters)
        .filter(|actor| {
            actor.shots.len() < p.shots.len() && (hit(&actor.name) || hit(&actor.appearance))
        })
        .cloned()
        .collect::<Vec<_>>();
    let shared_hit = |s: &str| hit(s) || retiring.iter().any(|actor| actor.mentioned(s));
    let mut trace = Trace {
        source: source.clone(),
        spots: vec![],
    };
    let mut ids = vec![];
    brief.support.retain(|s| !hit(&s.text));
    brief.locks.retain(|s| !hit(s));
    let mut all = false;
    // Do not splice together fragments around a deleted qualifier. Remove
    // the containing line and require replacement of missing shot directions.
    if shared_hit(&p.title) {
        trace.mark("prompt", 0, &p.title);
        p.title = "…".into();
        all = true;
    }
    for word in [
        &mut brief.audience,
        &mut brief.claim,
        &mut brief.mechanism,
        &mut brief.change,
    ] {
        if hit(word) {
            trace.mark("brief", 0, word);
            *word = "…".into();
        }
    }
    if brief.tradeoff.as_deref().is_some_and(hit) {
        brief.tradeoff = None;
    }
    if let Some(d) = p.direction.as_mut() {
        for (i, c) in d.concepts.iter_mut().enumerate() {
            for (v, shared) in [
                (&mut c.title, false),
                (&mut c.premise, true),
                (&mut c.element, false),
            ]
            .into_iter()
            .chain(c.mechanism.iter_mut().map(|v| (v, false)))
            {
                if hit(v) || (shared && retiring.iter().any(|actor| actor.mentioned(v))) {
                    trace.mark("prompt", i, v);
                    *v = "…".into();
                    all |= i == d.recommended;
                }
            }
        }
        if hit(&d.reason) {
            trace.mark("brief", 0, &d.reason);
            d.reason = "…".into();
        }
    }
    let mut retired = Vec::new();
    if let Some(visual) = p.visual_direction.as_mut() {
        if let Some(look) = visual.look.as_deref().filter(|s| shared_hit(s)) {
            trace.mark("prompt", 0, look);
            visual.look = None;
            all = true;
        }
        visual.characters.retain(|actor| {
            if let Some(value) = [&actor.name, &actor.appearance]
                .into_iter()
                .find(|s| hit(s))
            {
                for &number in &actor.shots {
                    trace.mark("prompt", number.saturating_sub(1), value);
                    retired.push(number);
                }
                return false;
            }
            true
        });
    }
    if let Some(product) = p.product.as_mut() {
        let mut value = serde_json::to_value(&product).map_err(|_| INVALID)?;
        for v in value.as_object_mut().ok_or(INVALID)?.values_mut() {
            if let Some(text) = v.as_str().filter(|t| hit(t)) {
                trace.mark("prompt", 0, text);
                *v = serde_json::Value::String(String::new());
                all = true;
            }
        }
        *product = serde_json::from_value(value).map_err(|_| INVALID)?;
    }
    let mut intervals = vec![];
    if let Some(script) = p.script.as_mut() {
        for (i, b) in script.beats.iter_mut().enumerate() {
            for v in [&mut b.purpose, &mut b.change] {
                if hit(v) {
                    trace.mark("beat", i, v);
                    *v = "…".into();
                }
            }
        }
        for (i, row) in script.rows.iter_mut().enumerate() {
            let before = trace.spots.len();
            if hit(&row.visual) {
                trace.mark("visual", i, &row.visual);
                row.visual = "…".into();
            }
            for (field, s) in [
                ("subtitle", &mut row.subtitle),
                ("voiceover", &mut row.voiceover),
                ("dialogue", &mut row.dialogue),
                ("sound", &mut row.sound),
            ] {
                if let Some(text) = s.as_ref().filter(|t| hit(t)) {
                    trace.mark(field, i, text);
                    *s = None;
                }
            }
            if row.dialogue.is_none() && row.voiceover.is_none() && row.sound.is_none() {
                row.silence = Some(true);
            }
            if before != trace.spots.len() {
                intervals.push((row.start_ms, row.end_ms));
            }
        }
    }
    let mut start = 0_u32;
    for (i, shot) in p.shots.iter_mut().enumerate() {
        let end = start
            .checked_add(shot.duration.checked_mul(1000).ok_or(INVALID)?)
            .ok_or(INVALID)?;
        let before = trace.spots.len();
        let mut withdraw = |cue: &mut String| {
            // Never splice a directly withdrawn line. On other lines keep
            // only the parts that were already visible in this insert.
            let shown = |text: &str| {
                !retiring
                    .iter()
                    .any(|actor| !actor.shots.contains(&(i + 1)) && actor.mentioned(text))
            };
            if hit(cue) {
                trace.mark("prompt", i, cue);
                cue.clear();
            } else if !shown(cue) {
                trace.mark("prompt", i, cue);
                *cue = visible_cues(cue, shown).join(" ");
            }
        };
        for value in [&mut shot.selling_point, &mut shot.purpose] {
            if let Some(cue) = value {
                withdraw(cue);
                if cue.is_empty() {
                    *value = None;
                }
            }
        }
        for cue in [&mut shot.composition, &mut shot.camera] {
            withdraw(cue);
            if cue.is_empty() {
                cue.push('…');
            }
        }
        if all
            || retired.contains(&(i + 1))
            || before != trace.spots.len()
            || intervals.iter().any(|(a, b)| *a < end && start < *b)
        {
            ids.push(shot.id.clone());
        }
        start = end;
    }
    for (i, v) in p.platforms.iter().enumerate() {
        let data = serde_json::to_value(v).map_err(|_| INVALID)?;
        let channel = data["draft"]["channel"].as_str().ok_or(INVALID)?;
        trace.mark(
            if hit(&data["draft"].to_string()) {
                "platform"
            } else {
                "checkPlatform"
            },
            i,
            channel,
        );
    }
    if let Some(n) = p
        .production
        .as_ref()
        .and_then(|q| q.narration.as_ref())
        .filter(|n| hit(&n.script.text))
    {
        trace.mark("voiceover", 0, &n.script.text);
    }
    if p.withdrawn.len() + terms.len() > 64 {
        return Err(INVALID.into());
    }
    p.withdrawn.extend(terms);
    p.withdrawal_log.push(trace);
    validate(p)?;
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn video_revision_withdrawal_never_exposes_a_former_lead_in_product_inserts() {
        let mut project: VideoProject = serde_json::from_value(json!({
            "title":"禾音的香水",
            "creativeBrief":{"audience":"读者","mechanism":"对照","claim":"选瓶","change":"选香","support":[{"kind":"user","text":"月牙形耳钉"}]},
            "visualDirection":{"styles":["anime"],"skills":["identity"],"look":"禾音站在窗前",
                "characters":[{"name":"禾音","appearance":"月牙形耳钉","shots":[1,3]}]},
            "shots":(["a","b","c"].map(|id|json!({"id":id,"duration":5,"purpose":"show","composition":"front","camera":"hold"})))
        })).unwrap();
        project.shots[1].composition = "接禾音的视线，只有瓶身".into();
        project.shots[1].purpose = Some("衔接禾音".into());
        project.shots[1].camera = "禾音退场，固定".into();
        project.shots[1].selling_point = Some("禾音的选择".into());
        let insert = |p: &VideoProject| {
            let mut text = p.visual_notes("b", false).unwrap();
            if p.matches_cast("b", &p.title) {
                text.push_str(&p.title);
            }
            text
        };
        assert!(!insert(&project).contains("禾音"));
        apply(
            &mut project,
            &Request {
                text: "月牙形耳钉".into(),
            },
        )
        .unwrap();
        assert!(!insert(&project).contains("禾音"));
        let shot = &project.shots[1];
        assert_eq!(shot.composition, "只有瓶身");
        assert_eq!(shot.camera, "固定");
        assert!(shot.purpose.is_none() && shot.selling_point.is_none());
        validate(&project).unwrap();
    }
    #[test]
    fn video_revision_withdrawal_retires_only_affected_characters_and_marks_their_shots() {
        let mut project: VideoProject = serde_json::from_value(json!({
            "title":"Summer",
            "creativeBrief":{"audience":"Readers","mechanism":"Match","claim":"Summer","change":"Recall","support":[{"kind":"user","text":"Moonstone earrings"}]},
            "visualDirection":{"styles":["anime"],"skills":["identity"],"look":"Indigo", "characters":[
                {"name":"Rin","appearance":"Moonstone earrings","shots":[1,3]},
                {"name":"Mei","appearance":"blue scarf","shots":[2]}]},
            "shots":(["a","b","c"].map(|id|json!({"id":id,"duration":5,"purpose":"show","composition":"front","camera":"hold"})))
        })).unwrap();
        let impact = apply(
            &mut project,
            &Request {
                text: "Moonstone earrings".into(),
            },
        )
        .unwrap();
        assert_eq!(impact, ["a", "c"]);
        assert!(!project.visual_notes("a", false).unwrap().contains("Rin"));
        assert!(project.visual_notes("b", false).unwrap().contains("Mei"));
    }
    #[test]
    fn video_revision_withdrawal_can_continue_after_retiring_noneditable_context() {
        let mut project: VideoProject = serde_json::from_value(json!({
            "title":"蓝纸反光",
            "creativeBrief":{"audience":"读者","mechanism":"对照","claim":"蓝纸反光","change":"选纸","support":[{"kind":"user","text":"蓝纸反光"}]},
            "shots":[{"id":"a","duration":5,"purpose":"蓝纸反光","composition":"展示纸张","camera":"推近"}],
            "script":{"beats":[],"rows":[{"visual":"观察纹理","startMs":0,"endMs":5000,"silence":true}]}
        })).unwrap();
        apply(
            &mut project,
            &Request {
                text: "蓝纸反光".into(),
            },
        )
        .unwrap();
        assert!(project.shots[0].purpose.is_none());
        assert!(!crate::services::assistant::video_project::review::blocked(
            &project, None
        ));
    }
    #[test]
    fn video_revision_withdrawal_only_retires_cited_lines_and_production_prompts() {
        let mut p:VideoProject=serde_json::from_value(json!({
 "title":"选纸","creativeBrief":{"audience":"新人","mechanism":"比较","claim":"蓝纸反光","change":"会选纸","locks":["蓝纸反光"],"support":[{"kind":"user","text":"蓝纸反光、米纸哑光"},{"kind":"observation","text":"杯子"}]},
 "script":{"beats":[],"rows":[{"visual":"杯子","startMs":0,"endMs":6000,"subtitle":"蓝纸反光","voiceover":"米纸哑光"}]},
 "shots":[{"id":"1","composition":"杯子","camera":"推","duration":5},{"id":"2","composition":"蓝纸反光","camera":"固定","duration":5},{"id":"3","composition":"留白","camera":"固定","duration":5}]
 })).unwrap();
        assert!(apply(
            &mut p,
            &Request {
                text: "不存在".into()
            }
        )
        .is_err());
        let ids = apply(
            &mut p,
            &Request {
                text: "蓝纸反光、米纸哑光".into(),
            },
        )
        .unwrap();
        assert_eq!(ids, ["1", "2"]);
        let b = p.creative_brief.as_ref().unwrap();
        assert_eq!(b.support.len(), 1);
        assert!(b.locks.is_empty());
        assert_eq!(p.shots[2].composition, "留白");
        assert_eq!(p.script.as_ref().unwrap().rows[0].silence, Some(true));
        assert!(p.withdrawal_log[0]
            .spots
            .iter()
            .any(|v| v.field == "subtitle"));
        assert!(p.withdrawal_log[0]
            .spots
            .iter()
            .any(|v| v.field == "prompt"));
        p.shots[0].composition = "米纸哑光".into();
        assert!(validate(&p).is_err());
    }
}
