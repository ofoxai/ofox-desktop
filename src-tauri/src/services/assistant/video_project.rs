//! Video planning is a text deliverable. The current user turn can
//! request a storyboard, but its contents never authorize paid generation.
use super::{
    host::{blocking, scrub_secrets_in, AssistantHost, RunControl, STATE},
    media_tools::{host::still_running, VideoDefaults},
    store::director_update::Pin,
    types::{id, Message, VideoChapter, VideoFactRequest, VideoProject},
};
mod chapter_origin;
mod chapters;
mod constraints;
mod creative;
mod intent;
pub(super) mod review;
pub(super) mod script;
pub(super) mod visual;
use chapters::requested_duration;
pub(super) use constraints::asks_to_search;
pub(super) use intent::{classify, director_disabled, instructions, Intent};

pub(super) fn previous<'a>(text: &str, messages: &'a [Message]) -> Option<&'a Message> {
    chapters::previous(text, messages)
}
use regex::Regex;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, LazyLock,
};

pub(super) const INVALID: &str = "assistant_video_project_invalid";
pub(super) const TOOL: &str = "plan_product_video";
pub(super) const FACT: &str = "request_product_fact";

pub(super) struct Brief {
    prior_reply: Option<String>,
    pub(super) prior_visual: Option<visual::VisualDirection>,
    pub(super) selection: Option<creative::Selection>,
    pub(super) previous_director: Option<Pin>,
    pub(super) director: std::sync::OnceLock<Pin>,
    pub duration: Option<u32>,
    pub(super) chapter: Option<VideoChapter>,
    prior_product: Option<super::video_budget::product::Facts>,
    origin: Option<chapter_origin::Origin>,
    pub alternatives: bool,
    pub can_ask: bool,
    reference: Option<super::video_reference::Evidence>,
    prior_study: Vec<super::video_reference::Segment>,
    prior_inputs: Vec<String>,
    previous_choices: Vec<VideoDefaults>,
    previous_defaults: Option<VideoDefaults>,
    saved: AtomicBool,
}

impl Brief {
    /// Only a direct conversion of the last script can cite its user's
    /// original wording and selected stills. Never re-send files here.
    pub(super) fn inherit_draft(
        &mut self,
        text: &str,
        reply: &Message,
        history: &[Message],
        apex: &str,
    ) {
        if self.prior_reply.is_some()
            || reply.role != "assistant"
            || reply.status != "completed"
            || reply.superseded
            || reply.video_draft_apex.as_deref() != Some(apex)
            || !intent::converts_prior(&instructions(text))
        {
            return;
        }
        let Some(author) = history
            .iter()
            .rev()
            .filter(|m| !m.superseded)
            .nth(1)
            .filter(|m| m.role == "user" && m.run_id.is_some() && m.run_id == reply.run_id)
        else {
            return;
        };
        self.prior_reply = Some(reply.id.clone());
        if self.duration.is_none() {
            self.duration = requested_duration(&instructions(&author.content));
            self.chapter = VideoChapter::first(self.duration);
        }
        self.prior_inputs = author
            .attachments
            .iter()
            .filter(|a| {
                matches!(
                    super::materials::Kind::of_mime(&a.mime_type),
                    Some(super::materials::Kind::Image)
                ) && a.status == "ready"
            })
            .map(|a| a.id.clone())
            .collect();
    }

    // Link only the user turn behind a verified clarification or an explicit
    // script conversion. A current brief never scans unrelated chat history.
    pub(super) fn prior_style_request<'a>(&self, messages: &'a [Message]) -> Option<&'a str> {
        let id = self.prior_reply.as_ref()?;
        let reply = messages.iter().find(|m| {
            &m.id == id
                && !m.superseded
                && m.role == "assistant"
                && (m.video_fact_request.is_some() || m.video_draft_apex.is_some())
        })?;
        let run = reply.run_id.as_ref()?;
        let author = messages
            .iter()
            .find(|m| m.role == "user" && !m.superseded && m.run_id.as_ref() == Some(run))?;
        (!director_disabled(&author.content)).then_some(author.content.as_str())
    }

    pub(super) fn chapter_goal(&self) -> Option<&Value> {
        self.origin.as_ref()?.goal.as_ref()
    }

    pub(super) fn previous_segment_count(&self) -> usize {
        self.prior_study.len()
    }

    pub(super) fn chapter_duration(&self) -> Option<u32> {
        self.chapter.as_ref().map(|c| c.seconds).or(self.duration)
    }

    pub fn saved(&self) -> bool {
        self.saved.load(Ordering::Acquire)
    }
}

/// The host decides on the original user text, before attachments, skills
/// or saved preferences can affect the prompt.
pub(super) fn brief(text: &str) -> Option<Brief> {
    if classify(text) != Intent::Storyboard {
        return None;
    }
    Some(new_brief(&intent::instructions(text)))
}

fn new_brief(text: &str) -> Brief {
    static ALTERNATIVES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)(?:没有|没想好|没定|没确定|暂无|没|无)(?:明确|具体)?(?:创意|方向|思路|想法|风格)",
            r"|(?:三|3)(?:套|种|个|条)(?:创意|方向|方案|风格)",
            r"|(?:アイデア|方針|方向性|イメージ|案)(?:が|は)?(?:未定|ない|決まっていない|ありません)|[3三](?:つの)?案",
            r"|\b(?:no (?:clear |creative |specific )?(?:idea|direction|style|concept)|(?:three|3) (?:creative )?(?:options|ideas|directions|concepts))\b",
        )).expect("fixed alternative request pattern")
    });
    let duration = requested_duration(text);
    Brief {
        prior_visual: None,
        prior_reply: None,
        selection: None,
        duration,
        chapter: VideoChapter::first(duration),
        prior_product: None,
        origin: None,
        previous_director: None,
        director: Default::default(),
        alternatives: ALTERNATIVES.is_match(text),
        can_ask: true,
        reference: None,
        prior_study: vec![],
        prior_inputs: vec![],
        previous_choices: vec![],
        previous_defaults: None,
        saved: AtomicBool::new(false),
    }
}

