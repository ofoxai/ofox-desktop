//! Versioned text-only edits on the selected project. A proposed change
//! supplies no content snapshot, source IDs, approvals or renderer settings.
pub mod impact;
mod text;
pub mod withdrawal;

use super::{
    host::{blocking, scrub_detail, AssistantHost, IDENTITY_CHANGED},
    types::{id, now, validate_id, VideoProject},
    video_budget::project_index,
    video_cut::Scope,
    video_project::{review, script, INVALID},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use text::{Diff, Field};

const STALE: &str = "assistant_video_project_stale";
const LOCKED: &str = "assistant_video_revision_locked";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Edit {
    pub id: String,
    pub at: i64,
    pub diffs: Vec<Diff>,
    // A withdrawal is a boundary. Earlier drafts remain readable, but
    // restoring text from one could put the withdrawn claim back on screen.
    pub withdrawal: bool,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum Change {
    Replace {
        field: Field,
        number: Option<usize>,
        row: Option<usize>,
        find: Option<String>,
        value: String,
    },
    Restore {
        id: String,
    },
    Withdrawal {
        request: withdrawal::Request,
    },
}
#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Action {
    Inspect,
    Preview,
    Apply,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    #[serde(flatten)]
    scope: Scope,
    action: Action,
    version: Option<String>,
    change: Option<Change>,
    #[serde(default)]
    confirm_locks: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub version: String,
    pub plan: VideoProject,
    pub diffs: Vec<Diff>,
    pub shot_ids: Vec<String>,
    pub locked: bool,
}

fn version(scope: &Scope, project: &VideoProject) -> Result<String, String> {
    let bytes = serde_json::to_vec(&(
        &scope.expected_owner,
        scope.expected_generation,
        &scope.session_id,
        &scope.message_id,
        project,
    ))
    .map_err(|_| INVALID)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn revise(project: &mut VideoProject, request: &Request, keys: &[String]) -> Result<View, String> {
    let mut token = version(&request.scope, project)?;
    let mut draft = project.clone();
    let mut diffs = vec![];
    let mut shot_ids = vec![];
    let mut locked = false;
    if request.action != Action::Inspect {
        if request.version.as_ref() != Some(&token) {
            return Err(STALE.into());
        }
        let change = request.change.as_ref().ok_or(INVALID)?;
        let withdrawal = matches!(change, Change::Withdrawal { .. });
        match change {
            Change::Replace {
                field,
                number,
                row,
                find,
                value,
            } => {
                text::replace(&mut draft, *field, *number, *row, find.as_deref(), value)?;
            }
            Change::Restore { id } => text::restore(&mut draft, id)?,
            Change::Withdrawal { request } => {
                shot_ids = withdrawal::apply(&mut draft, request)?;
            }
        }
        let total = draft
            .shots
            .iter()
            .try_fold(0_u32, |sum, s| sum.checked_add(s.duration))
            .ok_or(INVALID)?;
        script::validate(&draft, total)?;
        withdrawal::validate(&draft)?;
        diffs = text::compare(project, &draft);
        if !withdrawal && diffs.is_empty() {
            return Err(INVALID.into());
        }
        for diff in &diffs {
            let lower = diff.after.to_lowercase();
            if scrub_detail(&diff.after, keys) != diff.after
                || (!withdrawal
                    && draft
                        .withdrawn
                        .iter()
                        .any(|term| lower.contains(&term.to_lowercase())))
            {
                return Err(INVALID.into());
            }
        }
        locked = text::dependencies(project, &diffs, &mut shot_ids)?;
        if withdrawal
            && project.creative_brief.as_ref().map(|b| &b.locks)
                != draft.creative_brief.as_ref().map(|b| &b.locks)
        {
            locked = true;
        }
        if request.action == Action::Apply && locked && !request.confirm_locks {
            return Err(LOCKED.into());
        }
        review::refresh(&mut draft);
        impact::invalidate(&mut draft, project, &shot_ids)?;
        if request.action == Action::Apply {
            draft.edit_history.push(Edit {
                id: id(),
                at: now(),
                diffs: diffs.clone(),
                withdrawal,
            });
            token = version(&request.scope, &draft)?;
            *project = draft.clone();
        }
    }
    if let Some(pin) = draft.director_version.as_mut() {
        pin.hide_proof()
    }
    Ok(View {
        version: token,
        plan: draft,
        diffs,
        shot_ids,
        locked,
    })
}

impl AssistantHost {
    pub async fn video_revision(self: &Arc<Self>, request: Request) -> Result<View, String> {
        let generation = request.scope.expected_generation;
        self.admit(generation)?;
        let identity = self.identity().await?;
        if identity.owner != request.scope.expected_owner {
            return Err(IDENTITY_CHANGED.into());
        }
        validate_id(&request.scope.session_id)?;
        validate_id(&request.scope.message_id)?;
        let store = self.store(&identity.owner)?;
        let host = self.clone();
        let apex = identity.apex.clone();
        let result = blocking(move || {
            let sid = &request.scope.session_id;
            let mid = &request.scope.message_id;
            let keys = host.known_keys();
            let run = |record: &mut super::store::SessionRecord| {
                host.admit(generation)?;
                if request.action != Action::Inspect && record.session.active_run.is_some() {
                    return Err("assistant_session_busy".into());
                }
                let index = project_index(record, mid, &apex)?;
                let project = record.messages[index]
                    .video_project
                    .as_mut()
                    .ok_or(INVALID)?;
                revise(project, &request, &keys)
            };
            if request.action == Action::Apply {
                store.mutate(sid, run)
            } else {
                run(&mut store.load_record(sid)?)
            }
        })
        .await?;
        self.ensure_current(&identity, generation).await?;
        Ok(result)
    }
}
