//! Bind an explicit edit to one immutable shot in the current cut. A change
//! in order, source, budget, price, or instruction invalidates approval.
use super::{amount, money, narration, Budget, VideoProject, STALE};
use crate::services::assistant::{
    types::id,
    video_cut::{mix::MixChange, Scope},
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
mod repair;
mod rules;
pub use repair::{Comparison, Repair};

#[derive(Deserialize)]
pub struct Request {
    #[serde(flatten)]
    pub scope: Scope,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    Assess {
        timeline_version: String,
        number: usize,
    },
    Repair {
        offer: Box<Offer>,
    },
    StopRepair {
        call_id: String,
    },
    Quote {
        timeline_version: String,
        number: usize,
        instruction: String,
        change: Option<MixChange>,
    },
    Submit {
        offer: Box<Offer>,
        raise: bool,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Offer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair: Option<Repair>,
    pub timeline_version: String,
    pub version: String,
    pub number: usize,
    pub shot_id: String,
    pub source_id: String,
    pub instruction: String,
    pub change: Option<MixChange>,
    pub title: String,
    pub model: String,
    pub duration: u32,
    pub cost_usd: String,
    pub total_usd: String,
    pub limit_usd: String,
    pub raise: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Retake {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison: Option<Comparison>,
    #[serde(default)]
    pub stopped: bool,
    pub offer: Offer,
    pub status: String,
    pub call_id: String,
    pub cost_usd: Option<String>,
    pub output_id: Option<String>,
    pub cut_id: Option<String>,
}

fn committed(budget: &Budget) -> Result<Decimal, String> {
    let film = budget
        .filming
        .as_ref()
        .filter(|f| f.state == "completed" && f.jobs.len() == budget.rows.len())
        .ok_or(STALE)?;
    if budget
        .retakes
        .iter()
        .any(|r| !matches!(r.status.as_str(), "completed" | "paused"))
    {
        return Err(STALE.into());
    }
    let preview = budget.review.as_ref().ok_or(STALE)?;
    let base = amount(budget.planning_usd.as_deref().unwrap_or("0"))?
        .checked_add(amount(&preview.spent_usd)?)
        .ok_or(STALE)?
        .checked_add(narration::reserved(budget)?)
        .ok_or(STALE)?;
    film.jobs
        .iter()
        .map(|j| j.cost_usd.as_deref())
        .chain(budget.retakes.iter().map(|r| r.cost_usd.as_deref()))
        .try_fold(base, |sum, value| {
            sum.checked_add(amount(value.ok_or(STALE)?)?)
                .ok_or_else(|| STALE.into())
        })
}

impl Offer {
    pub(in crate::services::assistant) fn calculate(
        project: &VideoProject,
        number: usize,
        instruction: String,
        change: Option<MixChange>,
        model: String,
        estimate: String,
    ) -> Result<Self, String> {
        let timeline = project.timeline.as_ref().ok_or(STALE)?;
        let clip = timeline
            .clips
            .get(number.checked_sub(1).ok_or(STALE)?)
            .ok_or(STALE)?;
        let shot = project
            .shots
            .iter()
            .find(|s| s.id == clip.shot_id)
            .ok_or(STALE)?;
        super::ensure_current_evidence(project)?;
        if super::super::video_revision::withdrawal::contains(&instruction, &project.withdrawn)
            || super::super::video_project::review::blocked(project, Some(&shot.id))
        {
            return Err(super::INVALID.into());
        }
        let budget = project.production.as_ref().ok_or(STALE)?;
        if clip.photo_move.is_some()
            || budget
                .rows
                .iter()
                .any(|r| r.shot_id == shot.id && r.is_local())
        {
            return Err(STALE.into());
        }
        let total = committed(budget)?
            .checked_add(amount(&estimate)?)
            .ok_or(STALE)?;
        if let Some(change) = change {
            timeline.mix.clone().apply(change)?;
        }
        Ok(Self {
            repair: None,
            timeline_version: timeline.version.clone(),
            version: budget.version.clone(),
            number,
            shot_id: shot.id.clone(),
            source_id: clip.source_id.clone().ok_or(STALE)?,
            instruction,
            change,
            title: shot
                .purpose
                .as_ref()
                .or(shot.selling_point.as_ref())
                .unwrap_or(&shot.composition)
                .clone(),
            model,
            duration: shot.duration,
            cost_usd: estimate,
            total_usd: money(total),
            limit_usd: budget.limit_usd.clone(),
            raise: total > amount(&budget.limit_usd)?,
        })
    }

    pub(in crate::services::assistant) fn book(
        self,
        budget: &mut Budget,
        raise: bool,
    ) -> Result<String, String> {
        if self.raise != raise || self.version != budget.version {
            return Err(STALE.into());
        }
        if raise {
            budget.set_limit(&self.total_usd)?;
        }
        budget.version = id();
        let call = format!("retake-{}", budget.version);
        budget.retakes.push(Retake {
            comparison: None,
            stopped: false,
            offer: self,
            call_id: call.clone(),
            status: "submitting".into(),
            cost_usd: None,
            output_id: None,
            cut_id: None,
        });
        Ok(call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn video_budget_retake_after_retiring_a_purpose_rejects_only_reused_claims() {
        let project: VideoProject = serde_json::from_value(json!({
            "title":"Demo", "withdrawn":["blue paper"],
            "shots":[{"id":"a","duration":5,"composition":"letter","camera":"hold"}],
            "timeline":{"version":"cut","clips":[{"shotId":"a","sourceId":"old","startFrame":0,"frames":120}]},
            "production":{
                "version":"q","quotedAt":1,"inputIds":[],"videoUsd":"0.1","firstUsd":"0.1",
                "reserveUsd":"0.02","limitUsd":"1","customLimit":true,"belowEstimate":false,"complete":true,
                "review":{"state":"ready","frames":[],"spentUsd":"0"},
                "rows":[{"shotId":"a","options":[]}],
                "filming":{"state":"completed","jobs":[{"shotId":"a","callId":"call","status":"completed","heldUsd":"0.1","costUsd":"0.1","outputId":"old"}]}
            }
        })).unwrap();
        let quote = |instruction: &str| {
            Offer::calculate(
                &project,
                1,
                instruction.into(),
                None,
                "video".into(),
                "0.1".into(),
            )
        };
        assert!(quote("Add BLUE PAPER").is_err());
        assert_eq!(quote("Pull back").unwrap().title, "letter");
    }
}
