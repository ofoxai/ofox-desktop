//! One immutable grant covers at most two distinct remedies for one
//! measured and user-confirmed source defect. Manual retakes never count.
use super::*;
use crate::services::assistant::video_cut::quality::Report;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Repair {
    pub kind: String,
    pub frame: usize,
    pub start_frame: u64,
    pub frames: u64,
    pub before: u32,
    pub severity: u8,
    pub attempt: u8,
    pub through: u8,
    pub ceiling_usd: String,
    pub extra_usd: String,
    pub start: String,
    pub end: Option<String>,
    pub resolution: String,
    pub aspect_ratio: Option<String>,
    pub audio: bool,
    pub prior: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Comparison {
    pub score: u32,
    pub severity: u8,
    pub selected: bool,
    pub unresolved: bool,
    pub next: bool,
}
impl Repair {
    pub(in crate::services::assistant) fn calculate(
        project: &VideoProject,
        offer: &Offer,
        report: &Report,
    ) -> Result<Self, String> {
        let q = project.production.as_ref().ok_or(STALE)?;
        let film = q.filming.as_ref().ok_or(STALE)?;
        let timeline = project.timeline.as_ref().ok_or(STALE)?;
        let clip = timeline
            .clips
            .iter()
            .find(|c| c.shot_id == offer.shot_id)
            .ok_or(STALE)?;
        let row = q
            .rows
            .iter()
            .find(|r| r.shot_id == offer.shot_id)
            .and_then(|r| r.selected.as_ref())
            .ok_or(STALE)?;
        let source = film
            .jobs
            .iter()
            .find(|j| j.shot_id == offer.shot_id)
            .ok_or(STALE)?;
        let frame = q
            .review
            .as_ref()
            .and_then(|r| r.frames.iter().find(|f| f.shot_id == offer.shot_id))
            .ok_or(STALE)?;
        if offer.change.is_some()
            || !offer.instruction.is_empty()
            || offer.raise
            || !q.complete
            || q.planning_usd.is_none()
            || source.guide.is_some()
            || timeline.output_id.is_none()
            || report.source_id != offer.source_id
            || report.shot_id != offer.shot_id
            || row.model != offer.model
            || row.cost_usd.as_ref() != Some(&offer.cost_usd)
        {
            return Err(STALE.into());
        }
        let issue = report
            .issues
            .iter()
            .filter(|d| {
                !d.cut
                    && d.frame as u64 >= clip.start_frame
                    && (d.frame as u64) < clip.start_frame + clip.frames
                    && rules::strategy(d.kind, 1).is_some()
            })
            .max_by_key(|d| d.severity)
            .ok_or(STALE)?;
        let attempts = q
            .retakes
            .iter()
            .filter(|r| r.offer.shot_id == offer.shot_id && r.offer.repair.is_some())
            .count();
        let committed = committed(q)?;
        let unit = amount(&offer.cost_usd)?;
        let mandatory = narration::reserved(q)?;
        let paid = committed.checked_sub(mandatory).ok_or(STALE)?;
        let (held, required) = match q.narration.as_ref().map(|n| n.status.as_str()) {
            Some("planned") => (Decimal::ZERO, mandatory),
            Some("submitting") => (mandatory, Decimal::ZERO),
            _ => (Decimal::ZERO, Decimal::ZERO),
        };
        let settled = if held.is_zero() && required.is_zero() {
            committed
        } else {
            paid
        };
        let n = rules::slots(
            amount(&q.limit_usd)?,
            settled,
            held,
            required,
            Some(unit),
            attempts,
        );
        if n == 0 {
            return Err(STALE.into());
        }
        let extra = unit.checked_mul(Decimal::from(n)).ok_or(STALE)?;
        Ok(Self {
            kind: issue.kind.into(),
            frame: issue.frame,
            start_frame: clip.start_frame,
            frames: clip.frames,
            before: report.penalty,
            severity: report.severity,
            attempt: attempts as u8 + 1,
            through: attempts as u8 + n,
            extra_usd: money(extra),
            ceiling_usd: money(committed.checked_add(extra).ok_or(STALE)?),
            start: frame.attachment_id.clone(),
            end: frame.end_id.clone(),
            resolution: row.resolution.clone(),
            aspect_ratio: row.aspect_ratio.clone(),
            audio: row.generate_audio,
            prior: None,
        })
    }
    pub(in crate::services::assistant) fn continue_from(
        &mut self,
        previous: &Retake,
        offer: &Offer,
    ) -> Result<(), String> {
        let grant = previous.offer.repair.as_ref().ok_or(STALE)?;
        let decision = previous
            .comparison
            .as_ref()
            .filter(|c| c.next)
            .ok_or(STALE)?;
        let approved_source = if decision.selected {
            previous.output_id.as_deref().ok_or(STALE)?
        } else {
            &previous.offer.source_id
        };
        if previous.stopped
            || approved_source != offer.source_id
            || self.start_frame != grant.start_frame
            || self.frames != grant.frames
            || previous.offer.number != offer.number
            || previous.offer.model != offer.model
            || previous.offer.shot_id != offer.shot_id
            || previous.offer.cost_usd != offer.cost_usd
            || previous.offer.limit_usd != offer.limit_usd
            || self.attempt != grant.attempt + 1
            || self.attempt > grant.through
            || self.kind != grant.kind
            || self.start != grant.start
            || self.end != grant.end
            || self.resolution != grant.resolution
            || self.audio != grant.audio
            || self.aspect_ratio != grant.aspect_ratio
            || amount(&self.ceiling_usd)? > amount(&grant.ceiling_usd)?
        {
            return Err(STALE.into());
        }
        self.prior = Some(previous.call_id.clone());
        Ok(())
    }
    pub(in crate::services::assistant) fn strategy(&self) -> Result<&'static str, String> {
        rules::strategy(&self.kind, self.attempt).ok_or_else(|| STALE.into())
    }
    pub(in crate::services::assistant) fn compare(&self, other: &Report) -> Comparison {
        let unresolved = other.issues.iter().any(|d| d.kind == self.kind);
        let comparable = rules::comparable(
            &self.kind,
            (other.frames as u64) >= self.frames,
            other.zoom.is_some(),
            !other.manual.iter().any(|s| s == "movement"),
        );
        let selected = comparable
            && rules::better(
                (self.severity, self.before),
                (other.severity, other.penalty),
            );
        Comparison {
            score: other.penalty,
            severity: other.severity,
            selected,
            unresolved: !selected || unresolved,
            next: comparable && (!selected || unresolved) && self.attempt < self.through,
        }
    }
}