/// The deliberate reference action is itself a request for a storyboard.
/// Its transient samples must never be replayed by a follow-up.
pub(super) fn reference_brief(text: &str, reference: super::video_reference::Evidence) -> Brief {
    let duration = requested_duration(&instructions(text));
    Brief {
        prior_visual: None,
        prior_reply: None,
        selection: None,
        duration,
        chapter: VideoChapter::first(duration),
        prior_product: None,
        origin: None,
        previous_director: None,
        director: Default::default(),
        alternatives: brief(text).is_some_and(|b| b.alternatives),
        can_ask: false,
        reference: Some(reference),
        prior_study: vec![],
        prior_inputs: vec![],
        previous_choices: vec![],
        previous_defaults: None,
        saved: AtomicBool::new(false),
    }
}

/// Use the previous reply for facts and concepts. Explicit chapter commands
/// may also resume the latest project on the selected branch.
/// A pending question carries source ids and duration, never an approval.
#[cfg(test)]
fn turn_brief(text: &str, previous: Option<&Message>, apex: &str) -> Option<Brief> {
    plan(classify(text), text, previous, apex)
}

pub(super) fn plan(
    kind: Intent,
    text: &str,
    previous: Option<&Message>,
    apex: &str,
) -> Option<Brief> {
    if previous.is_some_and(|m| m.video_fact_request.is_some()) {
        // A tracking parameter like utm_source=banner does not request a
        // still. Apply the normal reply and region checks to the label alone.
        let raw = text.trim();
        let scope = fact_instructions(raw)?;
        if scope != raw {
            return continuation(scope, previous, apex);
        }
    }
    if kind.text_only() || kind == Intent::Direct {
        return None;
    }
    // "Choose concept 2 and make the ad" still refers to the previous inputs.
    let clean = instructions(text);
    continuation(&clean, previous, apex)
        .or_else(|| (kind == Intent::Storyboard).then(|| new_brief(&clean)))
}

pub(super) fn needs_own_turn(text: &str) -> bool {
    let kind = classify(text);
    kind.text_only() || kind == Intent::Storyboard || chapters::next_requested(text)
}

/// A public registration link can contain a question mark or even a
/// duration-like parameter. Treat a standalone link as data only while a
/// clarification is pending. Do not fetch it or change the cited user text.
fn fact_instructions(text: &str) -> Option<&str> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)[a-z][a-z0-9+.-]*://|\b(?:https?|javascript|vbscript|file|mailto|blob)\s*:|\bdata:[^,\s]*,|^//")
            .expect("possible link")
    });
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^(?:(?:报名|预约|登记)?(?:入口|链接|网址|地址)(?:是|为)?",
            r"|来源|出处|参考资料|source|reference|出典|情報源|ソース",
            r"|(?:(?:registration|sign[ -]?up|booking) )?(?:link|url)",
            r"|(?:申し?込み?|予約)(?:先|リンク|URL))\s*[:：]?$"
        ))
        .expect("fact link label")
    });
    let Some(start) = LINK.find(text) else {
        return Some(text);
    };
    let label = text[..start.start()].trim();
    let link = text[start.start()..].trim_end_matches('。');
    // A sentence citing a source is ordinary prose. Keep its question,
    // cancellation and topic-change checks intact.
    if !label.is_empty() && !LABEL.is_match(label) {
        return Some(text);
    }
    if !start.as_str().eq_ignore_ascii_case("https://")
        || link[start.len()..].starts_with('/')
        || link.contains(['\\', '？', '，', '。', '；', '！', '、', ',', ';'])
        || link.ends_with('?')
        || link.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    super::web::web_url(link)?;
    Some(label)
}

