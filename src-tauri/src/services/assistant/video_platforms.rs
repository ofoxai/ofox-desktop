//! Local adaptation plans. A child can change its writing or its intended
//! framing. It cannot mutate the master or grant a production approval.
use super::{
    host::{blocking, scrub_detail, AssistantHost, IDENTITY_CHANGED},
    types::{id, validate_id, VideoProject},
    video_budget::project_index,
    video_cut::Scope,
    video_project::INVALID,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Channel {
    Douyin,
    Xiaohongshu,
    Wechat,
    Kuaishou,
    Bilibili,
    Tiktok,
    Shorts,
    Reels,
    Facebook,
    X,
    Custom,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Draft {
    channel: Channel,
    language: String,
    seconds: u32,
    ratio: String,
    title: String,
    cover: String,
    caption: String,
    tags: String,
    hook: String,
    ending: String,
    speech: String,
    subtitle: String,
    safe: Vec<String>,
    reshoot: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Variant {
    revision: String,
    basis: Vec<String>,
    draft: Draft,
}

#[derive(Deserialize)]
pub struct Request {
    #[serde(flatten)]
    scope: Scope,
    #[serde(flatten)]
    action: Action,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
enum Action {
    Inspect,
    Save { version: String, draft: Box<Draft> },
}

#[derive(Serialize)]
pub struct View {
    plan: VideoProject,
    version: String,
    basis: Vec<String>,
}

fn digest(value: impl Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(&value).map_err(|_| INVALID)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

// Bind each comparison to the current order and to all overlapping text,
// including spoken lines crossing a shot boundary.
fn basis(project: &VideoProject) -> Result<Vec<String>, String> {
    let script = project.script.as_ref().ok_or(INVALID)?;
    let source = digest((
        &project.creative_brief,
        &project.withdrawn,
        &project.input_ids,
    ))?;
    let mut end = 0u64;
    project
        .shots
        .iter()
        .map(|shot| {
            let start = end;
            end += u64::from(shot.duration) * 1000;
            let rows: Vec<_> = script
                .rows
                .iter()
                .filter(|row| u64::from(row.start_ms) < end && u64::from(row.end_ms) > start)
                .collect();
            let visible = project.timeline.as_ref().map(|t| {
                t.clips
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.shot_id == shot.id)
                    .collect::<Vec<_>>()
            });
            digest((shot, start, rows, &source, visible))
        })
        .collect()
}

fn token(scope: &Scope, project: &VideoProject) -> Result<String, String> {
    digest((
        &scope.expected_owner,
        scope.expected_generation,
        &scope.session_id,
        &scope.message_id,
        project,
    ))
}

fn view(scope: &Scope, project: &VideoProject) -> Result<View, String> {
    // The project holds host-generated revision IDs. Include the entire
    // master in the CAS, including any intervening change to its quote.
    let mut plan = project.clone();
    if let Some(pin) = &mut plan.director_version {
        pin.hide_proof();
    }
    Ok(View {
        plan,
        version: token(scope, project)?,
        basis: basis(project)?,
    })
}

fn save(
    scope: &Scope,
    project: &mut VideoProject,
    version: &str,
    draft: Draft,
    keys: &[String],
) -> Result<View, String> {
    if token(scope, project)? != version {
        return Err("assistant_video_project_stale".into());
    }
    let revoked = project
        .withdrawn
        .iter()
        .map(|word| word.to_lowercase())
        .collect::<Vec<_>>();
    let valid = |value: &str, limit| {
        value.chars().count() <= limit
            && !value.chars().any(|c| c.is_control() && c != '\n')
            && scrub_detail(value, keys) == value
            && !revoked
                .iter()
                .any(|word| value.to_lowercase().contains(word))
    };
    let ratio = draft.ratio.split_once(':').is_some_and(|(w, h)| {
        [w, h].into_iter().all(|side| {
            side.len() <= 5
                && side.bytes().all(|b| b.is_ascii_digit())
                && !side.starts_with('0')
                && !side.is_empty()
        })
    });
    let mut ids = HashSet::new();
    if !(1..=86_400).contains(&draft.seconds)
        || !(ratio || draft.ratio == "source")
        || draft.language.trim().is_empty()
        || !valid(&draft.language, 64)
        || [
            &draft.title,
            &draft.cover,
            &draft.caption,
            &draft.tags,
            &draft.hook,
            &draft.ending,
        ]
        .into_iter()
        .any(|v| !valid(v, 1200))
        || !valid(&draft.subtitle, 12000)
        || !valid(&draft.speech, 12000)
        || draft
            .safe
            .iter()
            .chain(&draft.reshoot)
            .any(|id| !ids.insert(id) || !project.shots.iter().any(|shot| &shot.id == id))
    {
        return Err(INVALID.into());
    }
    let variant = Variant {
        revision: id(),
        basis: basis(project)?,
        draft,
    };
    if let Some(slot) = project
        .platforms
        .iter_mut()
        .find(|v| v.draft.channel == variant.draft.channel)
    {
        *slot = variant;
    } else {
        project.platforms.push(variant);
    }
    view(scope, project)
}

impl AssistantHost {
    pub async fn video_platforms(self: &Arc<Self>, request: Request) -> Result<View, String> {
        let scope = request.scope;
        validate_id(&scope.session_id)?;
        validate_id(&scope.message_id)?;
        let identity = self.identity().await?;
        let generation = scope.expected_generation;
        if scope.expected_owner != identity.owner {
            return Err(IDENTITY_CHANGED.into());
        }
        self.admit(generation)?;
        let store = self.store(&identity.owner)?;
        let host = self.clone();
        let apex = identity.apex.clone();
        let result = blocking(move || {
            let sid = &scope.session_id;
            let mid = &scope.message_id;
            match request.action {
                Action::Inspect => {
                    let record = store.load_record(sid)?;
                    let index = project_index(&record, mid, &apex)?;
                    view(
                        &scope,
                        record.messages[index]
                            .video_project
                            .as_ref()
                            .ok_or(INVALID)?,
                    )
                }
                Action::Save { version, draft } => {
                    let keys = host.known_keys();
                    store.mutate(sid, |record| {
                        host.admit(generation)?;
                        if record.session.active_run.is_some() {
                            return Err("assistant_session_busy".into());
                        }
                        let index = project_index(record, mid, &apex)?;
                        let project = record.messages[index]
                            .video_project
                            .as_mut()
                            .ok_or(INVALID)?;
                        save(&scope, project, &version, *draft, &keys)
                    })
                }
            }
        })
        .await?;
        self.ensure_current(&identity, generation).await?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn video_platforms_are_versioned_and_preserve_the_master() {
        let raw = json!({"title":"glass","shots":[
          {"id":"a","duration":5,"composition":"top","camera":"hold"},
          {"id":"b","duration":5,"composition":"edge","camera":"hold"}],
          "script":{"rows":[{"startMs":0,"endMs":7000,"visual":"edge"}],"beats":[]}});
        let mut plan: VideoProject = serde_json::from_value(raw).unwrap();
        let draft = json!({"channel":"tiktok","language":"en","seconds":10,"ratio":"9:16","title":"Glass","cover":"edge","caption":"light","tags":"#glass","hook":"check","ending":"try","speech":"","subtitle":"","safe":["a"],"reshoot":[]});
        let scope = Scope {
            session_id: id(),
            message_id: id(),
            expected_owner: "user".into(),
            expected_generation: 1,
        };
        let version = view(&scope, &plan).unwrap().version;
        let mut copy = scope.clone();
        copy.message_id = id();
        assert_ne!(view(&copy, &plan).unwrap().version, version);
        let parse = || serde_json::from_value::<Draft>(draft.clone()).unwrap();
        let mut bad = parse();
        bad.reshoot.push("a".into());
        assert!(save(&scope, &mut plan, &version, bad, &[]).is_err());
        let mut bad = parse();
        bad.safe.push("forged".into());
        assert!(save(&scope, &mut plan, &version, bad, &[]).is_err());
        let mut bad = parse();
        bad.title = "do-not-store".into();
        assert!(save(&scope, &mut plan, &version, bad, &["do-not-store".into()]).is_err());
        let first = save(&scope, &mut plan, &version, parse(), &[]).unwrap();
        assert!(save(&scope, &mut plan, &version, parse(), &[]).is_err());
        let mut other = parse();
        other.channel = Channel::X;
        save(&scope, &mut plan, &first.version, other, &[]).unwrap();
        let mut loaded: VideoProject =
            serde_json::from_value(serde_json::to_value(plan).unwrap()).unwrap();
        assert_eq!(loaded.platforms.len(), 2);
        assert_eq!(loaded.platforms[0].draft.title, "Glass");
        assert!(loaded.production.is_none());
        assert_eq!(loaded.title, "glass");
        let before = view(&scope, &loaded).unwrap();
        loaded.script.as_mut().unwrap().rows[0].visual = "changed".into();
        for (index, row) in basis(&loaded).unwrap().iter().enumerate() {
            assert_ne!(row, &before.basis[index]);
        }
        assert!(save(&scope, &mut loaded, &before.version, parse(), &[]).is_err());
        let refs = basis(&loaded).unwrap();
        loaded.withdrawn.push("glass".to_owned());
        assert_ne!(refs, basis(&loaded).unwrap());
        let current = view(&scope, &loaded).unwrap();
        assert!(save(&scope, &mut loaded, &current.version, parse(), &[]).is_err());
        let mut injection = draft;
        injection["production"] = json!({});
        assert!(serde_json::from_value::<Draft>(injection).is_err());
    }
}
