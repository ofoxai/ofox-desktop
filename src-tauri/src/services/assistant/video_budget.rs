//! Saved quotes are proposals. Only an explicit, versioned approval can
//! authorize work, and a model's storyboard never supplies these fields.
pub mod frame;
pub mod narration;
pub mod product;
pub mod retake;
use super::{
    catalog::{Kind, Model},
    host::{blocking, AssistantHost, IDENTITY_CHANGED},
    materials,
    media_tools::{self, VideoArgs},
    store::SessionRecord,
    types::{id, now, validate_id, DeleteRequest, VideoProject, VideoShot},
    video,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

pub(super) const LOCAL_MODEL: &str = "local/photo-motion";
pub(super) const INVALID: &str = "assistant_video_project_invalid";
pub(super) const STALE: &str = "assistant_media_quote_expired";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub model: String,
    #[serde(default)]
    pub supports_guide: bool,
    pub resolution: String,
    pub aspect_ratio: Option<String>,
    pub generate_audio: bool,
    pub cost_usd: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalMotion {
    pub kind: String,
    pub zoom: u16,
    pub x: u8,
    pub y: u8,
}
impl LocalMotion {
    pub fn valid(&self) -> bool {
        self.x <= 100
            && self.y <= 100
            && match self.kind.as_str() {
                "still" => self.zoom == 100,
                "ambient" => (self.zoom, self.x, self.y) == (100, 50, 50),
                "push" | "pull" => (101..=300).contains(&self.zoom),
                _ => false,
            }
    }
}
impl Row {
    pub fn is_local(&self) -> bool {
        self.local_motion.is_some()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_motion: Option<LocalMotion>,
    pub shot_id: String,
    pub requested_model: Option<String>,
    pub selected: Option<Choice>,
    pub issue: Option<String>,
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    #[serde(default)]
    pub guide_refused: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retakes: Vec<retake::Retake>,
    #[serde(default)]
    pub narrators: Vec<narration::Narrator>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narration: Option<narration::Narration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<product::Product>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_change: Option<PriceChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filming: Option<Filming>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    #[serde(default)]
    pub generate_frames: bool,
    pub version: String,
    pub quoted_at: i64,
    pub input_ids: Vec<String>,
    pub rows: Vec<Row>,
    pub planning_usd: Option<String>,
    pub video_usd: String,
    pub preview_usd: Option<String>,
    pub preview_model: Option<String>,
    pub first_usd: String,
    pub reserve_usd: String,
    pub limit_usd: String,
    pub custom_limit: bool,
    pub below_estimate: bool,
    pub complete: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Filming {
    #[serde(default)]
    pub one_only: bool,
    pub output_id: Option<String>,
    pub state: String,
    pub jobs: Vec<ShotJob>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceChange {
    #[serde(default)]
    pub partial: bool,
    pub previous_usd: String,
    pub current_usd: String,
    pub delta_usd: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotJob {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide: Option<MotionGuide>,
    pub shot_id: String,
    pub call_id: String,
    pub status: String,
    pub held_usd: String,
    pub cost_usd: Option<String>,
    pub output_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MotionGuide {
    pub shot_id: String,
    pub preview_id: String,
    pub model: String,
    pub apex: String,
    pub digest: String,
    #[serde(default)]
    pub confirm_views: bool,
    pub accept_unknown_cost: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub state: ReviewState,
    pub frames: Vec<Frame>,
    pub spent_usd: String,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ReviewState {
    Declined,
    Making,
    Paused,
    Ready,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub shot_id: String,
    pub attachment_id: String,
    pub end_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    #[serde(flatten)]
    pub authority: DeleteRequest,
    pub message_id: String,
    pub version: Option<String>,
    #[serde(flatten)]
    pub action: Action,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Action {
    Pause,
    Cancel,
    Resume,
    ResumeOnce,
    Narrate {
        script: Option<narration::Script>,
    },
    ProduceNarrated,
    ProduceGuided {
        guide: MotionGuide,
    },
    Product {
        facts: product::Facts,
        views: Vec<product::View>,
    },
    ProduceOnce,
    Quote,
    BindFrames {
        frames: Vec<Frame>,
    },
    Frame {
        edit: frame::FrameEdit,
    },
    DeclineVideo,
    Produce,
    FrameMode {
        generate: bool,
    },
    DeclinePreview,
    Preview,
    Refresh,
    Route {
        shot_id: String,
        motion: Option<LocalMotion>,
    },
    Switch {
        shot_id: String,
        model: String,
    },
    SwitchAll {
        model: String,
    },
    Limit {
        limit_usd: String,
    },
}

pub(super) fn money(value: Decimal) -> String {
    value.normalize().to_string()
}
pub(super) fn amount(value: &str) -> Result<Decimal, String> {
    Decimal::from_str_exact(value)
        .ok()
        .filter(|n| !n.is_sign_negative())
        .ok_or_else(|| INVALID.into())
}

fn reserve(base: Decimal) -> Result<(Decimal, Decimal), String> {
    let extra = base.checked_div(Decimal::from(5)).ok_or(INVALID)?;
    Ok((extra, base.checked_add(extra).ok_or(INVALID)?))
}

impl Budget {
    // A zero-dollar change to the crop is still a different approved shot.
    fn same_routes(&self, other: &Self) -> bool {
        self.rows.len() == other.rows.len()
            && self.rows.iter().zip(&other.rows).all(|(a, b)| {
                a.shot_id == b.shot_id
                    && a.selected == b.selected
                    && a.local_motion == b.local_motion
            })
    }

    pub(super) fn reprice_shot(
        &mut self,
        index: usize,
        price: Option<String>,
    ) -> Result<(), String> {
        let was_complete = self.complete;
        let row = self.rows.get_mut(index).ok_or(STALE)?;
        let choice = row.selected.as_mut().ok_or(STALE)?;
        let previous = choice
            .cost_usd
            .as_deref()
            .map(amount)
            .transpose()?
            .unwrap_or_default();
        let next = price
            .as_deref()
            .map(amount)
            .transpose()?
            .unwrap_or_default();
        let delta = next - previous;
        choice.cost_usd = price;
        if let Some(option) = row.options.iter_mut().find(|o| o.model == choice.model) {
            option.cost_usd.clone_from(&choice.cost_usd);
        }
        self.complete = self
            .rows
            .iter()
            .all(|r| r.selected.as_ref().is_some_and(|o| o.cost_usd.is_some()))
            && self.preview_usd.is_some();
        let total = amount(&self.first_usd)?.checked_add(delta).ok_or(STALE)?;
        self.price_change = Some(PriceChange {
            partial: !was_complete || !self.complete,
            previous_usd: self.first_usd.clone(),
            current_usd: money(total),
            delta_usd: money(delta),
        });
        self.first_usd = money(total);
        self.video_usd = money(amount(&self.video_usd)?.checked_add(delta).ok_or(STALE)?);
        let cap = amount(&self.limit_usd)?;
        self.below_estimate = total > cap;
        self.reserve_usd = money((cap - total).max(Decimal::ZERO));
        if let Some(film) = &mut self.filming {
            film.state = "paused".into();
        }
        Ok(())
    }

    pub(super) fn interrupt(&mut self) {
        if let Some(n) = self.narration.as_mut().filter(|n| n.status == "submitting") {
            n.status = "unknown".into();
            if let Some(film) = &mut self.filming {
                film.state = "paused".into();
            }
            self.version = id();
        }
        if let Some(review) = self
            .review
            .as_mut()
            .filter(|r| r.state == ReviewState::Making)
        {
            review.state = ReviewState::Paused;
            self.version = id();
        }
    }
    pub(super) fn set_limit(&mut self, value: &str) -> Result<(), String> {
        let limit = amount(value)?;
        self.limit_usd = money(limit);
        self.below_estimate = limit < amount(&self.first_usd)?;
        self.reserve_usd = money((limit - amount(&self.first_usd)?).max(Decimal::ZERO));
        self.custom_limit = true;
        Ok(())
    }
}

fn check_model<'a>(models: &'a [Model], name: &str) -> Option<&'a Model> {
    let name = name.trim();
    let videos = || models.iter().filter(|m| m.kind == Kind::Video);
    let has_name = |m: &Model, label: &str| {
        !label.is_empty()
            && [
                m.name.as_str(),
                m.short_name.as_str(),
                m.id.rsplit('/').next().unwrap_or_default(),
            ]
            .iter()
            .any(|s| s.eq_ignore_ascii_case(label))
    };
    // Storyboards can quote "Display name (vendor/id)" verbatim. Both parts
    // must describe the same catalog row. A stale ID never falls back to a name.
    let labeled = name
        .strip_suffix(')')
        .and_then(|s| s.rsplit_once('('))
        .or_else(|| name.strip_suffix('）')?.rsplit_once('（'))
        .filter(|(_, id)| id.contains('/'));
    let id = labeled.map_or(name, |(_, id)| id.trim());
    let mut ids = videos().filter(|m| m.id.eq_ignore_ascii_case(id));
    if let Some(found) = ids.next() {
        return (ids.next().is_none()
            && labeled.is_none_or(|(label, _)| has_name(found, label.trim())))
        .then_some(found);
    }
    if labeled.is_some() {
        return None;
    }
    let mut matches = videos().filter(|m| has_name(m, name));
    let found = matches.next()?;
    matches.next().is_none().then_some(found)
}

fn candidate(
    model: &Model,
    shot: &VideoShot,
    project: &VideoProject,
    plan: &materials::Plan,
    price: Option<&Value>,
) -> Result<Choice, &'static str> {
    let caps = model.video.as_ref().ok_or("model")?;
    if !caps.modes.iter().any(|v| v == plan.mode()) {
        return Err("materials");
    }
    let duration = u64::from(shot.duration);
    if caps.min_duration.is_none_or(|n| duration < n)
        || caps.max_duration.is_none_or(|n| duration > n)
    {
        return Err("duration");
    }
    let defaults = project.defaults.as_ref();
    let aspect = shot
        .aspect_ratio
        .clone()
        .or_else(|| defaults.and_then(|d| d.aspect_ratio.clone()))
        .or_else(|| caps.aspect_ratios.iter().find(|a| *a == "9:16").cloned());
    let args = VideoArgs {
        prompt: shot.composition.clone(),
        model: Some(model.id.clone()),
        duration: Some(duration),
        resolution: shot
            .resolution
            .clone()
            .or_else(|| defaults.and_then(|d| d.resolution.clone())),
        aspect_ratio: aspect,
        generate_audio: Some(
            shot.generate_audio
                .or_else(|| defaults.and_then(|d| d.generate_audio))
                .unwrap_or(false),
        ),
        material_ids: plan.ids(),
        material_use: materials::Use::Auto,
    };
    let (_, request) =
        media_tools::video_request(model, None, &args, plan).map_err(|_| "parameters")?;
    Ok(Choice {
        model: model.id.clone(),
        supports_guide: caps.modes.iter().any(|mode| mode == "v2v"),
        cost_usd: price
            .and_then(|v| video::estimate_for_plan(v, &request, plan))
            .map(money),
        resolution: request.resolution,
        aspect_ratio: request.aspect_ratio,
        generate_audio: request.generate_audio,
    })
}

fn row(
    models: &[Model],
    prices: &HashMap<String, Value>,
    project: &VideoProject,
    shot: &VideoShot,
    plan: &materials::Plan,
    change: &Action,
) -> Result<Row, String> {
    let previous = project
        .production
        .as_ref()
        .and_then(|p| p.rows.iter().find(|r| r.shot_id == shot.id));
    let switch = match change {
        Action::Switch { shot_id, model } if shot_id == &shot.id => Some(model.clone()),
        Action::SwitchAll { model } => Some(model.clone()),
        _ => None,
    };
    let requested = switch
        .clone()
        .or_else(|| previous.and_then(|p| p.requested_model.clone()))
        .or_else(|| {
            project
                .revision_impact
                .as_ref()?
                .history
                .last()?
                .selections
                .iter()
                .find(|(id, _)| id == &shot.id)
                .map(|(_, model)| model.clone())
        })
        .or_else(|| shot.model.clone())
        .or_else(|| project.defaults.as_ref().and_then(|d| d.model.clone()));
    let named = requested
        .as_ref()
        .and_then(|name| check_model(models, name));
    let mut issue = requested.as_ref().map(|_| "model".to_owned());
    let mut options = Vec::new();
    for m in models.iter().filter(|m| m.kind == Kind::Video) {
        let chosen = named.is_some_and(|n| n.id == m.id);
        match candidate(m, shot, project, plan, prices.get(&m.id)) {
            Ok(choice) => {
                if chosen {
                    issue = None;
                }
                options.push(choice)
            }
            Err(code) if chosen => issue = Some(code.to_owned()),
            _ => {}
        }
    }
    options.sort_by_key(|o| {
        (
            o.cost_usd.is_none(),
            o.cost_usd.as_deref().and_then(|v| amount(v).ok()),
        )
    });
    let selected = if requested.is_some() {
        options
            .iter()
            .find(|o| named.is_some_and(|n| n.id == o.model))
            .cloned()
    } else {
        options.first().cloned()
    };
    if switch.is_some() && selected.is_none() {
        return Err(STALE.into());
    }
    if let Action::SwitchAll { model } = change {
        // A bulk comparison only offers a previously quoted, like-for-like
        // option. Revalidate every row before saving any of them.
        let prior = previous.ok_or(STALE)?;
        let current = prior.selected.as_ref().ok_or(STALE)?;
        let offer = prior
            .options
            .iter()
            .find(|o| &o.model == model)
            .ok_or(STALE)?;
        if offer.cost_usd.is_none()
            || current.cost_usd.is_none()
            || offer.resolution != current.resolution
            || offer.aspect_ratio != current.aspect_ratio
            || offer.generate_audio != current.generate_audio
            || selected.as_ref() != Some(offer)
        {
            return Err(STALE.into());
        }
    }
    if selected.is_none() && issue.is_none() {
        issue = Some("noMatch".into())
    }
    let local_motion = match change {
        Action::Route { shot_id, motion } if shot_id == &shot.id => motion.clone(),
        _ => previous.and_then(|r| r.local_motion.clone()),
    };
    // Keep the requested cloud model and all compatible offers for a later switch.
    let selected = if let Some(motion) = &local_motion {
        // Before review, several uploaded photos are views, not a required
        // first/last pair. Preview uses the selected view for this shot.
        let bound = project
            .production
            .as_ref()
            .and_then(|b| b.product.as_ref())
            .and_then(|p| p.source(&shot.id));
        let ready = project
            .production
            .as_ref()
            .and_then(|q| q.review.as_ref())
            .is_some_and(|r| r.state == ReviewState::Ready);
        let has_still = if ready {
            plan.first_frame.is_some() && plan.last_frame.is_none()
        } else {
            bound.is_some_and(|id| project.input_ids.iter().any(|v| v == id))
        };
        if !motion.valid() || !has_still {
            return Err(INVALID.into());
        }
        issue = None;
        Some(Choice {
            model: LOCAL_MODEL.into(),
            resolution: "source".into(),
            aspect_ratio: shot
                .aspect_ratio
                .clone()
                .or_else(|| project.defaults.as_ref()?.aspect_ratio.clone()),
            supports_guide: false,
            generate_audio: false,
            cost_usd: Some("0".into()),
        })
    } else {
        selected
    };
    Ok(Row {
        local_motion,
        shot_id: shot.id.clone(),
        requested_model: requested,
        selected,
        issue,
        options,
    })
}

// A local preview reuses the user's photo. Without an image, plan one
// independently priced image per shot, to be approved in a separate step.
pub(super) fn preview(
    models: &[Model],
    plan: &materials::Plan,
    count: usize,
    generate: bool,
) -> (Option<String>, Option<Decimal>) {
    let edit = photo(plan).is_some();
    if edit && !generate {
        return (None, Some(Decimal::ZERO));
    }
    models
        .iter()
        .filter(|m| m.kind == Kind::Image)
        .filter_map(|m| {
            let caps = m
                .image
                .as_ref()
                .filter(|c| if edit { c.edits } else { c.generations })?;
            let cost = super::media::cost(caps, &Value::Null, count, edit)?;
            Some((m.id.clone(), cost))
        })
        .min_by_key(|(_, c)| *c)
        .map(|(m, c)| (Some(m), Some(c)))
        .unwrap_or_default()
}

pub(super) fn photo(plan: &materials::Plan) -> Option<&str> {
    plan.first_frame.as_deref().or_else(|| {
        plan.references
            .iter()
            .find(|r| r.kind == materials::Kind::Image)
            .map(|r| r.id.as_str())
    })
}

fn calculate(
    models: &[Model],
    prices: &HashMap<String, Value>,
    project: &VideoProject,
    plan: &materials::Plan,
    planning: Option<Decimal>,
    action: &Action,
) -> Result<Budget, String> {
    if let Action::Route { shot_id, .. } = action {
        if !project.shots.iter().any(|s| s.id == *shot_id)
            || !project
                .production
                .as_ref()
                .is_some_and(|b| b.rows.iter().any(|r| r.shot_id == *shot_id))
        {
            return Err(STALE.into());
        }
    }
    if let Action::Switch { shot_id, model } = action {
        let old = project
            .production
            .as_ref()
            .and_then(|p| p.rows.iter().find(|r| &r.shot_id == shot_id))
            .ok_or(STALE)?;
        if old.is_local() || model == LOCAL_MODEL || !old.options.iter().any(|o| &o.model == model)
        {
            return Err(STALE.into());
        }
    }
    let rows = project
        .shots
        .iter()
        .map(|s| {
            let frame = project
                .production
                .as_ref()
                .and_then(|b| b.review.as_ref())
                .and_then(|r| r.frames.iter().find(|f| f.shot_id == s.id));
            let reviewed = frame.map(|f| materials::Plan {
                first_frame: Some(f.attachment_id.clone()),
                last_frame: f.end_id.clone(),
                references: vec![],
            });
            row(
                models,
                prices,
                project,
                s,
                reviewed.as_ref().unwrap_or(plan),
                action,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    let generate_frames = match action {
        Action::FrameMode { generate } => *generate,
        _ => project
            .production
            .as_ref()
            .is_some_and(|p| p.generate_frames),
    };
    if rows.iter().any(Row::is_local)
        && (matches!(action, Action::SwitchAll { .. })
            || generate_frames
                && !project
                    .production
                    .as_ref()
                    .and_then(|b| b.review.as_ref())
                    .is_some_and(|r| r.state == ReviewState::Ready))
    {
        return Err(INVALID.into());
    }
    // A new video quote must never reprice keyframes that already exist.
    let (preview_model, preview_cost) = match project
        .production
        .as_ref()
        .and_then(|b| b.review.as_ref().map(|r| (b, r)))
    {
        Some((before, review)) if review.state == ReviewState::Ready => (
            before.preview_model.clone(),
            Some(amount(&review.spent_usd)?),
        ),
        _ => preview(models, plan, rows.len(), generate_frames),
    };
    let mut total = Decimal::ZERO;
    let mut complete = preview_cost.is_some();
    for r in &rows {
        if let Some(price) = r.selected.as_ref().and_then(|o| o.cost_usd.as_deref()) {
            total = total.checked_add(amount(price)?).ok_or(INVALID)?;
        } else {
            complete = false;
        }
    }
    let script = match action {
        Action::Narrate { script } => script.as_ref(),
        _ => project
            .production
            .as_ref()
            .and_then(|q| q.narration.as_ref())
            .map(|n| &n.script),
    };
    let narration = script.map(|s| s.quote(models, project)).transpose()?;
    let voice_cost = narration
        .as_ref()
        .map(|n| amount(&n.estimate_usd))
        .transpose()?
        .unwrap_or_default();
    let first = total
        .checked_add(preview_cost.unwrap_or_default())
        .and_then(|n| n.checked_add(voice_cost))
        .and_then(|n| n.checked_add(planning.unwrap_or_default()))
        .ok_or(INVALID)?;
    let (extra, limit) = reserve(first)?;
    let mut budget = Budget {
        guide_refused: false,
        retakes: project
            .production
            .as_ref()
            .map(|p| p.retakes.clone())
            .unwrap_or_default(),
        narration,
        narrators: narration::speakers(models),
        product: (!project.standalone_script()).then(|| {
            project
                .production
                .as_ref()
                .and_then(|p| p.product.clone())
                .unwrap_or_else(|| product::draft(project, plan))
        }),
        price_change: None,
        filming: None,
        generate_frames,
        review: project.production.as_ref().and_then(|p| p.review.clone()),
        version: id(),
        quoted_at: now(),
        input_ids: project.input_ids.clone(),
        rows,
        planning_usd: planning.map(money),
        video_usd: money(total),
        preview_model,
        preview_usd: preview_cost.map(money),
        first_usd: money(first),
        reserve_usd: money(extra),
        limit_usd: money(limit),
        custom_limit: false,
        below_estimate: false,
        complete,
    };
    if let Some(old) = project.production.as_ref().filter(|p| {
        p.custom_limit
            || p.review
                .as_ref()
                .is_some_and(|r| r.state == ReviewState::Ready)
    }) {
        budget.set_limit(&old.limit_usd)?;
        budget.reserve_usd = money((amount(&budget.limit_usd)? - first).max(Decimal::ZERO));
    }
    if project.production.is_none() {
        if let Some(cap) = project
            .revision_impact
            .as_ref()
            .and_then(|i| i.history.last())
            .and_then(|h| h.limit_usd.as_deref())
        {
            budget.set_limit(cap)?;
        }
    }
    Ok(budget)
}

// Historical receipts may contain retired wording. Only live inputs may
// reach a new job. Checking here also covers resumed and guided production.
fn ensure_current_evidence(project: &VideoProject) -> Result<(), String> {
    use super::video_revision::withdrawal;
    if project.withdrawn.is_empty() {
        return Ok(());
    }
    withdrawal::validate(project)?;
    if let Some(q) = &project.production {
        if let Some(facts) = q
            .product
            .as_ref()
            .and_then(product::Product::verified_facts)
        {
            facts.check_evidence(&project.withdrawn)?;
        }
        if q.narration
            .as_ref()
            .is_some_and(|n| withdrawal::contains(&n.script.text, &project.withdrawn))
        {
            return Err(INVALID.into());
        }
    }
    Ok(())
}

pub(super) fn project_index(
    record: &SessionRecord,
    mid: &str,
    apex: &str,
) -> Result<usize, String> {
    if record.session.deleted_at.is_some() {
        return Err("assistant_session_deleted".into());
    }
    let index = record
        .messages
        .iter()
        .position(|m| {
            m.id == mid && m.role == "assistant" && m.status == "completed" && !m.superseded
        })
        .ok_or(STALE)?;
    let plan = record.messages[index].video_project.as_ref().ok_or(STALE)?;
    if plan.apex.as_deref() != Some(apex) {
        return Err(IDENTITY_CHANGED.into());
    }
    Ok(index)
}

impl AssistantHost {
    pub async fn video_budget(
        self: &std::sync::Arc<Self>,
        request: Request,
    ) -> Result<Budget, String> {
        use futures::{stream, StreamExt};
        let identity = self.identity().await?;
        let a = request.authority;
        let generation = a.expected_generation;
        if a.expected_owner != identity.owner || self.generation() != generation {
            return Err(IDENTITY_CHANGED.into());
        }
        self.ensure_accepting_runs()?;
        if let Action::Narrate {
            script: Some(script),
        } = &request.action
        {
            let keys = self.known_keys();
            if [&script.text, &script.voice]
                .iter()
                .any(|v| super::host::scrub_secrets(v, &keys) != v.as_str())
            {
                return Err(INVALID.into());
            }
        }
        validate_id(&a.session_id)?;
        validate_id(&request.message_id)?;
        let store = self.store(&identity.owner)?;
        let control = matches!(
            request.action,
            Action::Pause | Action::Cancel | Action::Resume | Action::ResumeOnce
        );
        let saved_only = control || matches!(request.action, Action::Quote);
        let frame_shot = match &request.action {
            Action::Frame { edit }
                if matches!(edit.source, frame::FrameSource::Generate { .. }) =>
            {
                Some(edit.shot_id.clone())
            }
            _ => None,
        };
        let (mut project, plan, planning) = blocking({
            let store = store.clone();
            let sid = a.session_id.clone();
            let mid = request.message_id.clone();
            let apex = identity.apex.clone();
            move || {
                let record = store.load_record(&sid)?;
                let message = &record.messages[project_index(&record, &mid, &apex)?];
                let project = message.video_project.clone().ok_or(STALE)?;
                if saved_only && project.production.is_some() {
                    return Ok((project, materials::Plan::default(), None));
                }
                if project.input_ids.len()
                    > materials::MAX_REFERENCE_IMAGES
                        + materials::MAX_REFERENCE_AUDIO
                        + materials::MAX_REFERENCE_VIDEO
                {
                    return Err(INVALID.into());
                }
                let (_, items) = media_tools::host::read_materials(
                    &record,
                    store.attachment_root(&sid)?,
                    &project.input_ids,
                )?;
                let mut plan = materials::plan(&items, materials::Use::Auto)?;
                if let Some(shot_id) = frame_shot {
                    frame::edit_materials(
                        &record,
                        store.attachment_root(&sid)?,
                        &mid,
                        &project,
                        &shot_id,
                        &mut plan,
                    )?;
                }
                let planning = message
                    .usage
                    .as_ref()
                    .and_then(|u| u.get("chatCostUsd").or_else(|| u.get("estimatedCostUsd")))
                    .and_then(|v| {
                        v.as_str()
                            .and_then(|s| amount(s).ok())
                            .or_else(|| v.as_number().and_then(|n| amount(&n.to_string()).ok()))
                    });
                // Chat receipts can contain binary float noise. Round an estimate
                // upwards to a nanodollar before adding a 20% budget reserve.
                let planning = planning.map(|cost| {
                    cost.round_dp_with_strategy(9, rust_decimal::RoundingStrategy::AwayFromZero)
                });
                Ok((project, plan, planning))
            }
        })
        .await?;
        let revision = project.edit_history.last().map(|e| e.id.clone());
        let prior = project.production.as_ref().map(|p| p.version.clone());
        if matches!(request.action, Action::Quote) {
            if let Some(quote) = project.production.as_ref() {
                self.ensure_current(&identity, generation).await?;
                return Ok(quote.clone());
            }
        }
        if !matches!(request.action, Action::Quote) && (prior.is_none() || prior != request.version)
        {
            return Err(STALE.into());
        }
        if let Action::BindFrames { frames } = &request.action {
            if photo(&plan).is_some() {
                return Err(STALE.into());
            }
            frame::bind(&mut project, frames)?;
        }
        let old = project.production.as_ref();
        // Quote, cancellation and reading an existing result remain available.
        // Only work covering a blocking interval is ineligible for submission.
        let affected = match &request.action {
            Action::Produce
            | Action::ProduceOnce
            | Action::ProduceNarrated
            | Action::ProduceGuided { .. }
            | Action::ResumeOnce => Some(None),
            Action::Resume
                if old
                    .and_then(|q| q.filming.as_ref())
                    .and_then(|f| f.jobs.last())
                    .is_some_and(|j| j.status == "completed") =>
            {
                Some(None)
            }
            Action::Preview if old.is_some_and(|q| q.preview_model.is_some()) => Some(None),
            Action::Frame { edit }
                if matches!(edit.source, frame::FrameSource::Generate { .. }) =>
            {
                Some(Some(edit.shot_id.as_str()))
            }
            _ => None,
        };
        if affected.is_some() {
            ensure_current_evidence(&project)?;
        }
        if affected.is_some_and(|shot| super::video_project::review::blocked(&project, shot)) {
            return Err(format!(
                "{INVALID}: correct the flagged script intervals before producing"
            ));
        }
        if let Action::ProduceGuided { guide } = &request.action {
            if let Some(before) = old.filter(|p| p.filming.is_some()) {
                let mut budget = before.clone();
                budget.version = id();
                return Box::pin(self.start_with_guide(
                    identity,
                    a,
                    request.message_id,
                    project,
                    budget,
                    Some(guide.clone()),
                ))
                .await;
            }
        }
        if control || old.is_some_and(|p| p.filming.is_some()) {
            return Box::pin(self.control_production(
                identity,
                a,
                request.message_id,
                project,
                request.action,
            ))
            .await;
        }
        let state = old.and_then(|p| p.review.as_ref()).map(|r| r.state);
        if let Action::Frame { edit } = request.action {
            return Box::pin(self.edit_preview_frame(
                identity,
                a,
                request.message_id,
                project,
                plan,
                edit,
            ))
            .await;
        }
        if matches!(state, Some(ReviewState::Making | ReviewState::Paused))
            || state == Some(ReviewState::Ready)
                && matches!(
                    request.action,
                    Action::FrameMode { .. }
                        | Action::Preview
                        | Action::DeclinePreview
                        | Action::Product { .. }
                )
        {
            return Err(STALE.into());
        }
        if matches!(
            request.action,
            Action::Produce
                | Action::ProduceOnce
                | Action::ProduceNarrated
                | Action::ProduceGuided { .. }
                | Action::DeclineVideo
        ) && state != Some(ReviewState::Ready)
        {
            return Err(STALE.into());
        }
        let mut budget = if let Action::Product { facts, views } = &request.action {
            let mut budget = old.cloned().ok_or(STALE)?;
            let review = budget.product.as_ref().ok_or(STALE)?;
            facts.check_evidence(&project.withdrawn)?;
            budget.product = Some(review.confirm(facts.clone(), views.clone())?);
            budget.version = id();
            budget
        } else if matches!(request.action, Action::DeclineVideo) {
            let mut budget = old.cloned().ok_or(STALE)?;
            budget.version = id();
            budget
        } else if matches!(request.action, Action::DeclinePreview) {
            let mut budget = old.cloned().ok_or(STALE)?;
            budget.review = Some(Review {
                state: ReviewState::Declined,
                frames: vec![],
                spent_usd: "0".into(),
            });
            budget.version = id();
            budget
        } else if let Action::Limit { limit_usd } = &request.action {
            let mut budget = old.cloned().ok_or(STALE)?;
            budget.set_limit(limit_usd)?;
            budget.version = id();
            budget
        } else {
            let models = self.models(&identity.apex).await?.models;
            let apex = &identity.apex;
            let prices = stream::iter(
                models
                    .iter()
                    .filter(|m| m.kind == Kind::Video && m.video.is_some())
                    .map(|m| m.id.clone())
                    .collect::<Vec<_>>(),
            )
            .map(|model| async move {
                let price = self
                    .env
                    .provider_prices(apex, &model)
                    .await
                    .unwrap_or(Value::Null);
                (model, price)
            })
            .buffer_unordered(4)
            .collect::<HashMap<_, _>>()
            .await;
            calculate(&models, &prices, &project, &plan, planning, &request.action)?
        };
        self.ensure_current(&identity, generation).await?;
        let approving = matches!(
            request.action,
            Action::Preview
                | Action::Produce
                | Action::ProduceNarrated
                | Action::ProduceOnce
                | Action::ProduceGuided { .. }
        );
        let mut changed = false;
        if approving {
            let prior = old.ok_or(STALE)?;
            if !matches!(request.action, Action::Preview)
                && matches!(request.action, Action::ProduceNarrated) != prior.narration.is_some()
            {
                return Err(STALE.into());
            }
            changed = prior.first_usd != budget.first_usd
                || prior.narration != budget.narration
                || prior.complete != budget.complete
                || prior.preview_model != budget.preview_model
                || prior.preview_usd != budget.preview_usd
                || !prior.same_routes(&budget);
            if changed {
                // No approval carries over to a new estimate. Remember a user's
                // ceiling even if the automatic suggestion would rise.
                budget.set_limit(&prior.limit_usd)?;
                budget.price_change = Some(PriceChange {
                    partial: !prior.complete || !budget.complete,
                    previous_usd: prior.first_usd.clone(),
                    current_usd: budget.first_usd.clone(),
                    delta_usd: money(amount(&budget.first_usd)? - amount(&prior.first_usd)?),
                });
            }
        }
        if approving && !changed {
            let old = old.ok_or(STALE)?;
            // Reusing existing photos is a local review. A missing motion
            // model or a low ceiling still blocks every paid operation.
            let free_review = matches!(request.action, Action::Preview)
                && budget.preview_model.is_none()
                && budget.preview_usd.as_deref() == Some("0")
                && photo(&plan).is_some();
            if budget.preview_usd.is_none()
                || (!free_review
                    && (budget.below_estimate || budget.rows.iter().any(|r| r.selected.is_none())))
                || (!budget.complete
                    && matches!(request.action, Action::Produce | Action::ProduceNarrated))
                || (budget.complete && matches!(request.action, Action::ProduceOnce))
                || budget.rows.is_empty()
                || budget.preview_model != old.preview_model
                || budget.preview_usd != old.preview_usd
                || budget.limit_usd != old.limit_usd
                || budget.first_usd != old.first_usd
                || !budget.same_routes(old)
            {
                return Err(STALE.into());
            }
            if let Action::ProduceGuided { guide } = &request.action {
                return Box::pin(self.start_with_guide(
                    identity,
                    a,
                    request.message_id,
                    project,
                    budget,
                    Some(guide.clone()),
                ))
                .await;
            }
            if matches!(
                request.action,
                Action::Produce | Action::ProduceOnce | Action::ProduceNarrated
            ) {
                if matches!(request.action, Action::ProduceOnce) {
                    budget.filming = Some(Filming {
                        one_only: true,
                        ..Default::default()
                    });
                }
                return Box::pin(self.start_production(
                    identity,
                    a,
                    request.message_id,
                    project,
                    budget,
                ))
                .await;
            }
            if budget.product.as_ref().is_some_and(|p| !p.admissible()) {
                return Err(STALE.into());
            }
            let mut review = Review {
                state: ReviewState::Making,
                frames: vec![],
                spent_usd: "0".into(),
            };
            if budget.preview_model.is_some() {
                budget.review = Some(review);
                return Box::pin(self.produce_preview(
                    identity,
                    a,
                    request.message_id,
                    project,
                    budget,
                    photo(&plan).map(str::to_owned),
                ))
                .await;
            }
            let attachment_id = photo(&plan).ok_or(STALE)?;
            review.frames = budget
                .rows
                .iter()
                .map(|row| Frame {
                    shot_id: row.shot_id.clone(),
                    attachment_id: budget
                        .product
                        .as_ref()
                        .and_then(|p| p.source(&row.shot_id))
                        .unwrap_or(attachment_id)
                        .into(),
                    end_id: None,
                })
                .collect();
            review.state = ReviewState::Ready;
            budget.review = Some(review);
        }
        let host = self.clone();
        blocking(move || {
            let root = if matches!(request.action, Action::BindFrames { .. }) {
                Some(store.attachment_root(&a.session_id)?)
            } else {
                None
            };
            store.mutate(&a.session_id, |record| {
                host.admit(generation)?;
                if record.session.active_run.is_some() {
                    return Err("assistant_session_busy".into());
                }
                let index = project_index(record, &request.message_id, &identity.apex)?;
                if let (Some(root), Action::BindFrames { frames }) = (&root, &request.action) {
                    let mut seen = std::collections::HashSet::new();
                    for frame in frames {
                        if seen.insert(&frame.attachment_id) {
                            frame::check_import(
                                record,
                                root.clone(),
                                &request.message_id,
                                &frame.attachment_id,
                            )?;
                        }
                    }
                    host.admit(generation)?;
                }
                let project = record.messages[index].video_project.as_mut().ok_or(STALE)?;
                if project.edit_history.last().map(|e| &e.id) != revision.as_ref()
                    || project.production.as_ref().map(|b| &b.version) != prior.as_ref()
                {
                    return Err(STALE.into());
                }
                project.production = Some(budget.clone());
                Ok(budget)
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_budget_remembers_explicit_switch_even_after_two_missing_catalog_reads() {
        let mut project:VideoProject=serde_json::from_value(serde_json::json!({
            "title":"New","shots":[{"id":"a","duration":5,"model":"initial","sellingPoint":"glass","composition":"side","camera":"pan"}]
        })).unwrap();
        let reprice = |p: &VideoProject| {
            calculate(
                &[],
                &HashMap::new(),
                p,
                &materials::Plan::default(),
                None,
                &Action::Quote,
            )
            .unwrap()
        };
        let mut prior = reprice(&project);
        prior.rows[0].requested_model = Some("chosen".into());
        project.production = Some(prior);
        for _ in 0..2 {
            let next = reprice(&project);
            assert_eq!(next.rows[0].requested_model.as_deref(), Some("chosen"));
            assert!(next.rows[0].selected.is_none());
            project.production = Some(next);
        }
    }
    #[test]
    fn video_budget_repricing_preserves_sunk_preview_cost_and_interrupt_never_replays() {
        let mut project: VideoProject = serde_json::from_value(serde_json::json!({
            "title":"Test","shots":[{"id":"s","duration":5,"sellingPoint":"T","composition":"front","camera":"static"}]
        })).unwrap();
        let quote = |p: &VideoProject| {
            calculate(
                &[],
                &HashMap::new(),
                p,
                &materials::Plan::default(),
                None,
                &Action::Refresh,
            )
            .unwrap()
        };
        let mut budget = quote(&project);
        let version = budget.version.clone();
        budget.preview_model = Some("test/keyframes".into());
        budget.review = Some(Review {
            state: ReviewState::Making,
            spent_usd: "0.42".into(),
            frames: vec![],
        });
        budget.interrupt();
        assert_eq!(budget.review.as_ref().unwrap().state, ReviewState::Paused);
        assert_ne!(budget.version, version);
        budget.review.as_mut().unwrap().state = ReviewState::Ready;
        project.production = Some(budget);
        let updated = quote(&project);
        assert_eq!(updated.preview_model.as_deref(), Some("test/keyframes"));
        assert_eq!(updated.first_usd, "0.42");
    }
    #[test]
    fn video_budget_retired_lines_cannot_reenter_product_or_recording() {
        for name in ["color", "material", "packaging", "logo", "shape"] {
            let facts: product::Facts =
                serde_json::from_value(serde_json::json!({(name): "Retired line"})).unwrap();
            assert!(facts.check_evidence(&["retired".into()]).is_err());
            assert!(facts.check_evidence(&["different".into()]).is_ok());
        }
    }
    #[test]
    fn video_budget_exact_reserve_and_invalid_limits() {
        assert_eq!(
            reserve(amount("10").unwrap()).unwrap(),
            (Decimal::from(2), Decimal::from(12))
        );
        assert_eq!(money(reserve(amount("0.005").unwrap()).unwrap().0), "0.001");
        for value in ["-1", "NaN", "1e2000", "", "infinity"] {
            assert!(amount(value).is_err())
        }
    }
}

#[cfg(test)]
mod model_tests;

#[cfg(test)]
mod route_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn video_mixed_production_quotes_only_authorized_cloud_work() {
        let mut p: VideoProject = serde_json::from_value(json!({"title":"Test","inputIds":["pic"],"shots":[{"id":"s","duration":5,"model":"specific","productionHint":"pull","composition":"front","camera":"pull"}]})).unwrap();
        let plan = materials::Plan {
            first_frame: Some("pic".into()),
            ..Default::default()
        };
        let quote = |p: &VideoProject, a: &Action| {
            calculate(&[], &HashMap::new(), p, &plan, Some(Decimal::new(5, 2)), a).unwrap()
        };
        let original = quote(&p, &Action::Quote);
        assert!(!original.complete);
        p.production = Some(original);
        let change = |motion: Value| {
            serde_json::from_value::<Action>(json!({"action":"route","shotId":"s","motion":motion}))
                .unwrap()
        };
        let local = quote(&p, &change(json!({"kind":"pull","zoom":180,"x":60,"y":47})));
        assert_eq!(local.video_usd, "0");
        assert!(local.complete);
        assert_eq!(local.first_usd, "0.05");
        assert_eq!(
            serde_json::to_value(&p.shots[0]).unwrap()["productionHint"],
            "pull"
        );
        p.production = Some(local);
        let refresh = quote(&p, &Action::Refresh);
        assert!(refresh.complete);
        assert!(refresh.same_routes(p.production.as_ref().unwrap()));
        let moved = quote(&p, &change(json!({"kind":"pull","zoom":180,"x":62,"y":47})));
        assert_eq!(moved.first_usd, refresh.first_usd);
        assert!(!moved.same_routes(&refresh));
        for invalid in [
            change(json!({"kind":"push","zoom":100,"x":10,"y":50})),
            change(json!({"kind":"push","zoom":200,"x":101,"y":50})),
            Action::FrameMode { generate: true },
            Action::Route {
                shot_id: "other".into(),
                motion: None,
            },
            Action::Switch {
                shot_id: "s".into(),
                model: LOCAL_MODEL.into(),
            },
        ] {
            assert!(calculate(&[], &HashMap::new(), &p, &plan, None, &invalid).is_err());
        }
        let back = quote(&p, &change(Value::Null));
        assert_eq!(back.rows[0].requested_model.as_deref(), Some("specific"));
        assert!(!back.complete);
    }
}