fn continuation(text: &str, previous: Option<&Message>, apex: &str) -> Option<Brief> {
    let reply =
        previous.filter(|m| m.role == "assistant" && m.status == "completed" && !m.superseded)?;
    static UNRELATED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)^\s*(?:hi|hello|你好|こんにちは|谢谢|thanks|ありがとう)[!！。.\s]*$",
        r"|[?？]|取消|算了|先不|不用了|不要做|别做|新项目|另做|换一款|换个话题|转动一下|怎么|如何|翻译|生成(?:图片|视频)|停止",
        r"|キャンセル|やめて|中止|翻訳|回転させ|別の話|別の商品|新規プロジェクト",
        r"|\b(?:cancel|stop|never mind|forget it|change (?:the )?subject|new project|another product|instead|rotate|animate|translate|how to)\b",
    )).expect("fixed topic change pattern")
    });
    if UNRELATED.is_match(text) {
        return None;
    }
    if let Some(pending) = reply.video_fact_request.as_ref().filter(|q| q.apex == apex) {
        static REFUSAL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)^\s*(?:don't|don’t|do not)\b").expect("decline fact request")
        });
        if chapters::next_requested(text) || REFUSAL.is_match(text) {
            return None;
        }
        let duration = requested_duration(text).or(pending.duration);
        return Some(Brief {
            prior_visual: None,
            prior_reply: Some(reply.id.clone()),
            selection: None,
            previous_director: pending.director_version.clone(),
            director: Default::default(),
            duration,
            chapter: VideoChapter::first(duration),
            prior_product: None,
            origin: None,
            alternatives: pending.alternatives,
            can_ask: false,
            reference: None,
            prior_study: vec![],
            prior_inputs: pending.input_ids.clone(),
            previous_choices: vec![pending.choices.clone()],
            previous_defaults: pending.defaults.clone(),
            saved: AtomicBool::new(false),
        });
    }
    let plan = reply
        .video_project
        .as_ref()
        .filter(|p| p.apex.as_deref() == Some(apex))?;
    let advancing = chapters::next_requested(text);
    if !advancing && (plan.direction.is_none() || !intent::selects_concept(text)) {
        return None;
    }
    let requested = requested_duration(text);
    let chapter = if advancing {
        Some(plan.chapter.as_ref()?.next()?)
    } else if requested.is_some() {
        VideoChapter::first(requested)
    } else {
        plan.chapter.clone()
    };
    let mut previous_choices = plan
        .shots
        .iter()
        .map(|s| VideoDefaults {
            model: s.model.clone(),
            resolution: s.resolution.clone(),
            aspect_ratio: s.aspect_ratio.clone(),
            generate_audio: s.generate_audio,
            duration: None,
        })
        .collect::<Vec<_>>();
    if advancing {
        // Only project-wide choices apply to a different set of shots.
        let mut common = previous_choices.first()?.clone();
        for choice in &previous_choices {
            if common.model != choice.model {
                common.model = None;
            }
            if common.resolution != choice.resolution {
                common.resolution = None;
            }
            if common.aspect_ratio != choice.aspect_ratio {
                common.aspect_ratio = None;
            }
            if common.generate_audio != choice.generate_audio {
                common.generate_audio = None;
            }
        }
        previous_choices = vec![common];
    }
    Some(Brief {
        prior_visual: plan.visual_direction.clone(),
        prior_reply: Some(reply.id.clone()),
        selection: if advancing {
            None
        } else {
            Some(creative::Selection {
                direction: plan.direction.clone()?,
                creative_brief: plan.creative_brief.clone(),
            })
        },
        previous_director: plan
            .director_version
            .clone()
            .or_else(|| plan.production.as_ref().map(|_| Pin::conflict())),
        director: Default::default(),
        duration: chapter
            .as_ref()
            .map(|c| c.total_seconds)
            .or(requested)
            .or_else(|| {
                plan.shots
                    .iter()
                    .try_fold(0u32, |sum, s| sum.checked_add(s.duration))
            }),
        alternatives: false,
        can_ask: false,
        reference: None,
        prior_study: plan.reference_study.clone(),
        prior_inputs: plan.input_ids.clone(),
        previous_defaults: plan.defaults.clone(),
        previous_choices,
        origin: if advancing {
            Some(chapter_origin::Origin::capture(plan)?)
        } else {
            None
        },
        chapter,
        prior_product: plan
            .production
            .as_ref()
            .and_then(|budget| budget.product.as_ref())
            .and_then(|product| product.verified_facts())
            .or(plan.product.as_ref())
            .cloned(),
        saved: AtomicBool::new(false),
    })
}

fn storyboard(args: Value, duration: Option<u32>) -> Result<VideoProject, String> {
    if [
        "apex",
        "production",
        "defaults",
        "inputIds",
        "timeline",
        "editHistory",
        "referenceStudy",
        "creativeReview",
        "withdrawn",
        "revisionImpact",
        "withdrawalLog",
        "platforms",
        "directorVersion",
        "chapter",
    ]
    .iter()
    .any(|field| args.get(field).is_some())
    {
        return Err(INVALID.into());
    }
    let mut plan: VideoProject = serde_json::from_value(args).map_err(|_| INVALID)?;
    if let Some(product) = &plan.product {
        product.validate()?;
    }
    let bounded = |text: &str, limit| !text.trim().is_empty() && text.chars().count() <= limit;
    if !bounded(&plan.title, 120) || !(2..=60).contains(&plan.shots.len()) {
        return Err(INVALID.into());
    }
    if let Some(direction) = &plan.direction {
        let mut titles = std::collections::HashSet::new();
        let mut premises = std::collections::HashSet::new();
        if direction.recommended >= direction.concepts.len()
            || !bounded(&direction.reason, 320)
            || direction.concepts.iter().any(|c| {
                !bounded(&c.title, 100)
                    || !bounded(&c.premise, 420)
                    || !bounded(&c.element, 180)
                    || !titles.insert(c.title.trim().to_lowercase())
                    || !premises.insert(c.premise.trim().to_lowercase())
            })
        {
            return Err(INVALID.into());
        }
    }
    if let Some(visual) = &plan.visual_direction {
        visual.validate(plan.shots.len())?;
    }
    creative::validate(&plan)?;
    let mut total = 0u32;
    for shot in &mut plan.shots {
        if !shot.id.is_empty()
            || shot.photo.is_some_and(|n| !(1..=9).contains(&n))
            || [&shot.model, &shot.resolution, &shot.aspect_ratio]
                .iter()
                .filter_map(|s| s.as_ref())
                .any(|s| !bounded(s, 160) || s.chars().any(char::is_control))
            || shot.duration == 0
            || shot.purpose.as_ref().is_some_and(|s| !bounded(s, 240))
            || shot
                .selling_point
                .as_ref()
                .is_some_and(|s| !bounded(s, 240))
            || (shot.purpose.is_none() && (plan.script.is_some() || shot.selling_point.is_none()))
            || !bounded(&shot.composition, 500)
            || !bounded(&shot.camera, 240)
        {
            return Err(INVALID.into());
        }
        total = total.checked_add(shot.duration).ok_or(INVALID)?;
        shot.id = id();
    }
    if let Some(seconds) = duration.filter(|n| *n != total) {
        return Err(format!(
            "{INVALID}: duration is {total}s; the shots must total {seconds}s"
        ));
    }
    script::validate(&plan, total)?;
    Ok(plan)
}

fn fact_choices(args: &mut Value) -> Result<VideoDefaults, String> {
    let choices: VideoDefaults = match args.as_object_mut().and_then(|m| m.remove("choices")) {
        Some(options) => serde_json::from_value(options).map_err(|_| INVALID)?,
        None => VideoDefaults::default(),
    };
    if args.as_object().is_some_and(|map| map.len() == 2)
        && choices.duration.is_none()
        && [&choices.model, &choices.aspect_ratio, &choices.resolution]
            .iter()
            .filter_map(|s| s.as_ref())
            .all(|s| {
                !s.trim().is_empty() && s.chars().count() <= 160 && !s.chars().any(char::is_control)
            })
        && matches!(
            args["field"].as_str(),
            Some("product" | "claim" | "brand" | "goal" | "source" | "action")
        )
        && args["question"].as_str().is_some_and(|s| {
            !s.trim().is_empty()
                && s.chars().count() <= 240
                && !s.chars().any(char::is_control)
                && s.matches(['?', '？']).count() <= 1
        })
    {
        Ok(choices)
    } else {
        Err(INVALID.into())
    }
}

/// Preserve explicit choices through clarification and concept changes.
/// If settings vary, changing the number of shots makes inheritance ambiguous.
fn carry_choices(
    previous: &[VideoDefaults],
    plan: &mut VideoProject,
    text: &str,
) -> Result<(), String> {
    let text = constraints::directions(text);
    let silent = constraints::silent_film(&text);
    if silent {
        // Set per-shot choices before defaults are applied by the estimator.
        constraints::apply_silence(plan)?;
    }
    let Some(first) = previous.first() else {
        return Ok(());
    };
    let unrequested = |old: &Option<String>, new: &Option<String>| {
        old.as_ref().zip(new.as_ref()).is_some_and(|(a, b)| {
            !a.eq_ignore_ascii_case(b) && !text.contains(&b.to_ascii_lowercase())
        })
    };
    let same_count = previous.len() == plan.shots.len();
    if !same_count && previous.iter().any(|value| value != first) {
        return Err(format!(
            "{INVALID}: keep the shot count when combining concepts with distinct settings"
        ));
    }
    for (index, shot) in plan.shots.iter_mut().enumerate() {
        let prior = if same_count { &previous[index] } else { first };
        if unrequested(&prior.model, &shot.model)
            || unrequested(&prior.resolution, &shot.resolution)
            || unrequested(&prior.aspect_ratio, &shot.aspect_ratio)
            || matches!((prior.generate_audio,shot.generate_audio), (Some(false),Some(true)) if !constraints::enables_sound(&text))
            || matches!((prior.generate_audio,shot.generate_audio), (Some(true),Some(false)) if !silent)
        {
            return Err(format!(
                "{INVALID}: keep the user's earlier production settings"
            ));
        }
        if shot.model.is_none() {
            shot.model.clone_from(&prior.model);
        }
        if shot.resolution.is_none() {
            shot.resolution.clone_from(&prior.resolution);
        }
        if shot.aspect_ratio.is_none() {
            shot.aspect_ratio.clone_from(&prior.aspect_ratio);
        }
        shot.generate_audio = shot.generate_audio.or(prior.generate_audio);
    }
    Ok(())
}

impl AssistantHost {
    pub(super) async fn save_video_project(
        &self,
        run: &Arc<RunControl>,
        params: &Value,
    ) -> Result<Value, String> {
        let brief = run
            .video_brief
            .as_ref()
            .ok_or("assistant_capability_disabled")?;
        let mut call = self.tool_call(run, params).await?;
        scrub_secrets_in(&mut call.args, &run.secrets());
        super::mcp::scrub_video_project(&mut call.args, &run.mcp)?;
        let (mut plan, mut choices, receipt) = if params["name"] == FACT {
            if !brief.can_ask {
                return Err(INVALID.into());
            }
            (None, fact_choices(&mut call.args)?, json!({"asked":true}))
        } else {
            let study = super::video_reference::study(&mut call.args, brief.reference.as_ref())?;
            let mut plan = storyboard(call.args, brief.chapter_duration())?;
            if plan.script.is_none() {
                return Err(format!("{INVALID}: include the timed script"));
            }
            plan.chapter = brief.chapter.clone();
            if brief.origin.is_some() {
                plan.product = brief.prior_product.clone().or(plan.product);
            }
            plan.reference_study = if study.is_empty() {
                brief.prior_study.clone()
            } else {
                study
            };
            if brief.alternatives && plan.direction.is_none() {
                return Err(format!("{INVALID}: three distinct concepts are required"));
            }
            if brief.selection.is_some() && plan.direction.is_some() {
                return Err(format!("{INVALID}: expand the chosen direction only"));
            }
            plan.apex = Some(run.identity.apex.clone());
            let duration = plan.shots.iter().map(|shot| shot.duration).sum::<u32>();
            let count = plan.shots.len();
            (
                Some(plan),
                VideoDefaults::default(),
                json!({"saved":true,"duration":duration,"shots":count}),
            )
        };
        let store = self.store(&run.identity.owner)?;
        let r = run.clone();
        let target = r.reply_id();
        blocking(move || {
            store.mutate(&r.session_id, |record| {
                still_running(record, &r)?;
                let brief = r.video_brief.as_ref().ok_or(STATE)?;
                if brief.origin.is_some()
                    && record
                        .messages
                        .iter()
                        .filter(|m| !m.superseded && m.status == "completed")
                        .filter_map(|m| m.video_project.as_ref())
                        .any(|p| {
                            p.apex.as_deref() == Some(r.identity.apex.as_str())
                                && p.chapter == brief.chapter
                        })
                {
                    return Err(format!("{INVALID}: chapter already exists"));
                }
                let mut inputs = brief.prior_inputs.clone();
                let user = record.messages.iter().rev().find(|m| {
                    m.role == "user"
                        && !m.superseded
                        && m.run_id.as_deref().is_some_and(|id| r.owns_native_run(id))
                });
                if let Some(user) = user {
                    for file in &user.attachments {
                        if brief
                            .reference
                            .as_ref()
                            .is_some_and(|e| e.attachment_id == file.id)
                        {
                            continue;
                        }
                        if super::materials::Kind::of_mime(&file.mime_type).is_some()
                            && !inputs.contains(&file.id)
                        {
                            inputs.push(file.id.clone());
                        }
                    }
                }
                let text = user.map_or("", |m| m.content.as_str());
                if plan.is_none() && constraints::silent_film(&constraints::directions(text)) {
                    choices.generate_audio = Some(false);
                }
                if let Some(project) = &mut plan {
                    carry_choices(&brief.previous_choices, project, text)?;
                    project.input_ids = inputs.clone();
                    creative::sources(
                        project,
                        text,
                        brief.prior_reply.as_deref(),
                        &record.messages,
                        &record.attachments,
                    )?;
                    let parent = brief
                        .prior_reply
                        .as_ref()
                        .and_then(|mid| {
                            record
                                .messages
                                .iter()
                                .find(|m| &m.id == mid && !m.superseded && m.status == "completed")
                        })
                        .and_then(|m| m.video_project.as_ref())
                        .filter(|p| p.apex == project.apex);
                    if let Some(origin) = &brief.origin {
                        origin.check(parent.ok_or(INVALID)?, project)?;
                        chapter_origin::check_inputs(
                            &store.attachment_root(&r.session_id)?,
                            &record.attachments,
                            &brief.prior_inputs,
                        )?;
                    }
                    if let Some(parent) = parent {
                        project.withdrawn.clone_from(&parent.withdrawn);
                        super::video_revision::withdrawal::validate(project)?;
                    }
                }
                let reply = record
                    .messages
                    .iter_mut()
                    .find(|message| {
                        message.id == target
                            && message.role == "assistant"
                            && message.status == "streaming"
                            && message
                                .run_id
                                .as_deref()
                                .is_some_and(|id| r.owns_native_run(id))
                    })
                    .ok_or(STATE)?;
                if reply.video_project.is_some() || reply.video_fact_request.is_some() {
                    return Err(format!(
                        "{INVALID}: storyboard already saved for this reply"
                    ));
                }
                if let Some(project) = &mut plan {
                    project.director_version = brief.director.get().cloned();
                    project.defaults = if brief.previous_choices.is_empty() {
                        record.session.media.video.clone()
                    } else {
                        brief.previous_defaults.clone()
                    };
                    reply.video_project = plan;
                } else {
                    reply.video_fact_request = Some(VideoFactRequest {
                        director_version: brief.director.get().cloned(),
                        apex: r.identity.apex.clone(),
                        duration: brief.duration,
                        alternatives: brief.alternatives,
                        input_ids: inputs,
                        choices,
                        defaults: record.session.media.video.clone(),
                    });
                }
                Ok(())
            })
        })
        .await?;
        self.validate_run(run)?;
        brief.saved.store(true, Ordering::Release);
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_chapter_continues_only_the_current_branch_without_approval() {
        let mut last: Message=serde_json::from_value(json!({
            "id":id(),"role":"assistant","content":"Done","status":"completed","createdAt":0,
            "videoProject":{"title":"Glass","apex":"ofox.ai","chapter":VideoChapter::first(Some(45)),
                "shots":[
                    {"duration":15,"model":"a","aspectRatio":"9:16","sellingPoint":"glass","composition":"front","camera":"pan"},
                    {"duration":15,"model":"b","aspectRatio":"9:16","sellingPoint":"glass","composition":"front","camera":"still"}
                ]}
        })).unwrap();
        let greeting: Message = serde_json::from_value(
            json!({"id":id(),"role":"assistant","content":"Hi","status":"completed","createdAt":1}),
        )
        .unwrap();
        let messages = [last.clone(), greeting];
        for text in ["继续下一章", "Next chapter", "次の章を作成"] {
            let next = turn_brief(text, previous(text, &messages), "ofox.ai").unwrap();
            assert_eq!(next.chapter_duration(), Some(15));
            assert_eq!(next.previous_choices[0].model, None);
            assert_eq!(
                next.previous_choices[0].aspect_ratio.as_deref(),
                Some("9:16")
            );
        }
        assert!(turn_brief("不要继续下一章", Some(&last), "ofox.ai").is_none());
        assert!(turn_brief("Next chapter", Some(&last), "ofox.io").is_none());
        let plan = last.video_project.as_mut().unwrap();
        plan.chapter = plan.chapter.as_ref().unwrap().next();
        assert!(turn_brief("继续下一章", Some(&last), "ofox.ai").is_none());
    }

    #[test]
    fn video_project_draft_sources_are_local_to_one_completed_script() {
        let messages:Vec<Message> = serde_json::from_value(json!([
            {"role":"user","content":"只写 15 秒视频脚本","id":"u","status":"completed","createdAt":1,"runId":"x",
             "attachments":[{"id":"p","name":"image.png","mimeType":"image/png","sizeBytes":42,"status":"ready"}]},
            {"role":"assistant","id":"a","runId":"x","createdAt":2,"status":"completed","content":"Written","videoDraftApex":"ofox.ai"}
        ])).unwrap();
        for (text, region, linked) in [
            ("把这稿转成分镜", "ofox.ai", true),
            ("把这稿转成分镜", "ofox.io", false),
            ("制作新广告", "ofox.ai", false),
        ] {
            let mut b = brief(text).unwrap();
            b.inherit_draft(text, &messages[1], &messages, region);
            assert_eq!(b.duration, linked.then_some(15));
            assert_eq!(
                b.prior_style_request(&messages),
                linked.then_some("只写 15 秒视频脚本")
            );
            assert_eq!(b.prior_inputs.len(), usize::from(linked));
        }
    }

    #[test]
    fn video_project_script_timing_is_independent_of_shot_cuts() {
        let shot = json!({"duration":5,"purpose":"Identify one edge","composition":"Front","camera":"hold"});
        let raw = json!({"title":"Fold","shots":[shot,shot,shot],
            "script":{"beats":[
                {"startMs":0,"endMs":6200,"purpose":"Question","change":"Notice the edge"},
                {"startMs":6200,"endMs":9000,"purpose":"Demonstrate","change":"Align the paper"},
                {"startMs":9000,"endMs":15000,"purpose":"Payoff","change":"Check the fold"}],
            "rows":[{"startMs":0,"endMs":7300,"visual":"Mark an edge","voiceover":"Find the edge","subtitle":"Edge","sound":"Paper"},
                {"startMs":7300,"endMs":15000,"visual":"Hold on the fold","silence":true}]}});
        let saved = serde_json::to_value(storyboard(raw.clone(), Some(15)).unwrap()).unwrap();
        assert_eq!(saved["script"], raw["script"]);
        assert_eq!(saved["shots"][0]["purpose"], shot["purpose"]);
        assert!(saved["shots"][0].get("sellingPoint").is_none());
        for (path, value) in [
            ("/script/beats/0/startMs", json!(1)),
            ("/script/beats/1/startMs", json!(6199)),
            ("/script/rows/0/endMs", json!(7301)),
            ("/script/rows/1/endMs", json!(15001)),
            ("/script/rows/1/silence", json!(false)),
            ("/script/rows/0/voiceover", json!(" ")),
            ("/script/beats", json!([])),
            ("/shots/0/purpose", json!(" ")),
            ("/shots/0/duration", json!(5.2)),
        ] {
            let mut bad = raw.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(storyboard(bad, None).is_err(), "{path}");
        }
        for field in ["dialogue", "voiceover", "sound", "approved"] {
            let mut bad = raw.clone();
            bad["script"]["rows"][1][field] = json!("extra");
            assert!(storyboard(bad, Some(15)).is_err(), "{field}");
        }
    }

    #[test]
    fn creative_brief_keeps_the_recommended_mechanism_distinct() {
        let shot =
            json!({"duration":5,"sellingPoint":"glass","composition":"front","camera":"hold"});
        let raw = json!({"title":"Glass","shots":[shot,shot],"creativeBrief":{
            "audience":"Collectors","claim":"Spot the bottle by its shoulder",
            "change":"Recognize the outline","mechanism":"Reveal",
            "support":[{"kind":"observation","photo":1,"text":"Rounded shoulder"}],
            "locks":["Keep the front"]},
            "direction":{"recommended":1,"reason":"Reuses the outline","concepts":[
                {"title":"A","premise":"Match the pair","element":"Cut","mechanism":"Comparison"},
                {"title":"B","premise":"Guess, then check","element":"Edge","mechanism":"Reveal"},
                {"title":"C","premise":"Follow the choice","element":"Hand","mechanism":"Decision"}]}});
        let parsed = storyboard(raw.clone(), Some(10)).unwrap();
        let saved = serde_json::to_value(parsed).unwrap();
        assert_eq!(saved["creativeBrief"], raw["creativeBrief"]);
        for field in [" comparison ", "Reveal", ""] {
            let mut bad = raw.clone();
            bad["direction"]["concepts"][2]["mechanism"] = json!(field);
            assert!(storyboard(bad, Some(10)).is_err());
        }
        let mut bad = raw.clone();
        bad["creativeBrief"]["mechanism"] = json!("Comparison");
        assert!(storyboard(bad, Some(10)).is_err());
        for field in ["goal", "source", "action"] {
            assert!(fact_choices(&mut json!({"field":field,"question":"Where?"})).is_ok());
        }
    }

    #[test]
    fn video_director_validates_distinct_concepts_and_recommendation() {
        let shot =
            json!({"duration":5,"sellingPoint":"glass","composition":"front","camera":"pan"});
        let plan = json!({"title":"Test","shots":[shot,shot],"direction":{
            "concepts":[
                {"title":"A","premise":"Dawn","element":"soft light"},
                {"title":"B","premise":"Summer","element":"a bright edge"},
                {"title":"C","premise":"Winter","element":"a white stage"}],
            "reason":"Works with one photo","recommended":0
        }});
        let mut a = plan.clone();
        a["direction"]["concepts"][2]["title"] = json!(" a ");
        let mut b = plan.clone();
        b["direction"]["concepts"][1]["premise"] = json!("Dawn");
        let mut c = plan.clone();
        c["direction"]["recommended"] = json!(3);
        let mut d = plan.clone();
        d["direction"]["concepts"].as_array_mut().unwrap().pop();
        let mut e = plan.clone();
        e["direction"]["approved"] = json!(true);
        for invalid in [a, b, c, d, e] {
            assert!(storyboard(invalid, Some(10)).is_err());
        }
        let mut valid = storyboard(plan, Some(10)).unwrap();
        let first = VideoDefaults {
            model: Some("one".into()),
            ..Default::default()
        };
        let second = VideoDefaults {
            model: Some("two".into()),
            ..Default::default()
        };
        let prior = [first.clone(), second.clone()];
        let mut changed = valid.clone();
        changed.shots[0].model = Some("alternate".into());
        assert!(carry_choices(&prior, &mut changed, "选第二个方案").is_err());
        carry_choices(&prior, &mut changed, "选择方案二，改用 alternate").unwrap();
        carry_choices(&prior, &mut valid, "选方案一").unwrap();
        assert_eq!(valid.shots[1].model.as_deref(), Some("two"));
        valid.apex = Some("ofox.ai".into());
        valid.input_ids = vec!["original".into()];
        let previous: Message = serde_json::from_value(json!({
            "id":id(),"role":"assistant","content":"Done","status":"completed","createdAt":0,
            "videoProject": valid
        }))
        .unwrap();
        for prompt in [
            "选方案二，帮我制作广告",
            "选第二个方案",
            "选 2",
            "用甲的开头配乙的结尾",
            "Choose B",
            "2番を採用",
            "Combine concept 1 with concept 2",
            "第1案の冒頭と第3案の照明を組み合わせて",
        ] {
            let next = turn_brief(prompt, Some(&previous), "ofox.ai").unwrap();
            assert_eq!(next.prior_inputs, vec!["original"]);
            assert_eq!(next.duration, Some(10));
            assert_eq!(next.previous_choices[1].model, second.model);
        }
        // An explicit new ad is still a valid brief. It must start with
        // no references, choices or facts from the old product.
        let fresh = turn_brief("选2，换一款香水做广告", Some(&previous), "ofox.ai").unwrap();
        assert!(fresh.selection.is_none() && fresh.prior_reply.is_none());
        assert!(fresh.prior_inputs.is_empty() && fresh.previous_choices.is_empty());
        assert!(fresh.prior_product.is_none() && fresh.previous_director.is_none());
        for text in [
            "把第三镜改成侧光",
            "选 4",
            "Choose A for another product",
            "不要选方案一",
            "选方案12",
            "Do not choose option 2",
            "只写脚本，选方案二",
            "翻译：选方向一",
            "“选择方案二”",
        ] {
            assert!(
                turn_brief(text, Some(&previous), "ofox.ai").is_none(),
                "{text}"
            );
        }
        valid.shots.push(valid.shots[0].clone());
        assert!(carry_choices(&[first, second], &mut valid, "选方案一").is_err());
    }

    #[test]
    fn video_project_registration_url_is_one_fact_not_a_duration_or_question() {
        let pending: Message = serde_json::from_value(json!({
            "id":id(),"role":"assistant","content":"报名链接？","status":"completed","createdAt":0,
            "videoFactRequest":{"apex":"ofox.ai","alternatives":false,"duration":15,"inputIds":[]}
        }))
        .unwrap();
        for text in [
            "https://example.com/register?course=sew",
            "https://example.com/register?utm_source=banner",
            "报名链接：https://example.com/single-shot?clip=30s",
            "报名入口：https://example.com/r?clip=30s&course=sew",
            "Registration link: https://example.com/r?course=sew",
            "申し込み先：https://example.com/r?course=sew",
            "来源：https://example.com/post?event=1",
            "Source: https://example.com/post?event=1",
            "出典：https://example.com/post?event=1",
            "Verified data: blue glass",
            "正面为玻璃，来源 https://example.com/post",
        ] {
            let followup = turn_brief(text, Some(&pending), "ofox.ai").unwrap();
            assert_eq!(followup.duration, Some(15));
            assert!(!followup.can_ask);
            assert!(turn_brief(text, Some(&pending), "ofox.io").is_none());
            assert!(turn_brief(text, None, "ofox.ai").is_none());
        }
        for text in [
            "报名链接是什么？",
            "Is the link https://example.com/r?course=sew",
            "https://example.com/r?course=sew 可以吗？",
            "https://example.com/r?course=sew，取消",
            "https://example.com/r?course=sew；先不做了",
            "https://example.com/r?course=sew。别做了",
            "https://example.com/r?course=sew,stop",
            "https://example.com/r?",
            "http://example.com/r",
            "https://localhost/r",
            "https://name@example.com/r",
            "javascript:alert(1)",
            "报名入口：data:text/plain,hello",
            "fake://example.com",
            "https:///example.com/r?course=sew",
            "https://example.com/r?course=sew?",
        ] {
            assert!(turn_brief(text, Some(&pending), "ofox.ai").is_none());
        }
    }

    #[test]
    fn video_director_facts_are_scoped_to_one_reply() {
        for prompt in [
            "制作广告，没想好方向",
            "Make a commercial with no creative direction",
            "広告を作って。方向性は未定",
        ] {
            assert!(brief(prompt).unwrap().alternatives);
        }
        for mut invalid in [
            json!({"field":"style","question":"Style?"}),
            json!({"field":"claim","question":"What? Why?"}),
            json!({"field":"product","question":"What?","approved":true}),
            json!({"field":"product","question":"What?","choices":{"model":"x","approved":true}}),
        ] {
            assert!(fact_choices(&mut invalid).is_err());
        }
        let mut previous:Message=serde_json::from_value(json!({
            "id":id(),"role":"assistant","content":"Which product?","status":"completed","createdAt":0,
            "videoFactRequest":{"apex":"ofox.ai","alternatives":true,"duration":20,"inputIds":["original"]}
        })).unwrap();
        let next = turn_brief("fragrance", Some(&previous), "ofox.ai").unwrap();
        assert!(!next.can_ask);
        assert_eq!(next.prior_inputs, vec!["original"]);
        assert_eq!(next.duration, Some(20));
        let reiterated =
            turn_brief("这款是香水，帮我制作广告", Some(&previous), "ofox.ai").unwrap();
        assert_eq!(reiterated.prior_inputs, vec!["original"]);
        let fresh = turn_brief("取消，另做一条耳机广告", Some(&previous), "ofox.ai").unwrap();
        assert!(fresh.prior_inputs.is_empty());
        for prompt in [
            "取消",
            "先写完整脚本",
            "只给三个选题",
            "为这个商品制作一张广告主图",
            "只做一个 5 秒推近镜头",
            "This is an example: \"Make an ad\"",
            "台本だけ書いて",
            "转动一下",
            "Change the subject",
            "やめて",
            "How is the weather?",
            "hi",
        ] {
            assert!(turn_brief(prompt, Some(&previous), "ofox.ai").is_none());
        }
        assert!(turn_brief("fragrance", Some(&previous), "ofox.io").is_none());
        previous.superseded = true;
        assert!(turn_brief("fragrance", Some(&previous), "ofox.ai").is_none());
    }

    #[test]
    fn video_project_deliverable_outweighs_words_that_describe_the_content() {
        for prompt in [
            "制作一条 15 秒的短视频，教新手如何给香水瓶构图",
            "给我拍一条如何给瓶子构图的教学片",
            "做一条发在抖音的品牌片，让人记住瓶肩",
            "做一条不带货的小剧情，结局由拿伞的人决定",
            "做一条讲课花絮，老师做示范，最终目的是引导观众报名",
            "请用‘如何构图’为题，制作一条知识短片",
            "Create a tutorial video on how to fold paper.",
            "Make an explainer video about light",
            "香水瓶の構図を教える15秒の解説動画を作って",
            "ブランドムービーを作成してください",
            "帮我把这份脚本拆成分镜",
            "把刚才的稿子转成分镜，15 秒，保留原旁白",
            "Turn the chosen script into a storyboard.",
            "この台本を絵コンテにして",
            "Storyboard this script",
        ] {
            assert!(brief(prompt).is_some(), "{prompt}");
        }
        for prompt in [
            "教我怎么做一条教学视频",
            "客户说“制作一条 15 秒广告”，帮我评价这个需求",
            "示例：制作广告",
            "制作广告，只要脚本",
            "给我制作一条短视频，先给三个选题",
            "帮我制作一条香水广告，暂时别拆镜",
            "做一条广告，只拍一个 5 秒的镜头",
            "做个广告，一镜到底",
            "写一份如何制作广告的教程",
            "Make an ad, just the script for now.",
            "Make a commercial in a single shot",
            "How do I make a tutorial video?",
            "Example: make an ad.",
            "広告を作って、まずは台本のみ",
            "香水の広告を作って。絵コンテは不要",
            "香水の広告を作ってほしくない",
        ] {
            assert!(brief(prompt).is_none(), "{prompt}");
        }
    }

    #[test]
    fn video_project_requests_distinguish_an_ad_from_an_animation_or_a_question() {
        for prompt in [
            "帮我把一张商品图做成 30 秒新品广告",
            "请用这一张商品图做一条 30 秒广告",
            "给我做个手机广告，时长30s，别拍背面",
            "帮我做一条 30 秒香水广告，请不要拍背面",
            "不要拍背面，给我做一条 30 秒广告",
            "Make a 30-second commercial for these headphones.",
            "この写真で30秒の香水の広告を作ってください",
        ] {
            assert_eq!(brief(prompt).and_then(|b| b.duration), Some(30), "{prompt}");
        }
        for prompt in [
            "制作广告",
            "我有一张商品照。帮我制作广告",
            "请为这款耳机生成产品宣传片",
            "制作一条宣传视频",
            "做一条产品宣传视频",
            "制作广告，不要生成视频，先给我分镜",
            "Create a product video",
            "Create an ad for a product, do not show the back.",
            "Create an ad, do not shoot the back.",
            "Do not shoot the back, make a product commercial.",
            "この商品のCMを作って",
        ] {
            assert!(brief(prompt).is_some(), "{prompt}");
        }
        for prompt in [
            "让耳机转动一下",
            "帮我生成一个视频",
            "如何制作广告",
            "帮我生成一张香水广告图",
            "为这个商品制作一张广告主图",
            "不要制作广告",
            "做一个广告单镜头",
            "请翻译“制作广告”",
            "翻译：请制作广告",
            "做个广告海报",
            "这张图做张宣传广告图",
            "Make a single shot of the bottle",
            "Do not make an ad",
            "How to make an ad?",
            "Create a static ad",
            "広告の作り方",
            "商品を回転させて",
            "幅30cmの箱を作って",
            "20cm の台を作成",
        ] {
            assert!(brief(prompt).is_none(), "{prompt}");
        }
        for prompt in [
            "给我做 15–30 秒的广告",
            "做一条 15 至 30 秒的广告",
            "Create a 15 to 30 second advertisement.",
        ] {
            assert_eq!(brief(prompt).unwrap().duration, None, "{prompt}");
        }
    }

    #[test]
    fn video_project_rejects_forged_ids_invalid_text_and_inconsistent_timing() {
        let shot =
            json!({"duration": 5,"sellingPoint":"shape","composition":"side","camera":"push"});
        let draft = json!({"title":"Launch","shots":[shot,shot]});
        assert!(storyboard(draft.clone(), Some(10)).is_ok());
        let mut forged = draft.clone();
        forged["chapter"] = json!(VideoChapter::first(Some(75)));
        assert!(storyboard(forged, None).is_err());
        let mut forged = draft.clone();
        forged["platforms"] = json!([]);
        assert!(storyboard(forged, None).is_err());
        let mut forged = draft.clone();
        forged["directorVersion"] = json!({"revision":10, "digest":"false"});
        assert!(storyboard(forged, None).is_err());
        assert!(storyboard(draft.clone(), Some(12)).is_err());
        for (key, value) in [
            ("id", json!(id())),
            ("duration", json!(0)),
            ("duration", json!(2.5)),
            ("composition", json!(" ")),
            ("sellingPoint", json!("x".repeat(241))),
            ("camera", json!(null)),
            ("approved", json!(true)),
        ] {
            let mut invalid = draft.clone();
            invalid["shots"][0][key] = value;
            assert!(storyboard(invalid, None).is_err(), "{key}");
        }
    }
}
