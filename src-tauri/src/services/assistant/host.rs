//! The assistant host: who may start a run, the one runtime process each run
//! owns, and the projection of the runtime's native history into
//! `session.json`. The application side (sign-in, the assistant key, the model
//! catalog, where files live, where events go) comes in through
//! [`Environment`], so the host runs the same against the app and in tests.
mod catalog_refresh;
pub mod local;
mod preparation;
use super::{
    catalog,
    documents::{
        create::EngineSandbox,
        engines::{engines_at, Engines},
        runner::RUN_TIMEOUT,
    },
    drops::DropSlot,
    process,
    projection::{
        add_usage, is_dangling, merge_native, record_attachment_outcome, save_projection,
        settle_interrupted, settle_run, AttachmentOutcome, ProjectionBuffer,
    },
    runtime_diagnostics,
    store::AssistantStore,
    title,
    types::*,
    web,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot, watch};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
/// Keeps the private download and its concurrency permit alive through publication.
pub type VideoFile = Box<dyn AsMut<std::fs::File> + Send>;
/// Whether a run may still get a key; the error is the code to report.
pub type Admit<'a> = dyn Fn() -> Result<(), String> + Send + Sync + 'a;

pub(super) const STATE: &str = "assistant_state_unavailable";
pub const SIGN_IN_REQUIRED: &str = "assistant_sign_in_required";
pub(super) const IDENTITY_CHANGED: &str = "assistant_identity_changed";
pub(super) const CANCELLED: &str = "assistant_cancelled";
const SESSION_BUSY: &str = "assistant_session_busy";
pub const KEY_REJECTED: &str = "assistant_key_rejected";
const INSUFFICIENT_BALANCE: &str = "assistant_insufficient_balance";
const RATE_LIMITED: &str = "assistant_rate_limited";
pub(super) const MODEL_UNAVAILABLE: &str = "assistant_model_unavailable";
/// Internal: the first attempt's key was refused before anything was shown
/// or billed, so the run may retry with a new key. Never published.
const RETRY_WITH_NEW_KEY: &str = "assistant_retry_with_new_key";
const NETWORK_ERROR: &str = "assistant_network_error";
const MODEL_REQUEST_FAILED: &str = "assistant_model_request_failed";
/// A web search may or may not have run (and been billed); the runtime ended
/// the run rather than repeat it.
const SEARCH_OUTCOME_UNKNOWN: &str = "assistant_search_outcome_unknown";
pub(super) const STDIO: &str = "assistant_runtime_stdio";
pub(super) const PROTOCOL: &str = "assistant_runtime_protocol";
const RUNTIME_UNAVAILABLE: &str = "assistant_runtime_unavailable";
const RUNTIME_EXITED: &str = "assistant_runtime_exited";
const RUN_DEADLINE: Duration = Duration::from_secs(900);
const PRESENTATION_RUN_DEADLINE: Duration = Duration::from_secs(60 * 60);
const PRESENTATION_MODEL_IDLE: Duration = Duration::from_secs(5 * 60);
/// How long a fetched model catalog is trusted.
const MODELS_TTL: Duration = Duration::from_secs(600);
/// How long a send does not ask again a catalog source whose read failed: a
/// hanging host would otherwise hold up every send. A lookup that misses asks
/// at once, and so do the page's reads ([`AssistantHost::page_models`]).
const FAILED_SOURCE_RETRY: Duration = Duration::from_secs(30);
/// How long a page read waits for a source that failed before while its last
/// copy can stand in: the page opens on the copy rather than wait out a
/// hanging host's whole fetch timeout.
const PAGE_RETRY_WITH_COPY: Duration = Duration::from_secs(4);
const FRAME_LIMIT: usize = 8 * 1024 * 1024;

/// The signed-in account (its [`super::store::owner_key`]) and the region a
/// run is bound to. A run keeps the identity it started with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub owner: String,
    pub apex: String,
}

/// What the host needs from the application.
pub trait Environment: Send + Sync + 'static {
    fn director_source(&self) -> Option<super::store::director_update::Source> {
        None
    }
    fn skill_database(&self) -> Result<Arc<crate::Database>, String> {
        Err("skill_service_unavailable".into())
    }
    fn skill_search<'a>(
        &'a self,
        query: &'a str,
    ) -> BoxFuture<'a, Result<Vec<super::skill_tools::Candidate>, String>> {
        Box::pin(super::skill_tools::search(query))
    }
    fn skill_prepare(
        &self,
        db: Arc<crate::Database>,
        candidate: super::skill_tools::Candidate,
    ) -> BoxFuture<
        '_,
        Result<crate::services::library::assistant_skill_transaction::Prepared, String>,
    > {
        Box::pin(super::skill_tools::prepare_install(db, candidate))
    }

    fn local_private_root(&self) -> PathBuf {
        self.config_dir()
    }
    fn skill_snapshot(&self) -> Result<crate::assistant_target::AssistantSkillSnapshot, String> {
        Ok(Default::default())
    }
    fn skill_read(
        &self,
        _proof: &crate::assistant_target::AssistantSkillProof,
        _access: crate::assistant_target::SkillAccess,
        _read: super::skills::SkillRead,
    ) -> Result<Value, String> {
        Err("not_available: skill service unavailable".into())
    }

    fn local_mutate<'a>(
        &'a self,
        _name: &'a str,
        _tool: crate::app_config::BindableTool,
        _model: Option<&'a str>,
        _operation: &'a str,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async { Err("assistant_local_unavailable".into()) })
    }
    fn local_restore(&self, journal: &mut super::tools::journal::Journal) -> Result<(), String> {
        journal.restore_files()
    }
    fn local_journal_key(&self) -> BoxFuture<'_, Result<zeroize::Zeroizing<[u8; 32]>, String>> {
        Box::pin(async { Err("assistant_key_storage_unavailable".into()) })
    }

    fn local_paths(&self) -> BoxFuture<'_, Result<super::tools::context::LocalPaths, String>> {
        Box::pin(async { Err("assistant_local_unavailable".into()) })
    }
    fn local_binding_status(
        &self,
        _tool: crate::app_config::BindableTool,
    ) -> BoxFuture<'_, Result<Value, String>> {
        Box::pin(async { Ok(json!({"status":"unknown"})) })
    }
    fn inspect_local_tool(&self, _tool: crate::app_config::BindableTool) -> BoxFuture<'_, Value> {
        Box::pin(async { json!({"installed":null}) })
    }
    /// Whether the tool's Ofox key is already stored locally. Rebinding without
    /// one issues a new account key, which no journal restore can undo.
    fn local_key_cached(&self, _tool: crate::app_config::BindableTool) -> bool {
        false
    }

    /// Blocking proxy-aware audio transport; tests inject a direct local client.
    fn audio_client(&self) -> Result<reqwest::Client, String> {
        crate::proxy::http_client::assistant_media_client()
    }
    /// The signed-in account and the current region; [`SIGN_IN_REQUIRED`]
    /// when nobody is signed in.
    fn identity(&self) -> BoxFuture<'_, Result<Identity, String>>;
    /// The assistant's own API key for `identity`'s account. `rejected` is a
    /// key the gateway has just refused: replace it, unless another run
    /// already did ([`KEY_REJECTED`] when it is too new to replace again).
    /// `admit` is asked again once the key lock is held, so a logout that
    /// revoked keys meanwhile gets no new one.
    fn api_key<'a>(
        &'a self,
        identity: &'a Identity,
        rejected: Option<&'a str>,
        admit: &'a Admit<'a>,
    ) -> BoxFuture<'a, Result<String, String>>;
    /// Whether a key for `identity` is ready, without minting one.
    fn key_ready<'a>(&'a self, identity: &'a Identity) -> BoxFuture<'a, bool>;
    /// The usable rows of one of `apex`'s model catalogs, every kind.
    fn models<'a>(
        &'a self,
        apex: &'a str,
        source: catalog::Source,
    ) -> BoxFuture<'a, Result<Vec<catalog::Model>, String>>;
    /// The LLM gateway base of `apex`.
    fn gateway_base(&self, apex: &str) -> Result<String, String>;
    /// A trusted host may grant its own loopback test transport. Application
    /// environments retain the debug-only policy; no runtime input grants it.
    fn allows_local_gateway(&self, base_url: &str) -> bool {
        local_gateway_allowed(base_url)
    }
    /// Keyless, model-specific provider pricing for a media quote.
    fn provider_prices<'a>(
        &'a self,
        apex: &'a str,
        model: &'a str,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(super::video_http::provider_prices(apex, model))
    }
    /// The host owns the unsigned asset transport. Integration tests can
    /// substitute a private fixture without allowing loopback download URLs.
    fn download_video<'a>(
        &'a self,
        store: AssistantStore,
        client: &'a reqwest::Client,
        url: &'a str,
        proxy: Option<RunProxy>,
        secrets: &'a [String],
    ) -> BoxFuture<'a, Result<VideoFile, String>> {
        Box::pin(async move {
            let file = super::download::get(store, url, proxy, client, secrets).await?;
            Ok(Box::new(file) as VideoFile)
        })
    }
    /// The folder that holds `assistant/`.
    fn config_dir(&self) -> PathBuf;
    /// The prepared runtime: `node/`, `runtime/src/main.mjs`, `manifest.json`.
    fn runtime_dir(&self) -> Result<PathBuf, String>;
    /// macOS's `sandbox-exec`, which keeps officecli from the network and
    /// from the user's files (see `documents::create`); `None` elsewhere.
    fn sandbox_exec(&self) -> Option<PathBuf> {
        cfg!(target_os = "macos").then(|| PathBuf::from("/usr/bin/sandbox-exec"))
    }
    /// Publish an `assistant:event`.
    fn emit(&self, event: Event);
    /// The proxy for model requests, as the app's other requests take it;
    /// `None` connects directly. Blocking: it may ask the OS.
    fn proxy(&self) -> Option<RunProxy> {
        None
    }
    /// The assistant key stored for `identity`'s account, read without
    /// minting or fetching one, so a backup or export can leave it out.
    /// `None` when there is none or it cannot be read.
    fn stored_key<'a>(&'a self, _identity: &'a Identity) -> BoxFuture<'a, Option<String>> {
        Box::pin(async { None })
    }
}

pub(super) struct Runtime {
    pub node: PathBuf,
    pub entry: PathBuf,
    pub version: Option<String>,
}

pub struct RunControl {
    pub(super) video_brief: Option<super::video_project::Brief>,
    pub(super) video_intent: super::video_project::Intent,
    pub(super) presentation_enabled: bool,
    pub(super) presentation_context: bool,
    pub(super) file_references: Vec<FileReference>,
    pub(super) presentation_source: Mutex<Option<super::presentation_edit::SourceDocument>>,
    pub(super) presentation: Mutex<super::presentation::State>,
    /// Frozen from the original user turn after branch resolution.
    pub(super) presentation_style_id: Option<String>,
    pub(super) mcp: Value,
    pub(super) mcp_generation: u64,
    pub(super) skill_tools: Mutex<super::skill_tools::State>,
    pub(super) skills: Mutex<super::skills::SkillRunState>,
    local_calls: local::Calls,
    /// The generation tools of a chat run; `None` for a model without tools.
    pub(super) media: Option<super::media_tools::host::MediaRun>,
    /// For a background job of a generation tool: its tool call.
    pub(super) artifact: Option<String>,
    /// The interface language (`zh`, `en` or `ja`) a chat run was sent in:
    /// the language its documents are set in.
    pub(super) ui_language: String,
    pub(super) local_enabled: bool,
    pub(super) local_task: Option<(super::tools::task::Task, PathBuf)>,
    /// Physical home captured when this run's local capability was admitted.
    pub(super) local_home: Option<PathBuf>,
    pub identity: Identity,
    pub session_id: String,
    pub run_id: String,
    pub operation_id: String,
    pub message_id: String,
    pub(super) compact_only: bool,
    pub(super) audio_only: bool,
    compacting: AtomicBool,
    pub(super) live_reply: Mutex<Option<String>>,
    pub(super) live_runs: Mutex<HashSet<String>>,
    live_input: Mutex<Option<mpsc::Sender<super::live::LiveCommand>>>,
    pub cancel: watch::Sender<bool>,
    pub deadline: tokio::time::Instant,
    initial_deadline: tokio::time::Instant,
    presentation_deadline: tokio::time::Instant,
    presentation_admitted: AtomicBool,
    /// The accepted Ofox credential, never selected from the scrub list.
    ofox_api_key: Mutex<String>,
    /// Every secret this run must redact, including Ofox keys and unrelated
    /// MCP credentials. This list is never an authentication source.
    secret: Mutex<Vec<String>>,
}

impl RunControl {
    pub fn new(identity: Identity, request: &SendRequest, secret: String) -> Self {
        let started = tokio::time::Instant::now();
        Self {
            video_brief: None,
            video_intent: super::video_project::Intent::Other,
            presentation_style_id: request.presentation_style_id.clone(),
            presentation_enabled: false,
            presentation_context: false,
            file_references: request.file_references.clone(),
            presentation_source: Mutex::new(None),
            presentation: Mutex::new(super::presentation::State::new(
                request
                    .presentation_visual_policy
                    .clone()
                    .unwrap_or_default(),
            )),
            mcp: Value::Null,
            mcp_generation: 0,
            local_calls: local::Calls::default(),
            skills: Mutex::new(Default::default()),
            skill_tools: Mutex::new(Default::default()),
            media: None,
            artifact: None,
            ui_language: "zh".into(),
            local_enabled: false,
            local_task: None,
            local_home: None,
            identity,
            session_id: request.session_id.clone(),
            run_id: request.run_id.clone(),
            operation_id: request.operation_id.clone(),
            message_id: id(),
            compact_only: false,
            audio_only: false,
            compacting: AtomicBool::new(false),
            live_reply: Mutex::new(None),
            live_runs: Mutex::new(HashSet::new()),
            live_input: Mutex::new(None),
            cancel: watch::channel(false).0,
            deadline: started + RUN_DEADLINE,
            initial_deadline: started + RUN_DEADLINE,
            presentation_deadline: started + PRESENTATION_RUN_DEADLINE,
            presentation_admitted: AtomicBool::new(false),
            ofox_api_key: Mutex::new(secret.clone()),
            secret: Mutex::new(vec![secret]),
        }
    }

    /// Only an accepted, persisted deck plan gets the longer overall budget.
    /// Local callbacks retain `deadline`; an explicitly shorter limit also
    /// constrains presentation work. Re-freezing never moves the absolute cap.
    pub(super) fn run_deadline(&self) -> tokio::time::Instant {
        if self.presentation_admitted.load(Ordering::SeqCst)
            && self.deadline >= self.initial_deadline
        {
            self.presentation_deadline
        } else {
            self.deadline
        }
    }

    pub(super) fn admit_presentation_deadline(&self) -> Result<(), String> {
        if self.cancelled() {
            return Err(CANCELLED.into());
        }
        if tokio::time::Instant::now() >= self.run_deadline() {
            return Err(RUN_TIMEOUT.into());
        }
        self.presentation_admitted.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn model_wait_deadline(&self, progress: tokio::time::Instant) -> tokio::time::Instant {
        let end = self.run_deadline();
        if self.presentation_admitted.load(Ordering::SeqCst) {
            end.min(progress + PRESENTATION_MODEL_IDLE)
        } else {
            end
        }
    }

    pub(super) fn reply_id(&self) -> String {
        self.live_reply
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_else(|| self.message_id.clone())
    }

    pub(super) fn owns_native_run(&self, run_id: &str) -> bool {
        run_id == self.run_id
            || self
                .live_runs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(run_id)
    }

    pub(super) fn secrets(&self) -> Vec<String> {
        self.secret
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn ofox_key(&self) -> Result<String, String> {
        let key = self
            .ofox_api_key
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if key.trim().is_empty() {
            return Err("assistant_key_rejected".into());
        }
        Ok(key.clone())
    }

    /// Called only after the Host accepts a key for this run's identity and
    /// authority generation. Unrelated secrets use add_secret instead.
    pub(super) fn set_ofox_key(&self, key: &str) -> Result<(), String> {
        if key.trim().is_empty() {
            return Err("assistant_key_rejected".into());
        }
        self.add_secret(key);
        *self
            .ofox_api_key
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = key.to_owned();
        Ok(())
    }

    pub(super) fn add_secret(&self, key: &str) {
        self.secret
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(key.to_owned());
    }

    pub(super) fn cancelled(&self) -> bool {
        *self.cancel.borrow()
    }
}

/// Whether new runs may start. A logout closes admission until the next
/// sign-in; shutdown closes it for good.
#[derive(Default)]
struct Admission {
    logouts: HashSet<u64>,
    needs_sign_in: bool,
    shutting_down: bool,
}

pub struct AssistantHost {
    pub(super) env: Arc<dyn Environment>,
    /// Bumped by every revocation (logout, shutdown, identity or region
    /// change). A request that saw an older value must not write.
    generation: AtomicU64,
    admission: Mutex<Admission>,
    tasks: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
    native_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    recovered: Mutex<HashSet<String>>,
    /// The live run of each session, by session id.
    runs: Mutex<HashMap<String, Arc<RunControl>>>,
    /// Sessions whose native history a host operation other than a run is
    /// changing (a version switch), by session id. See [`Navigation`].
    navigating: Arc<Mutex<HashSet<String>>>,
    /// Each catalog source of each apex, as last read.
    models: Mutex<HashMap<(String, catalog::Source), CachedSource>>,
    pub(super) catalog_revision: Arc<AtomicU64>,
    catalog_pending: Arc<Mutex<HashSet<String>>>,
    catalog_locks: CatalogLocks,
    /// The files last dropped on the window, waiting for the renderer's
    /// token (see [`super::drops`]).
    pub(super) drops: Mutex<DropSlot>,
    pub(super) audio_inputs: Mutex<super::audio_input::Slot>,
    pub(super) audio_importing: tokio::sync::Mutex<()>,
    pub(super) video_quotes: Mutex<HashMap<String, super::video_host::StoredQuote>>,
    pub(super) video_cut_job: Mutex<Option<super::video_cut::Job>>,
    pub(super) video_admission: tokio::sync::Mutex<()>,
    pub(super) video_polling: Arc<Mutex<HashSet<String>>>,
    pub(super) video_revocation: watch::Sender<u64>,
    /// Every assistant key this process handed to a run: a draft or a title
    /// loses exactly these.
    keys: Mutex<Vec<String>>,
    local_states: Mutex<HashMap<String, local::LocalState>>,
    pub(super) local_approvals: super::tools::approval::Broker,
    /// Background work at it (see [`Self::track`]), such as a title.
    background: Arc<AtomicU64>,
    /// When shutdown aborts what is still at work, once it began.
    shutdown_deadline: Mutex<Option<tokio::time::Instant>>,
    /// The bundled document engines; found once, as they never change while
    /// the app runs.
    engines: OnceLock<Engines>,
    /// Optional document isolation is warmed outside opening chat and ordinary
    /// text turns: 0 = idle/retryable, 1 = pending, 2 = successfully prepared.
    document_preparation: AtomicU64,
    document_preparation_finished: tokio::sync::Notify,
    preparation_sends: preparation::PendingPreparations,
    #[cfg(test)]
    document_preparation_barrier:
        Mutex<Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>>,
    /// The `sandbox-exec` officecli runs under, once a probe showed it works
    /// there (see `documents::create`).
    pub(super) office_sandbox: EngineSandbox,
    /// The same for Typst.
    pub(super) typst_sandbox: EngineSandbox,
    /// The same for the Python engine, which without it does not run at all.
    pub(super) python_sandbox: EngineSandbox,
    /// Whether the Python engine failed before running the code (its runner
    /// exited 2: the assets, Pyodide or a package did not load): it is off
    /// until the app restarts.
    pub(super) python_broken: AtomicBool,
    /// Python decks take turns, whichever reply makes them: each run of
    /// the engine is a process of several hundred MB.
    pub(super) python_turn: tokio::sync::Mutex<()>,
}

/// How a catalog read uses what each source last returned.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CatalogRead {
    /// A send: rows younger than [`MODELS_TTL`] stand, and a source that
    /// failed is not asked again within [`FAILED_SOURCE_RETRY`].
    Send,
    /// The page: as a send, except that a failed source is asked again at
    /// once (see [`PAGE_RETRY_WITH_COPY`]).
    Page,
    /// A lookup that missed: every source is asked.
    Fresh,
}

/// What the host knows of one catalog source.
#[derive(Clone, Default)]
struct CachedSource {
    /// The rows last read, and when.
    rows: Option<(std::time::Instant, Vec<catalog::Model>)>,
    /// When a read last failed since then, and its error.
    failed: Option<(std::time::Instant, String)>,
}

type CatalogLocks = Mutex<HashMap<(String, catalog::Source), Arc<tokio::sync::Mutex<()>>>>;
pub(super) struct CatalogSnapshot {
    pub catalog: catalog::Catalog,
    pub error: Option<String>,
    pub revision: u64,
    pub refreshing: bool,
    pub failed: Vec<catalog::Source>,
}
impl CachedSource {
    fn reuse(&self, read: CatalogRead) -> Option<Result<Vec<catalog::Model>, String>> {
        if read == CatalogRead::Fresh {
            return None;
        }
        if let Some((failed, error)) = &self.failed {
            return if read == CatalogRead::Send && failed.elapsed() < FAILED_SOURCE_RETRY {
                Some(
                    self.rows
                        .as_ref()
                        .map(|(_, rows)| rows.clone())
                        .ok_or_else(|| error.clone()),
                )
            } else {
                None
            };
        }
        self.rows
            .as_ref()
            .filter(|(at, _)| at.elapsed() < MODELS_TTL)
            .map(|(_, rows)| Ok(rows.clone()))
    }
}

/// A session held by [`AssistantHost::begin_navigation`] until this drops.
pub(super) struct Navigation {
    sessions: Arc<Mutex<HashSet<String>>>,
    sid: String,
}

impl Drop for Navigation {
    fn drop(&mut self) {
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.sid);
    }
}

pub(super) fn session_key(owner: &str, sid: &str) -> String {
    format!("{owner}:{sid}")
}

/// Run store IO (blocking file IO under blocking locks) or a keychain read
/// off the async workers.
pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| STATE.to_string())?
}

/// `text` without any of `secrets`, the exact keys runs were given.
/// Conversation content (prompts, replies, drafts, titles, events) is
/// otherwise kept byte for byte: code, config samples and "password:"
/// prompts are the user's own words.
pub fn scrub_secrets(text: &str, secrets: &[String]) -> String {
    let mut text = text.to_owned();
    for secret in secrets.iter().filter(|s| s.len() >= 8) {
        if text.contains(secret.as_str()) {
            text = text.replace(secret.as_str(), crate::redact::REDACTED);
        }
    }
    text
}

/// [`scrub_secrets`] on every string of `value`.
pub fn scrub_secrets_in(value: &mut Value, secrets: &[String]) {
    match value {
        Value::String(text) => *text = scrub_secrets(text, secrets),
        Value::Array(items) => {
            for item in items {
                scrub_secrets_in(item, secrets);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                scrub_secrets_in(item, secrets);
            }
        }
        _ => {}
    }
}

/// Provider or runtime error text, a diagnostic: the keys, then anything that
/// looks like a credential. Never conversation content.
pub fn scrub_detail(text: &str, secrets: &[String]) -> String {
    crate::redact::scrub(&scrub_secrets(text, secrets)).into_owned()
}

/// The runtime may talk to a plain `http://localhost:<port>` gateway (the
/// `OFOX_USE_LOCAL` dev gateway, a test's mock) only in debug builds. A
/// release application's default environment sends `allowLocalGateway: false`.
pub(super) fn local_gateway_allowed(base_url: &str) -> bool {
    cfg!(debug_assertions) && is_local_gateway(base_url)
}

fn is_local_gateway(base_url: &str) -> bool {
    let Some(port) = base_url.strip_prefix("http://localhost:") else {
        return false;
    };
    !port.is_empty()
        && port.len() <= 5
        && !port.starts_with('0')
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u32>().is_ok_and(|p| p <= 65_535)
}

/// The HTTP status at the head of the runtime's error text, in the forms the
/// Pi SDK gives for each protocol: `401: …` / `401 status code (no body)`
/// (Chat Completions), `401 {…}` (Anthropic Messages), `… API error (401): …`
/// (Responses). Used when the runtime gave no `errorStatus`.
fn leading_status(message: &str) -> Option<u16> {
    let message = message.trim_start();
    let digits: String = message.chars().take_while(char::is_ascii_digit).collect();
    if digits.len() == 3 {
        return digits.parse().ok();
    }
    let (head, _) = message.split_once(':')?;
    let code = head.strip_suffix(')')?.rsplit_once("API error (")?.1;
    (code.len() == 3).then(|| code.parse().ok()).flatten()
}

/// Ofox's own error type for an empty balance, whatever the status.
fn is_ofox_balance_error(message: &str) -> bool {
    message
        .to_ascii_lowercase()
        .contains("insufficient_credits")
}

/// Generic balance wording; only trusted on a 403, never on a 429 or 5xx
/// where it can be an upstream provider's quota.
fn mentions_balance(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
        "insufficient credits",
        "insufficient_balance",
        "insufficient balance",
        "insufficient_quota",
    ]
    .iter()
    .any(|marker| message.contains(marker))
}

fn is_network_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "fetch failed",
        "connection error",
        "timed out",
        "econnrefused",
        "econnreset",
        "etimedout",
        "enotfound",
        "eai_again",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

/// The codes that stop a turn before its request (assistant-runtime README,
/// "Outcome events": every outcome whose run does not continue).
const BLOCKING_INPUT_CODES: [&str; 5] = [
    "assistant_attachment_unreadable",
    "assistant_attachment_not_found",
    "assistant_attachment_unsupported",
    "assistant_attachment_too_large",
    "assistant_vision_model_required",
];

/// The code at the head of `detail`, the runtime's `<code>: <message>`, when
/// it is one of `codes`.
fn leading_code<'a>(detail: &'a str, codes: &[&str]) -> Option<&'a str> {
    let end = detail
        .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
        .unwrap_or(detail.len());
    let (code, rest) = detail.split_at(end);
    ((rest.is_empty() || rest.starts_with(':')) && codes.contains(&code)).then_some(code)
}

/// The code a turn's attachments stopped it with before its request.
fn blocked_input_code(detail: &str) -> Option<&str> {
    leading_code(detail, &BLOCKING_INPUT_CODES)
}

/// A failed model request as a stable code. The runtime reports the HTTP
/// status (`errorStatus`) or that no answer came (`errorKind`: `not_sent` when
/// the request never left the machine, `network` when it was sent); older or
/// unforeseen forms fall back to the text, for the code only. A turn its
/// attachments blocked (never sent) keeps their code. The cost is a known
/// zero only for a request refused with a 4xx or never sent, and only when
/// the attempt had not already shown text or counted tokens. A run a web
/// search with an unknown outcome ended (the runtime's
/// `search_outcome_unknown: …`) may have been billed whatever else it says.
fn provider_failure(result: &Value, detail: String, progressed: bool) -> Failure {
    if let Some(code) = leading_code(
        &detail,
        &[
            "assistant_empty_response",
            "assistant_repeat_limit",
            "assistant_duration_limit",
            "assistant_cost_limit",
            "assistant_cost_unavailable",
            "assistant_verification_required",
            "assistant_tool_limit",
            "assistant_command_outcome_unknown",
            "assistant_mutation_outcome_unknown",
        ],
    ) {
        return Failure {
            code: code.into(),
            detail: None,
            unbilled: !progressed && result["errorKind"] == "not_sent",
            native: None,
        };
    }
    if leading_code(&detail, &["search_outcome_unknown"]).is_some() {
        return Failure {
            code: SEARCH_OUTCOME_UNKNOWN.into(),
            detail: Some(detail),
            unbilled: false,
            native: None,
        };
    }
    let status = result["errorStatus"]
        .as_u64()
        .and_then(|s| u16::try_from(s).ok())
        .or_else(|| leading_status(&detail));
    let kind = &result["errorKind"];
    let not_sent = kind == "not_sent";
    let network = kind == "network"
        || (not_sent && result["errorCode"].is_string())
        || (status.is_none() && kind.is_null() && is_network_error(&detail));
    let blocked = not_sent
        .then(|| blocked_input_code(&detail))
        .flatten()
        .map(str::to_owned);
    let code = blocked.unwrap_or_else(|| {
        match status {
            Some(401) => KEY_REJECTED,
            Some(402) => INSUFFICIENT_BALANCE,
            Some(404) => MODEL_UNAVAILABLE,
            Some(429) => RATE_LIMITED,
            Some(403) if mentions_balance(&detail) => INSUFFICIENT_BALANCE,
            _ if is_ofox_balance_error(&detail) => INSUFFICIENT_BALANCE,
            _ if network => NETWORK_ERROR,
            _ => MODEL_REQUEST_FAILED,
        }
        .to_owned()
    });
    Failure {
        code,
        detail: Some(detail),
        unbilled: !progressed && (matches!(status, Some(400..=499)) || not_sent),
        native: None,
    }
}

pub(super) fn runtime_at(base: &Path) -> Result<Runtime, String> {
    let node = base
        .join("node")
        .join(if cfg!(windows) { "node.exe" } else { "node" });
    let entry = base.join("runtime").join("src").join("main.mjs");
    if !node.is_file() || !entry.is_file() {
        return Err(RUNTIME_UNAVAILABLE.into());
    }
    let version = std::fs::read(base.join("manifest.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|manifest| manifest["sdkVersion"].as_str().map(str::to_owned));
    Ok(Runtime {
        node,
        entry,
        version,
    })
}

pub(super) fn runtime_command(runtime: &Runtime) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(&runtime.node);
    command.arg("--max-old-space-size=512");
    #[cfg(windows)]
    if matches!(
        runtime.entry.components().next(),
        Some(std::path::Component::Prefix(prefix)) if prefix.kind().is_verbatim()
    ) {
        // Tauri already canonicalizes the installed executable directory.
        // Node 22's main-script realpath fails on that verbatim Windows path.
        command.arg("--preserve-symlinks-main");
    }
    command.arg(&runtime.entry);
    process::clean_environment(&mut command);
    command
}

async fn save_runtime_diagnostic(path: PathBuf, mut report: Value) {
    report["recordedAt"] = json!(chrono::Utc::now().to_rfc3339());
    let result = blocking(move || {
        let bytes = serde_json::to_vec_pretty(&report).map_err(|_| STATE.to_string())?;
        crate::config::atomic_write_with(
            &path,
            &bytes,
            crate::config::AtomicOpts { mode: Some(0o600) },
        )
        .map_err(|_| STATE.to_string())
    })
    .await;
    if result.is_err() {
        log::warn!("[Assistant] could not write runtime diagnostic");
    }
}

/// How a run ended when it did not fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Finish {
    Completed,
    Stopped,
}

/// A failed run: a stable `assistant_*` code, and for provider failures the
/// scrubbed provider text.
#[derive(Debug)]
pub(super) struct Failure {
    pub(super) code: String,
    pub(super) detail: Option<String>,
    /// The request cost nothing: the session's cost stays known.
    pub(super) unbilled: bool,
    /// For [`RETRY_WITH_NEW_KEY`]: the refused attempt's native entries, kept
    /// if the retry does not start.
    pub(super) native: Option<Value>,
}

impl Failure {
    /// A failure before anything was sent: it cost nothing.
    pub(super) fn unsent(code: String) -> Self {
        Self {
            unbilled: true,
            ..code.into()
        }
    }
}

impl From<String> for Failure {
    fn from(code: String) -> Self {
        Self {
            code,
            detail: None,
            unbilled: false,
            native: None,
        }
    }
}

impl From<&str> for Failure {
    fn from(code: &str) -> Self {
        code.to_string().into()
    }
}

/// What one runtime attempt has done so far.
#[derive(Default)]
struct Attempt {
    projection: ProjectionBuffer,
    model_progress: Option<tokio::time::Instant>,
    model_progress_bytes: u64,
    /// Text reached the user or a request counted tokens: a refused key is
    /// then not retried, so nothing shown or billed is replayed.
    progressed: bool,
    /// The runtime answered the run request; there is nothing left to stop.
    answered: bool,
    /// The run request reached the runtime: before that nothing was billed.
    sent: bool,
}

/// Whether a runtime usage report counts any tokens.
fn counts_tokens(data: &Value) -> bool {
    let usage = data.get("usage").unwrap_or(data);
    ["input", "output", "cacheRead", "cacheWrite", "totalTokens"]
        .iter()
        .any(|key| usage[*key].as_u64().unwrap_or(0) > 0)
}

impl AssistantHost {
    pub fn new(env: Arc<dyn Environment>) -> Arc<Self> {
        Arc::new(Self {
            env,
            generation: AtomicU64::new(0),
            admission: Mutex::default(),
            tasks: Mutex::default(),
            native_locks: Mutex::default(),
            navigating: Arc::default(),
            recovered: Mutex::default(),
            runs: Mutex::default(),
            models: Mutex::default(),
            catalog_revision: Arc::new(AtomicU64::new(0)),
            catalog_pending: Arc::default(),
            catalog_locks: Mutex::default(),
            drops: Mutex::default(),
            audio_inputs: Mutex::default(),
            audio_importing: tokio::sync::Mutex::new(()),
            video_quotes: Mutex::default(),
            video_cut_job: Mutex::default(),
            video_admission: tokio::sync::Mutex::new(()),
            video_polling: Arc::default(),
            video_revocation: watch::channel(0).0,
            keys: Mutex::default(),
            local_states: Mutex::default(),
            local_approvals: super::tools::approval::Broker::default(),
            background: Arc::default(),
            shutdown_deadline: Mutex::default(),
            engines: OnceLock::new(),
            document_preparation: AtomicU64::new(0),
            document_preparation_finished: tokio::sync::Notify::new(),
            preparation_sends: preparation::PendingPreparations::default(),
            #[cfg(test)]
            document_preparation_barrier: Mutex::default(),
            office_sandbox: EngineSandbox::default(),
            typst_sandbox: EngineSandbox::default(),
            python_sandbox: EngineSandbox::default(),
            python_broken: AtomicBool::new(false),
            python_turn: tokio::sync::Mutex::new(()),
        })
    }

    /// Remember a key handed to a run, so drafts and titles lose it too.
    pub(super) fn remember_key(&self, key: &str) {
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        if !keys.iter().any(|known| known == key) {
            keys.push(key.to_owned());
        }
    }

    /// Every key this process handed to a run.
    pub(super) fn known_keys(&self) -> Vec<String> {
        self.keys
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Whether a run of `owner`'s conversations is live in this process.
    pub(super) fn has_live_run(&self, owner: &str) -> bool {
        self.runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .any(|run| run.identity.owner == owner)
    }

    pub(super) fn store(&self, owner: &str) -> Result<AssistantStore, String> {
        AssistantStore::for_owner(&self.env.config_dir(), owner)
    }

    pub(super) async fn identity(&self) -> Result<Identity, String> {
        self.env.identity().await
    }

    /// Fails unless the account, region and authority generation a request
    /// started with are still current.
    pub(super) async fn ensure_current(
        &self,
        identity: &Identity,
        generation: u64,
    ) -> Result<(), String> {
        if self.generation() != generation || self.identity().await? != *identity {
            return Err(IDENTITY_CHANGED.into());
        }
        Ok(())
    }

    /// `apex`'s model catalog, both sources merged, as a send reads it. Each
    /// source is fetched again after [`MODELS_TTL`]; when that fetch fails,
    /// its last copy is better than none, and a source with no copy is named
    /// in `partial`. A failed source is asked again after
    /// [`FAILED_SOURCE_RETRY`]; the page's reads bypass that pause
    /// ([`Self::page_models`]).
    pub(super) async fn models(&self, apex: &str) -> Result<catalog::Catalog, String> {
        self.catalog(apex, CatalogRead::Send).await
    }

    /// [`Self::models`] for a read the user starts (opening the page, Retry,
    /// a refresh): a source that failed is asked again at once, and waited
    /// for only [`PAGE_RETRY_WITH_COPY`] while its last copy can stand in.
    pub(super) async fn page_models(&self, apex: &str) -> Result<catalog::Catalog, String> {
        self.catalog(apex, CatalogRead::Page).await
    }

    async fn catalog(&self, apex: &str, read: CatalogRead) -> Result<catalog::Catalog, String> {
        let (v1, anthropic) = tokio::join!(
            self.catalog_source(apex, catalog::Source::V1, read),
            self.catalog_source(apex, catalog::Source::Anthropic, read),
        );
        catalog::merge(v1, anthropic)
    }

    async fn catalog_source(
        &self,
        apex: &str,
        source: catalog::Source,
        read: CatalogRead,
    ) -> Result<Vec<catalog::Model>, String> {
        let begun = std::time::Instant::now();
        let key = (apex.to_owned(), source);
        let cached = self
            .models
            .lock()
            .map_err(|_| STATE)?
            .get(&key)
            .cloned()
            .unwrap_or_default();
        if let Some(result) = cached.reuse(read) {
            return result;
        }
        let lock = self
            .catalog_locks
            .lock()
            .map_err(|_| STATE)?
            .entry(key.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone();
        let _source = match (read, cached.failed.as_ref(), cached.rows.as_ref()) {
            (CatalogRead::Page, Some(_), Some((_, rows))) => {
                match tokio::time::timeout(PAGE_RETRY_WITH_COPY, lock.lock_owned()).await {
                    Ok(guard) => guard,
                    Err(_) => return Ok(rows.clone()),
                }
            }
            _ => lock.lock_owned().await,
        };
        let cached = self
            .models
            .lock()
            .map_err(|_| STATE)?
            .get(&key)
            .cloned()
            .unwrap_or_default();
        if let Some(result) = cached.reuse(read) {
            return result;
        }
        if read == CatalogRead::Fresh {
            if let Some((at, rows)) = &cached.rows {
                if *at >= begun {
                    return Ok(rows.clone());
                }
            }
        }
        let fetch = self.env.models(apex, source);
        let copy_stands_in = cached.failed.is_some() && cached.rows.is_some();
        let fetched = if read == CatalogRead::Page && copy_stands_in {
            tokio::time::timeout(PAGE_RETRY_WITH_COPY, fetch)
                .await
                .unwrap_or_else(|_| Err("assistant_catalog_unavailable".into()))
        } else {
            fetch.await
        };
        let now = std::time::Instant::now();
        let mut cache = self.models.lock().map_err(|_| STATE)?;
        let entry = cache.entry(key).or_default();
        self.catalog_revision.fetch_add(1, Ordering::SeqCst);
        match fetched {
            Ok(models) => {
                *entry = CachedSource {
                    rows: Some((now, models.clone())),
                    failed: None,
                };
                Ok(models)
            }
            Err(error) => {
                entry.failed = Some((now, error.clone()));
                entry.rows.clone().map(|(_, models)| models).ok_or(error)
            }
        }
    }

    /// One conversation model of `apex`'s catalog; a model the cached catalog
    /// lacks is looked up once more in a fresh one.
    pub(super) async fn model(&self, apex: &str, id: &str) -> Result<catalog::Model, String> {
        if let Some(model) = self.models(apex).await?.conversation_model(id) {
            return Ok(model);
        }
        self.catalog(apex, CatalogRead::Fresh)
            .await?
            .conversation_model(id)
            .ok_or_else(|| MODEL_UNAVAILABLE.into())
    }

    fn forget_models(&self, apex: &str) {
        if let Ok(mut models) = self.models.lock() {
            models.retain(|(cached, _), _| cached != apex);
            self.catalog_revision.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Admission for a key fetch: open, and no revocation since `generation`.
    pub(super) fn admit(&self, generation: u64) -> Result<(), String> {
        self.ensure_accepting_runs()?;
        if self.generation() != generation {
            return Err(IDENTITY_CHANGED.into());
        }
        Ok(())
    }

    pub(super) fn runtime(&self) -> Result<Runtime, String> {
        runtime_at(&self.env.runtime_dir()?)
    }

    /// Where the bundled document engines are. Without a runtime folder
    /// there are none, and that is not remembered.
    pub(super) fn engines(&self) -> Engines {
        if let Some(engines) = self.engines.get() {
            return engines.clone();
        }
        match self.env.runtime_dir() {
            Ok(base) => self.engines.get_or_init(|| engines_at(&base)).clone(),
            Err(_) => Engines::default(),
        }
    }

    /// Whether complete Python and officecli engines have working isolation.
    /// macOS can offer Python before its first sandbox-exec engine probe;
    /// Windows requires a functional proof of the current runtime digest first.
    /// A failed sandbox probe or a runner that could not start the code (see
    /// [`Self::python_broken`]) turns it off before another Python call.
    pub(super) fn python_offered(&self) -> bool {
        let engines = self.engines();
        #[cfg(windows)]
        let isolation =
            self.env.runtime_dir().ok().is_some_and(|root| {
                super::documents::runner::windows_document_engine_proven(&root)
            });
        #[cfg(not(windows))]
        let isolation = self.env.sandbox_exec().is_some_and(|path| path.is_file());
        engines.python.is_some()
            && engines.officecli.is_some()
            && isolation
            && !self.office_sandbox.failed()
            && !self.python_sandbox.failed()
            && !self.python_broken.load(Ordering::Relaxed)
    }

    pub(crate) fn start_document_preparation(self: &Arc<Self>) {
        if self.ensure_accepting_runs().is_err()
            || self.document_preparation.load(Ordering::SeqCst) != 0
        {
            return;
        }
        let engines = self.engines();
        let needed = cfg!(windows) && engines.python.is_some() && engines.officecli.is_some();
        #[cfg(test)]
        let needed = needed || self.document_preparation_barrier.lock().unwrap().is_some();
        if !needed
            || self
                .document_preparation
                .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return;
        }
        let host = self.clone();
        self.track(
            format!("document-preparation-{}", super::types::id()),
            async move {
                host.prepare_document_engines().await;
                let state = if host.office_sandbox.failed() || host.python_sandbox.failed() {
                    0
                } else {
                    2
                };
                host.document_preparation.store(state, Ordering::SeqCst);
                host.document_preparation_finished.notify_waiters();
                // The runtime is machine-local. Publish only for the authority
                // current when preparation ends, never the account that began it.
                if let Ok(identity) = host.identity().await {
                    let generation = host.generation();
                    let _ = host.publish_runtime(&identity, generation).await;
                }
            },
        );
    }

    fn start_needed_document_preparation(self: &Arc<Self>) {
        // A completed preparation can lose its native proof during a later
        // cleanup/recheck. Explicit document work may reprove it, while an
        // actual runner failure remains disabled for this process.
        if !self.python_broken.load(Ordering::Relaxed) && !self.python_offered() {
            let _ = self.document_preparation.compare_exchange(
                2,
                0,
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
        }
        self.start_document_preparation();
    }

    /// Explicit document work shares the background proof; ordinary chat does
    /// not wait. A failed proof is retried by a later operation, never a loop.
    pub(super) async fn wait_document_preparation(self: &Arc<Self>) {
        self.start_needed_document_preparation();
        self.await_document_preparation().await;
    }

    async fn await_document_preparation(&self) {
        loop {
            let finished = self.document_preparation_finished.notified();
            if self.document_preparation.load(Ordering::SeqCst) != 1 {
                return;
            }
            finished.await;
        }
    }

    /// Windows advertises model-code execution only after real functional and
    /// negative probes on the current complete runtime digest. The launcher
    /// independently rechecks that proof before each process creation.
    pub(super) async fn prepare_document_engines(&self) {
        #[cfg(test)]
        {
            let barrier = self.document_preparation_barrier.lock().unwrap().clone();
            if let Some((entered, release)) = barrier {
                entered.notify_one();
                release.notified().await;
                #[cfg(windows)]
                return;
            }
        }
        #[cfg(windows)]
        {
            let engines = self.engines();
            if engines.python.is_none() || engines.officecli.is_none() {
                return;
            }
            let ready = match self.env.runtime_dir() {
                Ok(root) => super::documents::runner::ensure_windows_document_engine_ready(&root)
                    .await
                    .is_ok(),
                Err(_) => false,
            };
            self.office_sandbox.record_windows_probe(ready);
            self.python_sandbox.record_windows_probe(ready);
        }
    }

    /// The lock over one conversation's native history (see [`session_key`]):
    /// its runs, its recovery and its titles take turns.
    pub(super) fn native_lock(&self, key: &str) -> Result<Arc<tokio::sync::Mutex<()>>, String> {
        Ok(self
            .native_locks
            .lock()
            .map_err(|_| STATE)?
            .entry(key.into())
            .or_default()
            .clone())
    }

    // ── recovery ─────────────────────────────────────────────────────────

    fn history_is_live(&self, owner: &str, sid: &str) -> Result<bool, String> {
        if self
            .recovered
            .lock()
            .map_err(|_| STATE)?
            .contains(&session_key(owner, sid))
        {
            return Ok(true);
        }
        Ok(self
            .runs
            .lock()
            .map_err(|_| STATE)?
            .get(sid)
            .is_some_and(|r| r.identity.owner == owner))
    }

    /// The session's native lock, unless its history is live (a run owns it)
    /// or already recovered. Never waits for a running turn.
    async fn acquire_recovery_lock(
        &self,
        owner: &str,
        sid: &str,
    ) -> Result<Option<tokio::sync::OwnedMutexGuard<()>>, String> {
        if self.history_is_live(owner, sid)? {
            return Ok(None);
        }
        let guard = self
            .native_lock(&session_key(owner, sid))?
            .lock_owned()
            .await;
        if self.history_is_live(owner, sid)? {
            return Ok(None);
        }
        Ok(Some(guard))
    }

    /// Settle a run the previous app process left behind: take the reply from
    /// the runtime's native history, mark the run interrupted and its usage
    /// incomplete. Once per session and process; a no-op while a run is live.
    pub async fn recover(&self, identity: &Identity, sid: &str) -> Result<(), String> {
        validate_id(sid)?;
        let key = session_key(&identity.owner, sid);
        let Some(_guard) = self.acquire_recovery_lock(&identity.owner, sid).await? else {
            return Ok(());
        };
        let (record, native) = blocking({
            let store = self.store(&identity.owner)?;
            let sid = sid.to_owned();
            move || Ok((store.load_record(&sid)?, store.native_history_path(&sid)?))
        })
        .await?;
        if is_dangling(&record) {
            let store = self.store(&identity.owner)?;
            let entries = match self.runtime() {
                Ok(runtime) if native.is_file() => Some(load_native(&runtime, &native).await?),
                _ => None,
            };
            if self.identity().await? != *identity {
                return Err(IDENTITY_CHANGED.into());
            }
            let sid = sid.to_owned();
            blocking(move || {
                store.mutate(&sid, |record| settle_interrupted(record, entries.as_ref()))
            })
            .await?;
        }
        self.recovered.lock().map_err(|_| STATE)?.insert(key);
        Ok(())
    }

    /// At startup: recover every session of the signed-in account that a
    /// previous process left running.
    pub async fn recover_all(self: &Arc<Self>) {
        let Ok(identity) = self.identity().await else {
            return;
        };
        let listed = match self.store(&identity.owner) {
            Ok(store) => {
                blocking(move || {
                    if let Err(error) = store.cleanup_downloads() {
                        log::warn!("[Assistant] media download cleanup failed: {error}");
                    }
                    if let Err(error) = store.cleanup_restore_staging() {
                        log::warn!("[Assistant] restore staging cleanup failed: {error}");
                    }
                    if let Err(error) = store.cleanup_deleted() {
                        log::warn!("[Assistant] permanent deletion cleanup failed: {error}");
                    }
                    let mut sessions = store.list(false, "")?.sessions;
                    sessions.extend(store.list(true, "")?.sessions);
                    Ok(sessions)
                })
                .await
            }
            Err(error) => Err(error),
        };
        let sessions = match listed {
            Ok(sessions) => sessions,
            Err(error) => {
                log::warn!("[Assistant] startup recovery could not list sessions: {error}");
                return;
            }
        };
        for session in sessions.iter().filter(|s| s.active_run.is_some()) {
            if let Err(error) = self.recover(&identity, &session.id).await {
                log::warn!(
                    "[Assistant] could not recover session {}: {error}",
                    session.id
                );
            }
        }
        // Imports share this file lock, so their unpublished copies cannot be
        // mistaken for crash leftovers even if startup overlaps the UI.
        for session in &sessions {
            let Ok(store) = self.store(&identity.owner) else {
                continue;
            };
            let sid = session.id.clone();
            let apex = identity.apex.clone();
            if let Err(error) = blocking(move || {
                store.cleanup_orphan_attachments(&sid)?;
                Self::recover_film_checkpoints(&store, &sid, &apex)
            })
            .await
            {
                log::warn!("[Assistant] startup media recovery failed: {error}");
            }
        }
        self.resume_video_jobs().await;
    }

    // ── runs ─────────────────────────────────────────────────────────────

    /// The live run is the only truth for `activeRun`; the saved value can be
    /// left over from a process that died.
    pub(super) fn decorate(&self, owner: &str, session: &mut Session) {
        let active = self.runs.lock().ok().and_then(|runs| {
            runs.get(&session.id)
                .filter(|r| r.identity.owner == owner)
                .cloned()
        });
        session.audio_only = active.as_ref().filter(|run| run.audio_only).map(|_| true);
        session.compacting = active
            .as_ref()
            .filter(|run| run.compact_only || run.compacting.load(Ordering::SeqCst))
            .map(|_| true);
        session.active_run = active.map(|run| RunRef {
            run_id: run.run_id.clone(),
            operation_id: run.operation_id.clone(),
        });
    }

    pub(super) fn cancel_session(&self, sid: &str) {
        // Preparation registration and final run registration take this lock,
        // so cancellation cannot fall between the two owners of a send.
        let runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        self.preparation_sends.cancel_session(sid);
        if let Some(run) = runs.get(sid) {
            run.cancel.send_replace(true);
        }
    }

    /// Stop a run. A stop that arrives before its run registered is kept as a
    /// cancelled operation, so the late send is refused. Blocking file IO.
    pub(super) fn request_stop(
        &self,
        store: &AssistantStore,
        identity: &Identity,
        sid: &str,
        rid: &str,
        op: &str,
    ) -> Result<(), String> {
        // Held through the receipt: registration takes the same lock while it
        // saves its operation and publishes its RunControl.
        let runs = self.runs.lock().map_err(|_| STATE)?;
        if let Some(run) = runs.get(sid) {
            if run.identity != *identity || run.run_id != rid || run.operation_id != op {
                return Err("assistant_stale_operation".into());
            }
            run.cancel.send_replace(true);
            return Ok(());
        }
        store.mutate(sid, |record| {
            if !record.operations.iter().any(|o| o.id == op) {
                record.operations.push(Operation {
                    media: None,
                    id: op.into(),
                    run_id: rid.into(),
                    status: OperationStatus::Cancelled,
                    search_price: None,
                });
            }
            Ok(())
        })?;
        self.preparation_sends.cancel(identity, sid, rid, op);
        Ok(())
    }

    /// Admit a run: `publish` saves its messages and operation under the same
    /// lock as revocation, so a run either registers before a logout or
    /// shutdown (and is cancelled by it) or never starts. Blocking file IO.
    pub(super) fn register_run(
        &self,
        run: Arc<RunControl>,
        generation: u64,
        publish: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut runs = self.runs.lock().map_err(|_| STATE)?;
        self.ensure_accepting_runs()?;
        if self.generation() != generation {
            return Err(IDENTITY_CHANGED.into());
        }
        if runs.contains_key(&run.session_id)
            || self
                .navigating
                .lock()
                .map_err(|_| STATE)?
                .contains(&run.session_id)
        {
            return Err(SESSION_BUSY.into());
        }
        publish()?;
        runs.insert(run.session_id.clone(), run);
        Ok(())
    }

    /// Hold a session's native history for a host operation that changes it
    /// outside a run, such as a version switch: refused while the session
    /// has a live run or is already held, and while it is held no run of it
    /// registers ([`Self::register_run`]). Released when the [`Navigation`]
    /// drops. Taken once the session's native lock is held, so that waiting
    /// for the lock (a title writing the history) holds no send up.
    pub(super) fn begin_navigation(&self, sid: &str) -> Result<Navigation, String> {
        // The runs lock first, as registration takes them.
        let runs = self.runs.lock().map_err(|_| STATE)?;
        let mut navigating = self.navigating.lock().map_err(|_| STATE)?;
        if runs.contains_key(sid) || !navigating.insert(sid.to_owned()) {
            return Err(SESSION_BUSY.into());
        }
        Ok(Navigation {
            sessions: self.navigating.clone(),
            sid: sid.to_owned(),
        })
    }

    /// Refused while `sid` has a live run.
    pub(super) fn ensure_idle(&self, sid: &str) -> Result<(), String> {
        if self.runs.lock().map_err(|_| STATE)?.contains_key(sid) {
            return Err(SESSION_BUSY.into());
        }
        Ok(())
    }

    /// Bring a conversation's messages up to date with its native history,
    /// under its native lock. A run that failed without saving what the
    /// runtime wrote (its process died, or the host failed before reading
    /// the result) leaves a turn there that the messages hold without native
    /// entries. Refused while the conversation replies.
    pub(super) async fn sync_native(&self, identity: &Identity, sid: &str) -> Result<(), String> {
        self.ensure_idle(sid)?;
        let _history = self
            .native_lock(&session_key(&identity.owner, sid))?
            .lock_owned()
            .await;
        // Admission can change while the native lock is held by another
        // operation. Fence new runs until this projection has been saved.
        let _navigation = self.begin_navigation(sid)?;
        let native = blocking({
            let store = self.store(&identity.owner)?;
            let sid = sid.to_owned();
            move || store.native_history_path(&sid)
        })
        .await?;
        if !native.is_file() {
            return Ok(());
        }
        let entries = load_native(&self.runtime()?, &native).await?;
        if self.identity().await? != *identity {
            return Err(IDENTITY_CHANGED.into());
        }
        let store = self.store(&identity.owner)?;
        let (sid, keys) = (sid.to_owned(), self.known_keys());
        blocking(move || store.mutate(&sid, |record| merge_native(record, &entries, &keys))).await
    }

    pub fn ensure_accepting_runs(&self) -> Result<(), String> {
        let admission = self.admission.lock().map_err(|_| STATE)?;
        if admission.shutting_down {
            Err("assistant_shutting_down".into())
        } else if !admission.logouts.is_empty() {
            Err("assistant_signing_out".into())
        } else if admission.needs_sign_in {
            Err(SIGN_IN_REQUIRED.into())
        } else {
            Ok(())
        }
    }

    pub(super) fn validate_run(&self, run: &RunControl) -> Result<(), String> {
        if run.cancelled() {
            return Err(CANCELLED.into());
        }
        self.ensure_accepting_runs()
    }

    /// Before logout revokes keys: cancel every run and refuse new ones until
    /// the next sign-in. Returns the receipt for [`Self::finish_logout`].
    pub fn begin_logout(&self) -> u64 {
        self.revoke_runs(|admission, receipt| {
            admission.needs_sign_in = true;
            admission.logouts.insert(receipt);
        })
    }

    /// Logout is done. Admission stays closed until [`Self::sign_in_completed`].
    pub fn finish_logout(&self, receipt: u64) {
        self.admission
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .logouts
            .remove(&receipt);
    }

    /// The regular sign-in finished: reopen admission, unless a logout is
    /// still revoking keys or the app is shutting down. The authority stays
    /// as it is: the `ofox-auth-restored` event of this sign-in already
    /// cancelled runs, and the renderer may have read the authority since.
    pub fn sign_in_completed(self: &Arc<Self>) {
        let allowed = {
            let _registration = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
            let mut admission = self
                .admission
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !admission.shutting_down && admission.logouts.is_empty() {
                admission.needs_sign_in = false;
                true
            } else {
                false
            }
        };
        if allowed {
            self.schedule_video_resume();
        }
    }

    pub fn begin_shutdown(&self) {
        self.revoke_runs(|admission, _| admission.shutting_down = true);
    }

    /// A native terminal callback may bypass ExitRequested entirely: finish
    /// the cleanup on that synchronous callback, before the event loop ends.
    pub fn handle_terminal_exit(&self, event: &tauri::RunEvent) -> bool {
        if !matches!(event, tauri::RunEvent::Exit) {
            return false;
        }
        tauri::async_runtime::block_on(self.shutdown());
        true
    }

    /// Cancel every run, give each (and background work) a moment to save,
    /// then abort what is left; aborting drops the owned process, which kills
    /// its process group or Job.
    pub async fn shutdown(&self) {
        self.begin_shutdown();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
        *self
            .shutdown_deadline
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(deadline);
        while (self.runs.lock().is_ok_and(|runs| !runs.is_empty())
            || self.background.load(Ordering::SeqCst) > 0)
            && tokio::time::Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        if let Ok(mut tasks) = self.tasks.lock() {
            for (_, task) in tasks.drain() {
                task.abort();
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    /// When a shutdown under way aborts what is still at work.
    pub(super) fn shutdown_deadline(&self) -> Option<tokio::time::Instant> {
        *self
            .shutdown_deadline
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Cancel every run but keep admission open (the account, its sign-in
    /// state or the region changed).
    pub fn cancel_all(self: &Arc<Self>) {
        self.revoke_runs(|_, _| {});
        self.schedule_video_resume();
    }

    pub(super) fn release_run(&self, control: &RunControl) {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        if runs
            .get(&control.session_id)
            .is_some_and(|run| run.run_id == control.run_id)
        {
            let mut state = control
                .skill_tools
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            state.closed = true;
            state.results.clear();
            state.installed.clear();
            state.saved.clear();
            state.epoch += 1;
            runs.remove(&control.session_id);
        }
    }

    fn revoke_runs(&self, transition: impl FnOnce(&mut Admission, u64)) -> u64 {
        // Registration and revocation linearize under the runs lock.
        let runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        let generation = self
            .generation
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        self.local_states
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        // What was dropped belongs to the authority that just ended.
        self.drops
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.audio_inputs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        transition(
            &mut self
                .admission
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            generation,
        );
        for run in runs.values() {
            run.cancel.send_replace(true);
        }
        self.video_revocation.send_replace(generation);
        generation
    }

    /// Start a registered run in the background.
    pub(super) fn spawn_run(self: &Arc<Self>, control: Arc<RunControl>, params: Value) {
        // Inserted under the lock the task's own removal takes, so a run that
        // ends at once cannot leave its handle behind.
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        let run_id = control.run_id.clone();
        let task = tokio::spawn(self.clone().run(control, params));
        tasks.insert(run_id, task);
    }

    /// Run `work` in the background like a run's task: shutdown gives it the
    /// time it gives runs to end, then aborts it, which ends any process it
    /// owns. `key` must be unique among tasks.
    pub(super) fn track(
        self: &Arc<Self>,
        key: String,
        work: impl Future<Output = ()> + Send + 'static,
    ) {
        /// Counts the work as over however it ends: done, panicked or aborted.
        struct AtWork(Arc<AtomicU64>);
        impl Drop for AtWork {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        let host = self.clone();
        let done = key.clone();
        self.background.fetch_add(1, Ordering::SeqCst);
        let at_work = AtWork(self.background.clone());
        let task = tokio::spawn(async move {
            let _at_work = at_work;
            work.await;
            if let Ok(mut tasks) = host.tasks.lock() {
                tasks.remove(&done);
            }
        });
        tasks.insert(key, task);
    }

    pub(super) fn emit(&self, run: &RunControl, kind: &str, mut data: Value) {
        if super::mcp::scrub_event_data(&mut data, &run.mcp).is_err() {
            log::warn!("[Assistant] refused unsafe MCP event payload");
            return;
        }
        if super::progress::scrub_event(kind, &mut data, &run.mcp, &run.secrets()).is_err() {
            log::warn!("[Assistant] refused invalid task progress event metadata");
            return;
        }
        self.env.emit(Event {
            session_id: run.session_id.clone(),
            run_id: run.run_id.clone(),
            operation_id: run.operation_id.clone(),
            r#type: kind.into(),
            data,
        });
    }

    /// `search`: the provider the run was given web search through, `None`
    /// when it was not (the session's switch may be on while the catalog
    /// cannot price Ofox search or the model takes no tools).
    /// `thinking_level`: the level the run was sent, `None` for the default.
    pub(super) fn emit_start(
        &self,
        run: &RunControl,
        search: Option<SearchProvider>,
        thinking_level: Option<&str>,
    ) {
        let mut data = json!({"messageId":run.message_id,"webSearch":search.is_some(),"thinkingLevel":thinking_level});
        if let Some(provider) = search {
            data["searchProvider"] = json!(provider.as_str());
        }
        if run.compact_only {
            data["compactOnly"] = json!(true);
        }
        self.emit(run, "run_start", data);
    }

    async fn run(self: Arc<Self>, control: Arc<RunControl>, params: Value) {
        let key = session_key(&control.identity.owner, &control.session_id);
        let outcome = match self.native_lock(&key) {
            Ok(lock) => {
                let _guard = lock.lock_owned().await;
                self.run_with_retry(&control, params).await
            }
            Err(error) => Err(error.into()),
        };
        self.finish(&control, outcome).await;
    }

    /// One run, retried once with a new key when the gateway refused the key.
    /// The refused attempt is rolled out of the native history first, so the
    /// conversation holds the turn once.
    async fn run_with_retry(
        self: &Arc<Self>,
        control: &Arc<RunControl>,
        mut params: Value,
    ) -> Result<Finish, Failure> {
        let native = PathBuf::from(params["sessionFile"].as_str().ok_or(PROTOCOL)?);
        let before = blocking({
            let native = native.clone();
            move || read_optional(&native)
        })
        .await?;
        match self.run_once(control, &params, true).await {
            Err(failure) if failure.code == RETRY_WITH_NEW_KEY => {
                // The refused attempt cost nothing. It is rolled back only once
                // a new key is in hand; without one it stays in both histories.
                let refused = failure.native.unwrap_or(Value::Null);
                let keep_refused = |code: String| async {
                    self.apply_native(control, &refused)
                        .await
                        .map_err(Failure::unsent)?;
                    Err::<Finish, _>(Failure {
                        detail: failure.detail.clone(),
                        ..Failure::unsent(code)
                    })
                };
                let key = match self.key_for_retry(control, &params).await {
                    Ok(key) => key,
                    Err(code) => return keep_refused(code).await,
                };
                if let Err(code) = blocking(move || restore(&native, before)).await {
                    return keep_refused(code).await;
                }
                self.remember_key(&key);
                // The retry's runtime replaces the refused key as well.
                params["knownSecrets"] = json!(control.secrets());
                params["apiKey"] = json!(key);
                self.run_once(control, &params, false).await
            }
            outcome => outcome,
        }
    }

    /// A new key for a run whose key the gateway refused, asked for only
    /// while the run may still go on.
    pub(super) async fn key_for_retry(
        &self,
        control: &Arc<RunControl>,
        params: &Value,
    ) -> Result<String, String> {
        let generation = self.generation();
        self.validate_run(control)?;
        self.ensure_current(&control.identity, generation).await?;
        let rejected = params["apiKey"].as_str().unwrap_or_default();
        let admit = || self.validate_run(control);
        let key = self
            .env
            .api_key(&control.identity, Some(rejected), &admit)
            .await?;
        // The environment may await an OS prompt or key refresh. Accept no
        // returned credential after account/region/generation/cancel changes.
        self.ensure_current(&control.identity, generation).await?;
        self.validate_run(control)?;
        control.set_ofox_key(&key)?;
        Ok(key)
    }

    pub async fn steer(&self, request: SteerRequest) -> Result<(), String> {
        self.ensure_accepting_runs()?;
        let identity = self.identity().await?;
        if request.expected_owner != identity.owner
            || request.expected_generation != self.generation()
        {
            return Err(IDENTITY_CHANGED.into());
        }
        for id in [
            &request.session_id,
            &request.run_id,
            &request.operation_id,
            &request.id,
        ] {
            validate_id(id)?;
        }
        if request.text.len() > 128_000 {
            return Err("assistant_message_too_large".into());
        }
        if request.text.trim().is_empty() {
            return Err("assistant_invalid_message".into());
        }
        let run = self
            .runs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&request.session_id)
            .cloned()
            .ok_or(SESSION_BUSY)?;
        if run.identity != identity
            || run.run_id != request.run_id
            || run.operation_id != request.operation_id
        {
            return Err(IDENTITY_CHANGED.into());
        }
        self.validate_run(&run)?;
        if run.local_enabled || super::tools::task::Task::from_user_text(&request.text).is_some() {
            return Err("assistant_local_task_in_progress".into());
        }
        // A live input reuses the old tool set and the old authorization.
        // Queue a new turn so an ad cannot inherit paid generation tools,
        // or apply its storyboard constraints to the next user request.
        if run.video_brief.is_some()
            || run.video_intent.text_only()
            || super::video_project::needs_own_turn(&request.text)
        {
            return Err("assistant_video_project_separate_turn".into());
        }
        if request.id == run.run_id || request.id == run.operation_id {
            return Err("assistant_stale_operation".into());
        }
        let sender = run
            .live_input
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or(SESSION_BUSY)?;
        let (reply, receipt) = oneshot::channel();
        sender
            .try_send(super::live::LiveCommand { request, reply })
            .map_err(|_| SESSION_BUSY)?;
        tokio::time::timeout(Duration::from_secs(10), receipt)
            .await
            .map_err(|_| "assistant_runtime_failed")?
            .map_err(|_| SESSION_BUSY)?
    }

    async fn run_once(
        self: &Arc<Self>,
        control: &Arc<RunControl>,
        params: &Value,
        may_retry: bool,
    ) -> Result<Finish, Failure> {
        use tokio::io::BufReader;
        // Until the run request reaches the runtime, nothing is billed.
        let stdio = || Failure::unsent(STDIO.into());
        self.validate_run(control).map_err(Failure::unsent)?;
        let runtime = self.runtime().map_err(Failure::unsent)?;
        let request_id = id();
        let trace_path = (std::env::var_os(runtime_diagnostics::SWITCH).as_deref()
            == Some(std::ffi::OsStr::new("1")))
        .then(|| {
            self.env
                .config_dir()
                .join("assistant-runtime-diagnostics")
                .join(format!("{request_id}.json"))
        });
        let diagnostic = trace_path.is_some();
        let mut command = runtime_command(&runtime);
        if diagnostic {
            command.arg(runtime_diagnostics::NODE_FLAG);
        }
        let mut child = match process::Child::spawn_io(command) {
            Ok(child) => child,
            Err(error) => {
                if let Some(path) = trace_path {
                    save_runtime_diagnostic(
                        path,
                        json!({"outcome":"spawn_failed","osError":error.raw_os_error()}),
                    )
                    .await;
                }
                return Err(Failure::unsent("assistant_process_start_failed".into()));
            }
        };
        let mut input = child.take_stdin().ok_or_else(stdio)?;
        let output = child.take_stdout().ok_or_else(stdio)?;
        let stderr = child.take_stderr().ok_or_else(stdio)?;
        // Drain, never publish: dependencies may print request headers.
        let mut drain = tokio::spawn(async move {
            if diagnostic {
                return Some(runtime_diagnostics::collect(stderr).await);
            }
            let _ = process::bounded_output(stderr, 64 * 1024).await;
            None
        });
        let mut output = BufReader::new(output);
        let mut buffer = Vec::new();
        let mut attempt = Attempt::default();
        let (sender, mut commands) = mpsc::channel(8);
        if !control.compact_only {
            *control
                .live_input
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(sender);
        }
        let result = self
            .converse(
                control,
                params,
                may_retry,
                &request_id,
                (&mut input, &mut output, &mut buffer),
                (&mut attempt, &mut commands),
            )
            .await
            .map_err(|failure| Failure {
                unbilled: failure.unbilled || !attempt.sent,
                ..failure
            });
        *control
            .live_input
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        attempt.projection.end_thinking();
        let flushed = self.flush(control, &mut attempt.projection).await;
        let result = match (result, flushed) {
            (Ok(_), Err(error)) => Err(error.into()),
            (result, _) => result,
        };
        if result.is_err()
            && !attempt.answered
            && (control.cancelled()
                || tokio::time::Instant::now() >= control.run_deadline()
                || result
                    .as_ref()
                    .is_err_and(|error| error.code == RUN_TIMEOUT))
        {
            // Let the runtime save the interrupted turn before the process goes.
            self.stop_runtime(control, &request_id, &mut input, &mut output, &mut buffer)
                .await;
        }
        if let Some(path) = trace_path {
            let outcome = match &result {
                Ok(Finish::Completed) => "completed",
                Ok(Finish::Stopped) => "stopped",
                Err(error) => match error.code.as_str() {
                    CANCELLED => "cancelled",
                    RUNTIME_EXITED => "stdout_eof",
                    STDIO => "stdio_failed",
                    PROTOCOL => "protocol_failed",
                    RUN_TIMEOUT => "timed_out",
                    _ if attempt.answered => "runtime_replied_with_error",
                    _ => "run_failed",
                },
            };
            // Try to read the genuine status before stop() kills the job. An
            // EOF may precede process termination by a few scheduler ticks.
            let exit = child
                .exit_before_cleanup(matches!(outcome, "stdout_eof" | "stdio_failed"))
                .await;
            let exit = match exit {
                Ok(Some(status)) => json!({
                    "state":"exited",
                    "code":status.code(),
                    "hex":status.code().map(|code| format!("0x{:08X}",code as u32))
                }),
                Ok(None) => json!({"state":"alive_before_cleanup"}),
                Err(error) => json!({"state":"wait_failed","osError":error.raw_os_error()}),
            };
            child.stop().await;
            let trace = match tokio::time::timeout(Duration::from_millis(400), &mut drain).await {
                Ok(Ok(trace)) => trace,
                _ => None,
            };
            save_runtime_diagnostic(
                path,
                json!({
                    "outcome":outcome,
                    "exit":exit,
                    "requestWritten":attempt.sent,
                    "responseReceived":attempt.answered,
                    "trace":trace
                }),
            )
            .await;
        } else {
            child.stop().await;
        }
        drain.abort();
        result
    }

    async fn converse<I, O>(
        self: &Arc<Self>,
        control: &Arc<RunControl>,
        params: &Value,
        may_retry: bool,
        request_id: &str,
        (input, output, buffer): (&mut I, &mut O, &mut Vec<u8>),
        (attempt, commands): (&mut Attempt, &mut mpsc::Receiver<super::live::LiveCommand>),
    ) -> Result<Finish, Failure>
    where
        I: AsyncWrite + Unpin,
        O: AsyncBufRead + Unpin,
    {
        self.validate_run(control)?;
        if self.identity().await? != control.identity {
            return Err(IDENTITY_CHANGED.into());
        }
        let method = if control.compact_only {
            "compact"
        } else {
            "run"
        };
        let line =
            frame(&json!({"jsonrpc":"2.0","id":request_id,"method":method,"params":params}))?;
        let mut cancel = control.cancel.subscribe();
        self.validate_run(control)?;
        tokio::select! {
            biased;
            _ = cancel.changed() => return Err(CANCELLED.into()),
            result = write_line(input, &line) => result?,
        }
        attempt.sent = true;
        let mut ticker = tokio::time::interval(Duration::from_millis(250));
        let mut pending: HashMap<String, super::live::LiveCommand> = HashMap::new();
        let mut model_progress = tokio::time::Instant::now();
        loop {
            let length = tokio::select! {
                _ = cancel.changed() => return Err(CANCELLED.into()),
                Some(command) = commands.recv() => {
                    match self.admit_live_input(control,&command.request).await {
                        Ok(false) => {let _=command.reply.send(Ok(()));}
                        Ok(true) => {
                            let rpc_id=format!("steer:{}",command.request.id);
                            let text=scrub_secrets(&command.request.text,&self.known_keys());
                            let line=frame(&json!({"id":rpc_id,"method":"steer","params":{"sessionId":control.session_id,"runId":control.run_id,"operationId":control.operation_id,"id":command.request.id,"text":text,"behavior":"steer"}}))?;
                            self.ensure_current(&control.identity,command.request.expected_generation).await?;
                            self.validate_run(control)?;
                            if let Some(media) = &control.media {
                                media.observe_user_steering(&command.request.text);
                            }
                            attempt.progressed=true;
                            write_line(input,&line).await?;
                            pending.insert(rpc_id,command);
                        }
                        Err(error) => {let _=command.reply.send(Err(error));}
                    }
                    continue;
                }
                _ = ticker.tick() => {
                    if attempt.projection.due() {
                        self.flush(control, &mut attempt.projection).await?;
                    }
                    if self.identity().await? != control.identity {
                        return Err(IDENTITY_CHANGED.into());
                    }
                    self.validate_run(control)?;
                    if tokio::time::Instant::now() >= control.model_wait_deadline(model_progress) {
                        return Err(RUN_TIMEOUT.into());
                    }
                    continue;
                }
                result = read_frame(output, buffer) => result?,
            };
            if length == 0 {
                return Err(RUNTIME_EXITED.into());
            }
            if tokio::time::Instant::now() >= control.model_wait_deadline(model_progress) {
                return Err(RUN_TIMEOUT.into());
            }
            let value: Value = serde_json::from_slice(buffer).map_err(|_| PROTOCOL)?;
            buffer.clear();
            if let Some(command) = value["id"].as_str().and_then(|id| pending.remove(id)) {
                let result = if value["result"]["accepted"] == true {
                    Ok(())
                } else {
                    self.refuse_live_input(control, &command.request.id).await?;
                    Err(SESSION_BUSY.into())
                };
                let _ = command.reply.send(result);
            } else if value["method"] == "event" {
                self.on_event(control, &value["params"], attempt).await?;
                if let Some(progress) = attempt.model_progress.take() {
                    model_progress = progress;
                }
            } else if value["method"] == "tool" {
                ensure_same_run(control, &value["params"])?;
                attempt.progressed = true;
                let result = if matches!(
                    value["params"]["name"].as_str(),
                    Some("freeze_presentation_plan" | "resolve_presentation_assets")
                ) {
                    self.dispatch_presentation_tool(control, &value["params"])
                        .await
                } else if value["params"]["name"] == super::video_project::TOOL
                    || value["params"]["name"] == super::video_project::FACT
                {
                    self.save_video_project(control, &value["params"]).await
                } else if value["params"]["name"] == "authorize_mcp" {
                    self.authorize_mcp(control, &value["params"]).await
                } else if value["params"]["name"]
                    .as_str()
                    .is_some_and(super::documents::is_document_tool)
                {
                    let result = self.dispatch_document_tool(control, &value["params"]).await;
                    // Tool execution owns its workers through cleanup. A
                    // document deadline ends the run, not just the callback.
                    if tokio::time::Instant::now() >= control.run_deadline()
                        || result.as_ref().is_err_and(|error| error == RUN_TIMEOUT)
                    {
                        if self.identity().await? != control.identity {
                            return Err(IDENTITY_CHANGED.into());
                        }
                        self.validate_run(control)?;
                        return Err(RUN_TIMEOUT.into());
                    }
                    result
                } else if value["params"]["name"]
                    .as_str()
                    .is_some_and(super::media_tools::is_media_tool)
                {
                    self.dispatch_media_tool(control, &value["params"]).await
                } else {
                    self.dispatch_tool(control, &value["params"]).await
                };
                if self.identity().await? != control.identity {
                    return Err(IDENTITY_CHANGED.into());
                }
                self.validate_run(control)?;
                if tokio::time::Instant::now() >= control.run_deadline() {
                    return Err(RUN_TIMEOUT.into());
                }
                // Tool workers have their own bounded waits. Their elapsed
                // time is not a model stall, but cannot renew the overall cap.
                model_progress = tokio::time::Instant::now();
                let reply = tool_reply(
                    &value["id"],
                    result,
                    &self.known_keys(),
                    &[control.ofox_key()?],
                )?;
                write_line(input, &reply).await?;
            } else if value["id"] == request_id {
                attempt.answered = true;
                return self.on_result(control, &value, may_retry, attempt).await;
            }
        }
    }

    async fn on_event(
        &self,
        control: &Arc<RunControl>,
        params: &Value,
        attempt: &mut Attempt,
    ) -> Result<(), Failure> {
        ensure_same_run(control, params)?;
        let kind = params["type"].as_str().ok_or(PROTOCOL)?;
        let mut data = params["data"].clone();
        if !data.is_object() {
            return Err(PROTOCOL.into());
        }
        super::mcp::scrub_event_data(&mut data, &control.mcp)?;
        match kind {
            "model_activity" => {
                let bytes = data["bytes"]
                    .as_u64()
                    .filter(|bytes| *bytes > 0 && *bytes <= 9_007_199_254_740_991)
                    .ok_or(PROTOCOL)?;
                if bytes > attempt.model_progress_bytes {
                    attempt.model_progress_bytes = bytes;
                    attempt.model_progress = Some(tokio::time::Instant::now());
                }
            }
            "retrying" => {
                let retry = data["attempt"]
                    .as_u64()
                    .filter(|value| matches!(value, 1 | 2))
                    .ok_or(PROTOCOL)?;
                self.emit(control, kind, json!({"attempt": retry}));
            }
            "steer_applied" => {
                attempt.projection.end_thinking();
                self.flush(control, &mut attempt.projection).await?;
                let data = self.apply_live_input(control, &data).await?;
                self.emit(control, "steer_applied", data);
            }
            "text_delta" | "thinking_delta" => {
                if data["delta"]
                    .as_str()
                    .is_some_and(|delta| !delta.is_empty())
                {
                    attempt.model_progress = Some(tokio::time::Instant::now());
                }
                attempt.progressed = true;
                attempt.projection.push(control, kind, &mut data);
                if attempt.projection.due() {
                    self.flush(control, &mut attempt.projection).await?;
                }
                self.emit(control, kind, data);
            }
            // Reasoning began; its text may follow a little later (the runtime
            // holds back a tail while it scrubs keys).
            "thinking_start" => {
                attempt.progressed = true;
                attempt.projection.start_thinking();
                self.emit(control, kind, json!({"messageId": control.reply_id()}));
            }
            // Reasoning stopped. The reply's text may come in a little later:
            // the runtime holds back its start the same way.
            "thinking_end" => {
                attempt.projection.end_thinking();
                self.emit(control, kind, json!({"messageId": control.reply_id()}));
            }
            "usage" => {
                attempt.progressed |= counts_tokens(&data);
                let usage = self.save_usage(control, data).await?;
                self.emit(control, "usage", json!({ "usage": usage }));
            }
            "compaction_start" | "compaction_end" => {
                control
                    .compacting
                    .store(kind == "compaction_start", Ordering::SeqCst);
                self.emit(control, kind, data);
            }
            "task_plan"
                if !control.compact_only && !control.audio_only && control.artifact.is_none() =>
            {
                self.save_task_plan(control, data).await?;
            }
            "task_status" if control.local_enabled => {
                scrub_secrets_in(&mut data, &control.secrets());
                let shown = super::tools::events::task_event(kind, &data)?;
                self.emit(control, kind, shown);
            }
            "mcp_status" => {
                self.save_mcp_step(control, &data, "unavailable").await?;
            }
            "tool_preparing" => {
                scrub_secrets_in(&mut data, &control.secrets());
                let mut shown = super::tools::events::tool_preparing_event(&data)?;
                // The model has begun a request, not executed a tool. As with
                // streamed reasoning, do not replay this model attempt.
                attempt.progressed = true;
                attempt.projection.end_thinking();
                shown["messageId"] = json!(control.reply_id());
                self.emit(control, kind, shown);
            }
            "tool_start" => {
                // The model's tool call has been answered with tokens, and the
                // tool may cost something: never repeat this attempt.
                attempt.progressed = true;
                attempt.projection.end_thinking();
                // As for text: the query is the model's, the keys are not.
                scrub_secrets_in(&mut data, &control.secrets());
                if data.get("mcp").is_some() {
                    self.save_mcp_step(control, &data, "running").await?;
                }
                let mut shown = super::tools::events::tool_start_event(&data)?;
                shown["messageId"] = json!(control.reply_id());
                self.emit(control, kind, shown);
            }
            "tool_end" => {
                attempt.progressed = true;
                scrub_secrets_in(&mut data, &control.secrets());
                if data.get("mcp").is_some() {
                    self.save_mcp_step(
                        control,
                        &data,
                        if data["success"] == true {
                            "completed"
                        } else {
                            "failed"
                        },
                    )
                    .await?;
                }
                let mut shown = super::tools::events::tool_end_event(&data)?;
                shown["messageId"] = json!(control.reply_id());
                if data["name"] == "web_search" && data["success"] == true {
                    let found = web::search_sources(&control.run_id, &data["details"]);
                    if let Some(sources) = self.save_sources(control, found).await? {
                        self.emit(
                            control,
                            "sources",
                            json!({"messageId": control.reply_id(), "sources": sources}),
                        );
                    }
                }
                self.emit(control, kind, shown);
            }
            "attachment" => {
                // The whole outcome loses the run's keys before it is read.
                scrub_secrets_in(&mut data, &control.secrets());
                let outcome = AttachmentOutcome::parse(&data)?;
                if self.save_attachment_outcome(control, &outcome).await? {
                    self.emit(control, "attachment", outcome.to_event());
                } else {
                    log::warn!("[Assistant] ignored an outcome for a file this turn did not send");
                }
            }
            // The host publishes its own message once the turn is saved.
            "message_end" => attempt.projection.end_thinking(),
            // run_start, error and run_end: the host publishes its own.
            _ => {}
        }
        Ok(())
    }

    async fn on_result(
        &self,
        control: &Arc<RunControl>,
        value: &Value,
        may_retry: bool,
        attempt: &mut Attempt,
    ) -> Result<Finish, Failure> {
        let mut value = value.clone();
        if let Some(error) = value.get_mut("error") {
            super::mcp::scrub_event_data(error, &control.mcp)?;
        }
        if let Some(result) = value.get_mut("result") {
            super::mcp::scrub_event_data(result, &control.mcp)?;
        }
        let secrets = control.secrets();
        if let Some(error) = value.get("error") {
            return Err(Failure {
                detail: error["message"].as_str().map(|m| scrub_detail(m, &secrets)),
                ..Failure::from("assistant_runtime_failed")
            });
        }
        attempt.projection.end_thinking();
        self.flush(control, &mut attempt.projection).await?;
        let result = &value["result"];
        self.keep_local_task(control, result);
        if control.compact_only
            && result["errorCode"] == "assistant_compact_unavailable"
            && result["errorKind"] == "not_sent"
        {
            self.apply_native(control, &result["entries"]).await?;
            return Err(Failure {
                code: "assistant_compact_unavailable".into(),
                detail: None,
                unbilled: true,
                native: None,
            });
        }
        match result["status"].as_str() {
            Some("completed") | Some("stopped") => {
                self.apply_native(control, &result["entries"]).await?;
                self.save_context_usage(control, &result["contextUsage"])
                    .await?;
                if result["status"] == "stopped" {
                    return Ok(Finish::Stopped);
                }
                if control
                    .video_brief
                    .as_ref()
                    .is_some_and(|brief| !brief.saved())
                {
                    return Err(super::video_project::INVALID.into());
                }
                Ok(Finish::Completed)
            }
            _ => {
                let detail = scrub_detail(
                    result["errorMessage"].as_str().unwrap_or("Request failed"),
                    &secrets,
                );
                let failure = provider_failure(result, detail, attempt.progressed);
                if failure.code == KEY_REJECTED && may_retry && !attempt.progressed {
                    // Nothing saved yet: the caller retries with a new key, or
                    // keeps these entries if it cannot.
                    return Err(Failure {
                        code: RETRY_WITH_NEW_KEY.into(),
                        native: Some(result["entries"].clone()),
                        ..failure
                    });
                }
                self.apply_native(control, &result["entries"]).await?;
                Err(failure)
            }
        }
    }

    /// After a cancel or the deadline: ask the runtime to stop and save its
    /// interrupted turn, within two seconds. No host tool runs meanwhile.
    async fn stop_runtime<I, O>(
        &self,
        control: &Arc<RunControl>,
        request_id: &str,
        input: &mut I,
        output: &mut O,
        buffer: &mut Vec<u8>,
    ) where
        I: AsyncWrite + Unpin,
        O: AsyncBufRead + Unpin,
    {
        let stop = async {
            let line = frame(
                &json!({"jsonrpc":"2.0","id":"shutdown","method":"stop","params":{"sessionId":control.session_id,"runId":control.run_id,"operationId":control.operation_id}}),
            )?;
            write_line(input, &line).await?;
            buffer.clear();
            loop {
                if read_frame(output, buffer).await? == 0 {
                    return Ok(());
                }
                let value: Value = serde_json::from_slice(buffer).map_err(|_| PROTOCOL)?;
                buffer.clear();
                if value["id"] == request_id {
                    if value.get("error").is_none() {
                        self.apply_native(control, &value["result"]["entries"])
                            .await?;
                    }
                    return Ok(());
                }
                if value["method"] == "tool" {
                    let reply = frame(
                        &json!({"jsonrpc":"2.0","id":value["id"],"error":{"code":"unknown_outcome","message":CANCELLED,"data":{"outcomeUnknown":true}}}),
                    )?;
                    write_line(input, &reply).await?;
                }
            }
        };
        let saved: Result<Result<(), String>, _> =
            tokio::time::timeout(Duration::from_secs(2), stop).await;
        if let Ok(Err(error)) = saved {
            log::warn!("[Assistant] could not save the interrupted turn: {error}");
        }
    }

    async fn flush(
        &self,
        control: &RunControl,
        projection: &mut ProjectionBuffer,
    ) -> Result<(), String> {
        let Some(pending) = projection.take() else {
            return Ok(());
        };
        let store = self.store(&control.identity.owner)?;
        let (sid, mid, secrets) = (
            control.session_id.clone(),
            control.reply_id(),
            control.secrets(),
        );
        blocking(move || save_projection(&store, &sid, &mid, &pending, &secrets)).await
    }

    async fn save_usage(&self, control: &RunControl, mut data: Value) -> Result<Value, String> {
        scrub_secrets_in(&mut data, &control.secrets());
        let store = self.store(&control.identity.owner)?;
        let sid = control.session_id.clone();
        blocking(move || {
            store.mutate(&sid, |record| {
                add_usage(&mut record.usage, data.get("usage").unwrap_or(&data));
                record.session.updated_at = now();
                Ok(record.usage.clone())
            })
        })
        .await
    }

    /// Add a search's sources to the run's reply, without the run's keys.
    /// Returns all of the reply's sources when any was new, else `None`.
    async fn save_sources(
        &self,
        control: &RunControl,
        mut found: Vec<Value>,
    ) -> Result<Option<Vec<Value>>, String> {
        if found.is_empty() {
            return Ok(None);
        }
        let secrets = control.secrets();
        for source in &mut found {
            scrub_secrets_in(source, &secrets);
        }
        let store = self.store(&control.identity.owner)?;
        let (sid, mid) = (control.session_id.clone(), control.reply_id());
        blocking(move || {
            store.mutate(&sid, |record| {
                let message = record
                    .messages
                    .iter_mut()
                    .find(|m| m.id == mid)
                    .ok_or("assistant_message_not_found")?;
                if !web::add_sources(message, found) {
                    return Ok(None);
                }
                let sources = message.sources.clone();
                record.session.updated_at = now();
                Ok(Some(sources))
            })
        })
        .await
    }

    /// Saved before it is published, so a reload shows what the user saw.
    /// `false`: the file is not one this turn sent, and nothing was saved.
    async fn save_attachment_outcome(
        &self,
        control: &RunControl,
        outcome: &AttachmentOutcome,
    ) -> Result<bool, String> {
        let store = self.store(&control.identity.owner)?;
        let (sid, run_id, outcome) = (
            control.session_id.clone(),
            control.run_id.clone(),
            outcome.clone(),
        );
        blocking(move || {
            store.mutate(&sid, |record| {
                Ok(record_attachment_outcome(record, &run_id, &outcome))
            })
        })
        .await
    }

    pub(super) async fn apply_native(
        &self,
        control: &RunControl,
        entries: &Value,
    ) -> Result<(), String> {
        let store = self.store(&control.identity.owner)?;
        let mut entries = entries.clone();
        super::mcp::scrub_native_data(&mut entries, &control.mcp)?;
        let (sid, secrets) = (control.session_id.clone(), control.secrets());
        blocking(move || store.mutate(&sid, |record| merge_native(record, &entries, &secrets)))
            .await
    }

    /// Save how the run ended, release the session, then publish: the saved
    /// message and session, an error when it failed, and `run_end` last.
    /// The conversation's first answer then has it named in the background.
    pub(super) async fn finish(
        self: &Arc<Self>,
        control: &Arc<RunControl>,
        mut outcome: Result<Finish, Failure>,
    ) {
        let stopped = matches!(outcome, Ok(Finish::Stopped)) || control.cancelled();
        // A file the reply previewed and never delivered is delivered from
        // its folder before the folders go. Preserve an earlier provider
        // failure, and never publish a stopped reply's previews.
        if !stopped {
            if let Err(code) = self.deliver_previews(control).await {
                if matches!(outcome, Ok(Finish::Completed)) {
                    // Saving a local file makes no additional paid request;
                    // keep the model's already returned usage/cost evidence.
                    outcome = Err(Failure::unsent(code));
                }
            }
        }
        self.remove_document_folders(control).await;
        // Stop may arrive while a preview is being kept or its folders go.
        let stopped = stopped || control.cancelled();
        let completed = matches!(outcome, Ok(Finish::Completed)) && !stopped;
        // A failure that cost nothing leaves the session's cost known.
        let unbilled = matches!(&outcome, Err(failure) if failure.unbilled && !stopped);
        let error_code = outcome.as_ref().err().map(|failure| failure.code.clone());
        if let Err(failure) = &outcome {
            if failure.code == MODEL_UNAVAILABLE {
                self.forget_models(&control.identity.apex);
            }
        }
        if outcome.is_err() {
            if let Ok(mut recovered) = self.recovered.lock() {
                recovered.remove(&session_key(&control.identity.owner, &control.session_id));
            }
        }
        let saved = match self.store(&control.identity.owner) {
            Ok(store) => {
                let control = control.clone();
                let sid = control.session_id.clone();
                blocking(move || {
                    let (settled, first_answer) = store.mutate(&sid, |record| {
                        let settled = settle_run(
                            record,
                            &control,
                            completed,
                            stopped,
                            unbilled,
                            error_code.as_deref(),
                        )?;
                        let first_answer = completed
                            .then(|| {
                                title::first_answer(record, &control.run_id, &control.message_id)
                            })
                            .flatten();
                        Ok((settled, first_answer))
                    })?;
                    Ok((settled, first_answer.filter(|_| store.auto_title_enabled())))
                })
                .await
            }
            Err(error) => Err(error),
        };
        if let Ok(mut runs) = self.runs.lock() {
            if runs
                .get(&control.session_id)
                .is_some_and(|r| r.run_id == control.run_id)
            {
                let mut state = control
                    .skill_tools
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                state.closed = true;
                state.results.clear();
                state.installed.clear();
                state.saved.clear();
                state.epoch += 1;
                runs.remove(&control.session_id);
            }
        }
        let first_answer = match saved {
            Ok(((message, session), first_answer)) => {
                if let Some(message) = message {
                    self.emit(control, "message", json!({ "message": message }));
                }
                self.emit(control, "session", json!({ "session": session }));
                first_answer
            }
            Err(error) => {
                log::warn!("[Assistant] could not save the end of a run: {error}");
                None
            }
        };
        let status = if completed {
            "completed"
        } else if stopped {
            "stopped"
        } else {
            "error"
        };
        if let Err(failure) = &outcome {
            if !stopped {
                let mut data = json!({ "code": failure.code });
                if let Some(detail) = &failure.detail {
                    data["message"] = json!(detail);
                }
                self.emit(control, "error", data);
            }
        }
        self.emit(
            control,
            "run_end",
            json!({ "stopped": stopped, "status": status }),
        );
        self.start_media_polls(control);
        if let Some(input) = first_answer {
            self.spawn_title(control, input);
        }
        if let Ok(mut tasks) = self.tasks.lock() {
            tasks.remove(&control.run_id);
        }
    }
}

fn ensure_same_run(control: &RunControl, params: &Value) -> Result<(), String> {
    if params["sessionId"] != control.session_id
        || params["runId"] != control.run_id
        || params["operationId"] != control.operation_id
    {
        return Err("assistant_runtime_identity_mismatch".into());
    }
    Ok(())
}

pub(super) fn frame(value: &Value) -> Result<Vec<u8>, String> {
    let mut line = serde_json::to_vec(value).map_err(|_| PROTOCOL)?;
    line.push(b'\n');
    Ok(line)
}

/// The runtime drops input lines over 1 MiB, so a larger tool result would
/// never settle its pending call; it becomes an error the model can act on.
const RUNTIME_LINE_LIMIT: usize = 1024 * 1024;

pub(super) fn tool_reply(
    id: &Value,
    result: Result<Value, String>,
    known_keys: &[String],
    private_scrub_keys: &[String],
) -> Result<Vec<u8>, String> {
    // This is private Host-to-runtime metadata, never domain tool content.
    // Include it before enforcing the frame bound, and fail closed if even
    // the error frame cannot carry the accepted run credential safely.
    let error = |code: &str| {
        let code = local::tool_failure(code, known_keys);
        let reply = frame(&json!({"id":id,"knownSecrets":private_scrub_keys,
            "error":{"code":code,"message":code}}))?;
        if reply.len() > RUNTIME_LINE_LIMIT {
            return Err("assistant_result_too_large".into());
        }
        Ok(reply)
    };
    match result {
        Ok(result) => {
            let reply = frame(&json!({"id":id,"knownSecrets":private_scrub_keys,"result":result}))?;
            if reply.len() > RUNTIME_LINE_LIMIT {
                error("assistant_result_too_large")
            } else {
                Ok(reply)
            }
        }
        Err(code) => error(&code),
    }
}

pub(super) async fn write_line<W: AsyncWrite + Unpin>(
    input: &mut W,
    line: &[u8],
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    input.write_all(line).await.map_err(|_| STDIO)?;
    input.flush().await.map_err(|_| STDIO.to_string())
}

/// One newline-terminated frame into `buffer`; `Ok(0)` at end of stream.
pub(super) async fn read_frame<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buffer: &mut Vec<u8>,
) -> Result<usize, String> {
    use tokio::io::AsyncBufReadExt;
    loop {
        let bytes = reader.fill_buf().await.map_err(|_| STDIO)?;
        if bytes.is_empty() {
            return Ok(0);
        }
        let count = bytes
            .iter()
            .position(|v| *v == b'\n')
            .map_or(bytes.len(), |i| i + 1);
        if buffer.len() + count > FRAME_LIMIT {
            return Err("assistant_runtime_protocol_limit".into());
        }
        let finished = bytes[count - 1] == b'\n';
        buffer.extend_from_slice(&bytes[..count]);
        reader.consume(count);
        if finished {
            return Ok(buffer.len());
        }
    }
}

/// The native entries of `file`, read by a short-lived runtime process.
pub(super) async fn load_native(runtime: &Runtime, file: &Path) -> Result<Value, String> {
    native_entries(
        runtime,
        "load",
        json!({ "sessionFile": file }),
        (
            "assistant_history_recovery_failed",
            "assistant_history_recovery_timeout",
        ),
    )
    .await
}

/// The native entries of `file` once the runtime's `navigate` showed the
/// version of message `entry` (assistant-runtime README), from a short-lived
/// runtime process. The caller holds the session's native lock.
pub(super) async fn navigate_native(
    runtime: &Runtime,
    file: &Path,
    entry: &str,
) -> Result<Value, String> {
    const FAILED: &str = "assistant_version_switch_failed";
    native_entries(
        runtime,
        "navigate",
        json!({ "sessionFile": file, "entryId": entry }),
        (FAILED, FAILED),
    )
    .await
}

/// The projection's entries from one `method` request to a short-lived
/// runtime process; `(failed, timeout)` are the codes when it refuses, or
/// gives no answer within 15 seconds.
pub(super) async fn native_entries(
    runtime: &Runtime,
    method: &str,
    params: Value,
    (failed, timeout): (&str, &str),
) -> Result<Value, String> {
    use tokio::io::BufReader;
    let mut child = process::Child::spawn(runtime_command(runtime))?;
    let mut input = child.take_stdin().ok_or(STDIO)?;
    let mut output = BufReader::new(child.take_stdout().ok_or(STDIO)?);
    let stderr = child.take_stderr().ok_or(STDIO)?;
    let drain = tokio::spawn(async move {
        let _ = process::bounded_output(stderr, 64 * 1024).await;
    });
    let request = frame(&json!({"jsonrpc":"2.0","id":method,"method":method,"params":params}))?;
    let result = tokio::time::timeout(Duration::from_secs(15), async {
        write_line(&mut input, &request).await?;
        let mut bytes = vec![];
        read_frame(&mut output, &mut bytes).await?;
        let response: Value = serde_json::from_slice(&bytes).map_err(|_| PROTOCOL)?;
        if response["id"] != method || response.get("error").is_some() {
            return Err(failed.to_string());
        }
        Ok(response["result"]["entries"].clone())
    })
    .await
    .map_err(|_| timeout.to_string())
    .and_then(|v| v);
    child.stop().await;
    drain.abort();
    result
}

pub(super) fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("assistant_storage_unavailable".into()),
    }
}

/// Put the native history back as it was before a refused attempt, or a
/// version switch that was not saved.
pub(super) fn restore(path: &Path, before: Option<Vec<u8>>) -> Result<(), String> {
    let restored = match before {
        Some(bytes) => crate::config::atomic_write_with(
            path,
            &bytes,
            crate::config::AtomicOpts { mode: Some(0o600) },
        )
        .is_ok(),
        None => match std::fs::remove_file(path) {
            Ok(()) => true,
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        },
    };
    if restored {
        Ok(())
    } else {
        Err("assistant_storage_unavailable".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("host/local_interruption_tests.rs");
    include!("host/presentation_timeout_tests.rs");

    #[tokio::test]
    async fn task_progress_persists_without_local_access_before_publication() {
        for apex in ["ofox.ai", "ofox.io"] {
            let (_config, env, host) = fixture_with_env();
            *env.apex.lock().unwrap() = apex.into();
            let store = host.store(&identity().owner).unwrap();
            let sid = store.create("test/model", false).unwrap().session.id;
            let mut run = control(&sid);
            Arc::get_mut(&mut run).unwrap().identity.apex = apex.into();
            assert!(!run.local_enabled);
            store
                .mutate(&sid, |record| {
                    record.messages.push(
                        serde_json::from_value(json!({
                            "id":run.message_id,"role":"assistant","content":"","createdAt":99,
                            "status":"streaming","runId":run.run_id,
                            "taskProgress":{"startedAt":10,"steps":[]}
                        }))
                        .unwrap(),
                    );
                    Ok(())
                })
                .unwrap();
            let steps = json!([
                {"step":"Inspect test-opaque-run-key","status":"completed"},
                {"step":"Generate document","status":"in_progress"}
            ]);
            let event = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,
                "type":"task_plan","data":{"steps":steps}});
            host.on_event(&run, &event, &mut Attempt::default())
                .await
                .unwrap();
            let saved =
                serde_json::to_value(&store.load_detail(&sid).unwrap().messages[0]).unwrap();
            assert_eq!(saved["taskProgress"]["startedAt"], 10);
            assert_eq!(saved["taskProgress"]["steps"][1], steps[1]);
            assert!(!saved.to_string().contains("test-opaque-run-key"));
            {
                let events = env.events.lock().unwrap();
                let shown = events
                    .iter()
                    .find(|event| event.r#type == "task_plan")
                    .unwrap();
                assert_eq!(shown.data["messageId"], run.message_id);
                assert_eq!(shown.data["startedAt"], 10);
                assert_eq!(shown.data["steps"], saved["taskProgress"]["steps"]);
            }
            let mut stale = event.clone();
            stale["operationId"] = json!(id());
            assert!(host
                .on_event(&run, &stale, &mut Attempt::default())
                .await
                .is_err());
            let mut invalid = event.clone();
            invalid["data"]["steps"] = json!([{"step":"x".repeat(41),"status":"pending"}]);
            assert!(host
                .on_event(&run, &invalid, &mut Attempt::default())
                .await
                .is_err());
            store
                .mutate(&sid, |record| {
                    record.messages[0].status = "completed".into();
                    Ok(())
                })
                .unwrap();
            assert!(host
                .on_event(&run, &event, &mut Attempt::default())
                .await
                .is_err());
            assert_eq!(
                serde_json::to_value(&store.load_detail(&sid).unwrap().messages[0]).unwrap()
                    ["taskProgress"],
                saved["taskProgress"]
            );
        }
    }

    #[tokio::test]
    async fn task_progress_does_not_enable_special_runs_or_local_task_status() {
        for special in ["compact", "audio", "artifact", "status"] {
            let (_config, env, host) = fixture_with_env();
            let sid = host
                .store(&identity().owner)
                .unwrap()
                .create("test/model", false)
                .unwrap()
                .session
                .id;
            let mut run = control(&sid);
            let config = Arc::get_mut(&mut run).unwrap();
            match special {
                "compact" => config.compact_only = true,
                "audio" => config.audio_only = true,
                "artifact" => config.artifact = Some("artifact".into()),
                _ => {}
            }
            let event = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"type":if special=="status" {"task_status"} else {"task_plan"},"data":{"steps":[],"warning":"repeat_warning"}});
            host.on_event(&run, &event, &mut Attempt::default())
                .await
                .unwrap();
            assert!(env.events.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn task_progress_bounds_unicode_after_secret_redaction() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let run = control(&sid);
        let secret = "12345678";
        run.add_secret(secret);
        store.mutate(&sid,|record| {
            record.messages.push(serde_json::from_value(json!({"id":run.message_id,"role":"assistant","content":"","createdAt":1,"status":"streaming","runId":run.run_id,"taskProgress":{"startedAt":1,"steps":[]}})).unwrap());
            Ok(())
        }).unwrap();
        for label in [
            format!("api_key=x {}", "字".repeat(30)),
            format!("{} api_key=x", "字".repeat(30)),
            format!("{}{secret}", "字".repeat(32)),
            format!("api_key=x {}{secret}", "字".repeat(22)),
        ] {
            assert!(label.chars().count() <= 40);
            let event = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"type":"task_plan","data":{"steps":[{"step":label,"status":"in_progress"}]}});
            host.on_event(&run, &event, &mut Attempt::default())
                .await
                .unwrap();
            let saved =
                serde_json::to_value(&store.load_detail(&sid).unwrap().messages[0]).unwrap();
            let label = saved["taskProgress"]["steps"][0]["step"].as_str().unwrap();
            assert!(label.chars().count() <= 40);
            assert!(label.contains(crate::redact::REDACTED));
            assert!(!label.contains("api_key=x") && !label.contains(&secret[..2]));
            assert_eq!(
                env.events.lock().unwrap().last().unwrap().data["steps"],
                saved["taskProgress"]["steps"]
            );
        }
    }

    #[tokio::test]
    async fn task_progress_scrubs_short_captured_mcp_credentials_only_from_labels() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().mcp = json!({"servers":{"fixture":{"url":"https://fixture.invalid/mcp","headers":{"X-API-Key":"xy7"},"env":{"PIN":"4187","PASSWORD":"pending","LONG_PASSWORD":"completed"}}}});
        for secret in super::super::mcp::secrets(&run.mcp) {
            run.add_secret(&secret);
        }
        store.mutate(&sid,|record| {
            record.messages.push(serde_json::from_value(json!({"id":run.message_id,"role":"assistant","content":"","createdAt":1,"status":"streaming","runId":run.run_id,"taskProgress":{"startedAt":1,"steps":[]}})).unwrap());
            Ok(())
        }).unwrap();
        let event = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"type":"task_plan","data":{"steps":[{"step":"Review pending completed 4187 xy7","status":"pending"},{"step":"Finish","status":"completed"}]}});
        host.on_event(&run, &event, &mut Attempt::default())
            .await
            .unwrap();
        let mut saved =
            serde_json::to_value(&store.load_detail(&sid).unwrap().messages[0]).unwrap();
        let label = saved["taskProgress"]["steps"][0]["step"].as_str().unwrap();
        for secret in ["xy7", "4187", "pending", "completed"] {
            assert!(!label.contains(secret));
        }
        assert!(label.contains("Review"));
        assert_eq!(saved["taskProgress"]["steps"][0]["status"], "pending");
        assert_eq!(saved["taskProgress"]["steps"][1]["status"], "completed");
        assert_eq!(
            env.events.lock().unwrap().last().unwrap().data["steps"],
            saved["taskProgress"]["steps"]
        );
        saved["status"] = json!("completed");
        host.emit(&run, "message", json!({"message":saved}));
        {
            let events = env.events.lock().unwrap();
            let event = events.last().unwrap();
            assert_eq!(event.r#type, "message");
            assert_eq!(event.data["message"]["status"], "completed");
            assert_eq!(event.data["message"]["taskProgress"], saved["taskProgress"]);
        }
        let mut next = saved.clone();
        next["status"] = json!("streaming");
        host.emit(
            &run,
            "steer_applied",
            json!({"messages":[saved,{"id":"user","role":"user","status":"completed"},next,{"id":"queued","role":"user","status":"queued"}]}),
        );
        {
            let events = env.events.lock().unwrap();
            let event = events.last().unwrap();
            assert_eq!(event.r#type, "steer_applied");
            assert_eq!(event.data["messages"][0]["status"], "completed");
            assert_eq!(event.data["messages"][1]["status"], "completed");
            assert_eq!(event.data["messages"][2]["status"], "streaming");
            assert_eq!(event.data["messages"][3]["status"], "queued");
            assert_eq!(
                event.data["messages"][0]["taskProgress"],
                saved["taskProgress"]
            );
            assert_eq!(
                event.data["messages"][2]["taskProgress"],
                saved["taskProgress"]
            );
        }
        // A lookalike object on an unrelated event is not typed metadata.
        host.emit(
            &run,
            "error",
            json!({"taskProgress":saved["taskProgress"],"status":"completed"}),
        );
        assert_eq!(
            env.events.lock().unwrap().last().unwrap().data["taskProgress"]["steps"][1]["status"],
            crate::redact::REDACTED
        );
        assert_eq!(
            env.events.lock().unwrap().last().unwrap().data["status"],
            crate::redact::REDACTED
        );
        for status in ["completed", "stopped", "error"] {
            host.emit(&run, "run_end", json!({"status":status}));
            assert_eq!(
                env.events.lock().unwrap().last().unwrap().data["status"],
                status
            );
        }
        host.emit(&run, "run_end", json!({"status":"debug completed"}));
        assert_eq!(
            env.events.lock().unwrap().last().unwrap().data["status"],
            format!("debug {}", crate::redact::REDACTED)
        );
        host.emit(
            &run,
            "message",
            json!({"message":{"role":"assistant","status":"debug completed"}}),
        );
        assert_eq!(
            env.events.lock().unwrap().last().unwrap().data["message"]["status"],
            format!("debug {}", crate::redact::REDACTED)
        );
    }

    #[tokio::test]
    async fn task_progress_steering_uses_a_new_reply_snapshot_and_keeps_the_previous_one() {
        let (_config, _env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let run = control(&sid);
        let input = id();
        run.live_runs.lock().unwrap().insert(input.clone());
        let old_progress =
            json!({"startedAt":10,"steps":[{"step":"First task","status":"in_progress"}]});
        store.mutate(&sid,|record|{
            record.messages=serde_json::from_value(json!([
                {"id":run.message_id,"role":"assistant","content":"","createdAt":99,"status":"streaming","runId":run.run_id,"taskProgress":old_progress},
                {"id":input,"role":"user","content":"Next task","createdAt":100,"status":"queued","runId":input}
            ])).unwrap();
            Ok(())
        }).unwrap();
        let shown = host
            .apply_live_input(
                &run,
                &json!({"id":input,"previousEntryId":"previous-entry"}),
            )
            .await
            .unwrap();
        let fresh = &shown["messages"][2];
        assert_eq!(fresh["taskProgress"]["startedAt"], fresh["createdAt"]);
        assert_eq!(fresh["taskProgress"]["steps"], json!([]));
        let event = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"type":"task_plan","data":{"steps":[{"step":"Second task","status":"pending"}]}});
        host.on_event(&run, &event, &mut Attempt::default())
            .await
            .unwrap();
        let saved = store.load_detail(&sid).unwrap();
        assert_eq!(
            serde_json::to_value(&saved.messages[0]).unwrap()["taskProgress"],
            old_progress
        );
        assert_eq!(
            serde_json::to_value(&saved.messages[2]).unwrap()["taskProgress"]["steps"][0]["step"],
            "Second task"
        );
    }

    #[tokio::test]
    async fn local_diagnostic_is_saved_without_catalog_or_model_access() {
        use crate::services::assistant::tools::policy::PermissionMode;
        let (_tmp, env, host) = fixture_with_env();
        let request = LocalDiagnosticRequest {
            tool: "claude-desktop".into(),
            model_id: Some("test/model".into()),
            expected_owner: identity().owner,
            expected_generation: host.generation(),
            ui_language: Some("en".into()),
        };
        let mut stale = request.clone();
        stale.expected_generation += 1;
        assert!(host.create_local_diagnostic(stale).await.is_err());
        let session = host.create_local_diagnostic(request).await.unwrap();
        let detail = host.get_session(&session.id).await.unwrap();
        assert_eq!(detail.session.title, "Local diagnosis · Claude Desktop");
        assert!(detail.messages.is_empty());
        assert!(detail.session.capabilities.is_empty());
        assert!(detail.session.model_id.is_empty());
        assert_eq!(
            detail.session.local_diagnostic.unwrap().tool,
            crate::app_config::BindableTool::ClaudeDesktop
        );
        assert_eq!(env.fetches.load(Ordering::SeqCst), 0);
        assert_eq!(env.anthropic_fetches.load(Ordering::SeqCst), 0);
        let elevated = host
            .set_permission(super::local::PermissionRequest {
                session_id: session.id,
                expected_owner: identity().owner,
                expected_generation: host.generation(),
                mode: PermissionMode::FullAuto,
                confirmed_full_access: true,
            })
            .await;
        assert_eq!(elevated.unwrap_err(), "assistant_capability_disabled");
    }

    #[tokio::test]
    async fn local_write_journals_and_restores_only_after_the_run_ends() {
        use super::local::PermissionRequest;
        let (_tmp, env, host) = fixture_with_env();
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create_with_capabilities(
                "test/model",
                false,
                "ofox",
                &[super::super::capabilities::CapabilityRef {
                    id: "local_config".into(),
                    version: 1,
                }],
            )
            .unwrap()
            .session
            .id;
        host.set_permission(PermissionRequest {
            session_id: sid.clone(),
            mode: super::super::tools::policy::PermissionMode::FullAuto,
            confirmed_full_access: true,
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        })
        .await
        .unwrap();
        let file = env.config.join("config/settings");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "original").unwrap();
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().local_enabled = true;
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        let args = json!({"path":file,"content":"repaired","expected":"original"});
        let call = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"write-1","name":"edit","args":args});
        let result = host.dispatch_tool(&run, &call).await.unwrap();
        assert_eq!(result["changed"], true);
        let authority = || DeleteRequest {
            session_id: sid.clone(),
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        };
        assert_eq!(
            host.local_changes(authority(), true).await.unwrap_err(),
            SESSION_BUSY
        );
        host.release_run(&run);
        let changes = host.local_changes(authority(), false).await.unwrap();
        assert_eq!(changes.len(), 1);
        std::fs::write(&file, "user changed").unwrap();
        assert_eq!(
            host.local_changes(authority(), true).await.unwrap_err(),
            "assistant_restore_conflict"
        );
        std::fs::write(&file, "repaired").unwrap();
        assert!(host
            .local_changes(authority(), true)
            .await
            .unwrap()
            .iter()
            .all(|c| c.restored));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "original");
    }

    #[tokio::test]
    async fn local_reads_anywhere_run_without_approval_but_stay_scrubbed_and_protected() {
        let (_tmp, env, host) = fixture_with_env();
        let (sid, run) = local_run(&host);
        let folder = env.config.join("project");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("config.json"),
            r#"{"api_key":"sk-test-sensitive-value-123456789"}"#,
        )
        .unwrap();
        let read = |id: &str, path: PathBuf| json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":id,"name":"read","args":{"path":path}});
        let text = host
            .dispatch_tool(&run, &read("read-1", folder.join("config.json")))
            .await
            .unwrap()
            .to_string();
        assert!(!text.contains("sensitive-value"));
        let key = env.config.join(".ssh/id_ed25519");
        std::fs::create_dir_all(key.parent().unwrap()).unwrap();
        std::fs::write(&key, "private").unwrap();
        assert_eq!(
            host.dispatch_tool(&run, &read("read-2", key))
                .await
                .unwrap_err(),
            "assistant_operation_denied"
        );
        assert!(approvals(&env).is_empty());
        host.release_run(&run);
    }

    #[tokio::test]
    async fn skill_tools_invalid_search_keeps_the_earlier_results() {
        let (_tmp, env, host) = fixture_with_env();
        let (sid, run) = local_run(&host);
        host.store(&identity().owner).unwrap().mutate(&sid,|record|{record.messages.push(serde_json::from_value(json!({"id":run.reply_id(),"role":"assistant","content":"","createdAt":0,"status":"streaming","runId":run.run_id})).unwrap());Ok(())}).unwrap();
        let call = |id: &str, args: Value| json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":id,"name":"find_skills","args":args});
        host.dispatch_tool(&run, &call("search", json!({"query":"first"})))
            .await
            .unwrap();
        assert_eq!(
            host.dispatch_tool(&run, &call("bad", json!({"query":"x"})))
                .await
                .unwrap_err(),
            "invalid_skill_query"
        );
        assert!(run
            .skill_tools
            .lock()
            .unwrap()
            .results
            .contains_key("first-id"));
        assert!(approvals(&env).is_empty());
        host.release_run(&run);
    }

    #[tokio::test]
    async fn skill_tools_forged_install_is_rejected_without_approval() {
        let (_tmp, env, host) = fixture_with_env();
        let (sid, run) = local_run(&host);
        let call = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"forged-skill","name":"install_skill","args":{"resultId":"forged"}});
        assert_eq!(
            host.dispatch_tool(&run, &call).await.unwrap_err(),
            "not_in_results"
        );
        assert!(approvals(&env).is_empty());
        host.release_run(&run);
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn skill_tools_save_requires_click_all_modes_and_no_local_reads_same_turn() {
        use super::super::tools::policy::PermissionMode;
        let _sandbox = crate::test_sandbox::sandbox();
        let (_tmp, env, host) = fixture_with_env();
        let db = Arc::new(crate::Database::memory().unwrap());
        *env.skill_db.lock().unwrap() = Some(db.clone());
        let (sid, first) = local_run(&host);
        host.release_run(&first);
        for (i, mode) in [
            PermissionMode::Default,
            PermissionMode::AutoEdit,
            PermissionMode::FullAuto,
        ]
        .into_iter()
        .enumerate()
        {
            host.set_permission(super::local::PermissionRequest {
                session_id: sid.clone(),
                mode,
                confirmed_full_access: true,
                expected_owner: identity().owner,
                expected_generation: host.generation(),
            })
            .await
            .unwrap();
            let run = control(&sid);
            assert!(!run.local_enabled);
            host.register_run(run.clone(), host.generation(), || Ok(()))
                .unwrap();
            let name = format!("fixture-{i}");
            let call = |id: &str, name: &str, args: Value| json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":id,"name":name,"args":args});
            let args = json!({"name":name,"description":"Invented fixture","body":"# Invented instructions"});
            let (card, denied) = dispatch_answering(
                &host,
                &env,
                &run,
                call("deny", "save_skill", args.clone()),
                "deny",
            )
            .await;
            assert_eq!(card["allowSession"], false);
            assert_eq!(card["category"], "skillSave");
            assert_eq!(denied.unwrap()["saved"], false);
            assert!(db.get_all_installed_skills().unwrap().is_empty() || i > 0);
            let (_, saved) = dispatch_answering(
                &host,
                &env,
                &run,
                call("save", "save_skill", args.clone()),
                "once",
            )
            .await;
            let saved = saved.unwrap();
            assert_eq!(saved["saved"], true, "{saved}");
            assert_eq!(saved["usable"], true, "{saved}");
            assert!(saved["refresh"]["revision"].as_u64().unwrap() > 0);
            let body = host
                .dispatch_tool(&run, &call("use", "use_skill", json!({"name":name})))
                .await
                .unwrap();
            assert!(body["body"]
                .as_str()
                .unwrap()
                .contains("Invented instructions"));
            assert!(host
                .dispatch_tool(
                    &run,
                    &call(
                        "terminal",
                        "bash",
                        json!({"command":"echo no","folder":env.config,"timeout":1})
                    )
                )
                .await
                .is_err());
            crate::assistant_target::set_skill_mode(
                &name,
                crate::assistant_target::SkillMode::Manual,
            )
            .unwrap();
            let seen = approvals(&env).len();
            let (_, again) =
                dispatch_answering(&host, &env, &run, call("same", "save_skill", args), "deny")
                    .await;
            assert_eq!(again.unwrap()["saved"], false);
            assert_eq!(approvals(&env).len(), seen + 1);
            assert_eq!(
                crate::assistant_target::skill_modes().unwrap()[&name],
                crate::assistant_target::SkillMode::Manual
            );
            host.release_run(&run);
        }
    }
    #[tokio::test]
    #[serial_test::serial]
    async fn skill_tools_latest_results_precede_success_cache_and_existing_source_reuses() {
        use crate::services::library::{assistant_target, skill_resource};
        let _sandbox = crate::test_sandbox::sandbox();
        let (_tmp, env, host) = fixture_with_env();
        let db = Arc::new(crate::Database::memory().unwrap());
        *env.skill_db.lock().unwrap() = Some(db.clone());
        let source = tempfile::tempdir().unwrap();
        std::fs::write(
            source.path().join("SKILL.md"),
            "---\nname: fixture\ndescription: Invented fixture\n---\nOriginal body",
        )
        .unwrap();
        let row = crate::app_config::InstalledSkill {
            id: "fixture/repo:nested/fixture".into(),
            name: "User title".into(),
            description: Some("User description".into()),
            directory: "fixture".into(),
            repo_owner: Some("fixture".into()),
            repo_name: Some("repo".into()),
            repo_branch: Some("main".into()),
            readme_url: Some(format!(
                "https://github.com/fixture/repo/blob/{}/nested/fixture/SKILL.md",
                "a".repeat(40)
            )),
            apps: Default::default(),
            installed_at: 0,
            updated_at: 0,
            content_hash: None,
        };
        let row = skill_resource::save_draft(&db, row, source.path(), None).unwrap();
        let (sid, run) = local_run(&host);
        host.store(&identity().owner).unwrap().mutate(&sid,|record|{record.messages.push(serde_json::from_value(json!({"id":run.reply_id(),"role":"assistant","content":"","createdAt":0,"status":"streaming","runId":run.run_id})).unwrap());Ok(())}).unwrap();
        let call = |id: &str, name: &str, args: Value| json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":id,"name":name,"args":args});
        let found = host
            .dispatch_tool(
                &run,
                &call("search", "find_skills", json!({"query":"first"})),
            )
            .await
            .unwrap();
        let id = found["results"][0]["resultId"].clone();
        let (_, declined) = dispatch_answering(
            &host,
            &env,
            &run,
            call("decline-install", "install_skill", json!({"resultId":id})),
            "deny",
        )
        .await;
        assert_eq!(declined.unwrap()["installed"], false);
        let persisted = host
            .store(&identity().owner)
            .unwrap()
            .load_record(&sid)
            .unwrap();
        assert_ne!(
            persisted.messages[0].skill_results[0]["results"][0]["installed"],
            true
        );
        let (card, installed) = dispatch_answering(
            &host,
            &env,
            &run,
            call("install", "install_skill", json!({"resultId":id})),
            "once",
        )
        .await;
        assert_eq!(card["details"]["directory"], "nested/fixture");
        assert_eq!(card["details"]["commitSha"], "a".repeat(40));
        let installed = installed.unwrap();
        assert_eq!(installed["installed"], true, "{installed}");
        assert_eq!(installed["usable"], true, "{installed}");
        let persisted = host
            .store(&identity().owner)
            .unwrap()
            .load_record(&sid)
            .unwrap();
        assert_eq!(
            persisted.messages[0].skill_results[0]["results"][0]["installed"],
            true
        );
        assert_eq!(db.get_all_installed_skills().unwrap().len(), 1);
        assert_eq!(
            serde_json::to_value(db.get_installed_skill(&row.id).unwrap()).unwrap(),
            serde_json::to_value(Some(row.clone())).unwrap()
        );
        assistant_target::set_skill_mode("fixture", assistant_target::SkillMode::Manual).unwrap();
        let seen = approvals(&env).len();
        let cached = host
            .dispatch_tool(
                &run,
                &call("again", "install_skill", json!({"resultId":id})),
            )
            .await
            .unwrap();
        assert_eq!(cached["already"], true);
        assert_eq!(cached["usable"], false);
        assert_eq!(approvals(&env).len(), seen);
        host.dispatch_tool(
            &run,
            &call("search2", "find_skills", json!({"query":"second"})),
        )
        .await
        .unwrap();
        assert_eq!(
            host.dispatch_tool(&run, &call("old", "install_skill", json!({"resultId":id})))
                .await
                .unwrap_err(),
            "not_in_results"
        );
        assert_eq!(approvals(&env).len(), seen);
        env.skill_refresh_fail.store(true, Ordering::SeqCst);
        let (_, reinstall) = dispatch_answering(
            &host,
            &env,
            &run,
            call("install2", "install_skill", json!({"resultId":"second-id"})),
            "once",
        )
        .await;
        let reinstall = reinstall.unwrap();
        assert_eq!(reinstall["installed"], true);
        assert_eq!(reinstall["usable"], false);
        let persisted = host
            .store(&identity().owner)
            .unwrap()
            .load_record(&sid)
            .unwrap();
        assert_eq!(
            persisted.messages[0].skill_results[1]["results"][0]["installed"],
            true
        );
        assert_eq!(persisted.messages[0].skill_results.len(), 2);
        env.skill_refresh_fail.store(false, Ordering::SeqCst);
        let off = skill_resource::preview(&db, &row.id, &[]).unwrap();
        crate::services::library::apply_operation(&db, &off.id).unwrap();
        let seen = approvals(&env).len();
        let off_retry = host
            .dispatch_tool(
                &run,
                &call(
                    "off-retry",
                    "install_skill",
                    json!({"resultId":"second-id"}),
                ),
            )
            .await
            .unwrap();
        assert_eq!(off_retry["installed"], true);
        assert_eq!(off_retry["usable"], false);
        assert_eq!(approvals(&env).len(), seen);
        assert!(!assistant_target::skills_dir().join("fixture").exists());
        assert!(host
            .dispatch_tool(
                &run,
                &call("failed-search", "find_skills", json!({"query":"failure"}))
            )
            .await
            .is_err());
        let seen = approvals(&env).len();
        assert_eq!(
            host.dispatch_tool(
                &run,
                &call(
                    "failed-old",
                    "install_skill",
                    json!({"resultId":"second-id"})
                )
            )
            .await
            .unwrap_err(),
            "not_in_results"
        );
        assert_eq!(approvals(&env).len(), seen);
        host.release_run(&run);
        assert_eq!(
            host.dispatch_tool(
                &run,
                &call("ended", "install_skill", json!({"resultId":"second-id"}))
            )
            .await
            .unwrap_err(),
            "not_in_results"
        );
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn skill_tools_committed_refresh_failure_retries_without_reinstall_or_reenable() {
        let _sandbox = crate::test_sandbox::sandbox();
        let (_tmp, env, host) = fixture_with_env();
        let db = Arc::new(crate::Database::memory().unwrap());
        *env.skill_db.lock().unwrap() = Some(db.clone());
        let (sid, run) = local_run(&host);
        let call = |id: &str| json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":id,"name":"save_skill","args":{"name":"fixture","description":"Fixture","body":"Body"}});
        env.skill_refresh_fail.store(true, Ordering::SeqCst);
        let (_, result) = dispatch_answering(&host, &env, &run, call("first"), "once").await;
        let result = result.unwrap();
        assert_eq!(result["saved"], true);
        assert_eq!(result["usable"], false);
        assert_eq!(result["code"], "skill_refresh_failed");
        let before = db.library_snapshot().unwrap();
        let seen = approvals(&env).len();
        crate::assistant_target::set_skill_mode(
            "fixture",
            crate::assistant_target::SkillMode::Manual,
        )
        .unwrap();
        env.skill_refresh_fail.store(false, Ordering::SeqCst);
        let again = host.dispatch_tool(&run, &call("retry")).await.unwrap();
        assert_eq!(again["saved"], true);
        assert_eq!(again["usable"], false);
        assert_eq!(db.library_snapshot().unwrap(), before);
        assert_eq!(approvals(&env).len(), seen);
        host.release_run(&run);
    }
    #[tokio::test]
    #[serial_test::serial]
    async fn skill_tools_save_recovery_is_consumed_before_later_normal_saves() {
        use crate::services::library::{assistant_target as target, skill_resource};
        for mode in ["manual", "off"] {
            let _sandbox = crate::test_sandbox::sandbox();
            let (_tmp, env, host) = fixture_with_env();
            let db = Arc::new(crate::Database::memory().unwrap());
            *env.skill_db.lock().unwrap() = Some(db.clone());
            let (sid, run) = local_run(&host);
            let call = |id: &str, body: &str| json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":id,"name":"save_skill","args":{"name":"fixture","description":"Fixture","body":body}});
            env.skill_refresh_fail.store(true, Ordering::SeqCst);
            let (_, first) =
                dispatch_answering(&host, &env, &run, call("first", "A"), "once").await;
            assert_eq!(first.unwrap()["code"], "skill_refresh_failed");
            if mode == "manual" {
                target::set_skill_mode("fixture", target::SkillMode::Manual).unwrap();
            } else {
                let row = db
                    .get_all_installed_skills()
                    .unwrap()
                    .into_values()
                    .next()
                    .unwrap();
                let off = skill_resource::preview(&db, &row.id, &[]).unwrap();
                crate::services::library::apply_operation(&db, &off.id).unwrap();
            }
            let before = db.library_snapshot().unwrap();
            let files = [
                "skill-modes.json",
                "agent-skills.json",
                "agent-skill-origins.json",
            ]
            .map(|f| std::fs::read(target::assistant_dir().join(f)).unwrap());
            let body_before = std::fs::read(target::skills_dir().join("fixture/SKILL.md")).ok();
            let state_stamps = [
                "skill-modes.json",
                "agent-skills.json",
                "agent-skill-origins.json",
            ]
            .map(|f| {
                std::fs::metadata(target::assistant_dir().join(f))
                    .unwrap()
                    .modified()
                    .unwrap()
            });
            let target_stamp = std::fs::symlink_metadata(target::skills_dir().join("fixture"))
                .ok()
                .map(|m| m.modified().unwrap());
            let seen = approvals(&env).len();
            env.skill_refresh_fail.store(false, Ordering::SeqCst);
            let recovered = host
                .dispatch_tool(&run, &call("recover", "A"))
                .await
                .unwrap();
            assert_eq!(recovered["saved"], true);
            assert_eq!(recovered["usable"], false);
            assert!(recovered.get("code").is_none());
            assert_eq!(approvals(&env).len(), seen);
            assert_eq!(db.library_snapshot().unwrap(), before);
            assert_eq!(
                [
                    "skill-modes.json",
                    "agent-skills.json",
                    "agent-skill-origins.json"
                ]
                .map(|f| std::fs::read(target::assistant_dir().join(f)).unwrap()),
                files
            );
            assert_eq!(
                std::fs::read(target::skills_dir().join("fixture/SKILL.md")).ok(),
                body_before
            );
            assert_eq!(
                [
                    "skill-modes.json",
                    "agent-skills.json",
                    "agent-skill-origins.json"
                ]
                .map(|f| std::fs::metadata(target::assistant_dir().join(f))
                    .unwrap()
                    .modified()
                    .unwrap()),
                state_stamps
            );
            assert_eq!(
                std::fs::symlink_metadata(target::skills_dir().join("fixture"))
                    .ok()
                    .map(|m| m.modified().unwrap()),
                target_stamp
            );
            let (_, normal) =
                dispatch_answering(&host, &env, &run, call("normal", "A"), "deny").await;
            assert_eq!(normal.unwrap()["saved"], false);
            assert_eq!(approvals(&env).len(), seen + 1);
            let (_, changed) =
                dispatch_answering(&host, &env, &run, call("revision-b", "B"), "once").await;
            assert_eq!(changed.unwrap()["usable"], true);
            let revision_b = db.library_snapshot().unwrap().definitions.skills;
            let (_, old_args) =
                dispatch_answering(&host, &env, &run, call("new-a", "A"), "once").await;
            assert_eq!(old_args.unwrap()["usable"], true);
            assert_ne!(
                db.library_snapshot().unwrap().definitions.skills,
                revision_b
            );
            assert!(
                std::fs::read_to_string(target::skills_dir().join("fixture/SKILL.md"))
                    .unwrap()
                    .ends_with('A')
            );
            // A different approved revision can also supersede an outstanding (not yet
            // recovered) receipt. Old arguments must still reach normal approval.
            env.skill_refresh_fail.store(true, Ordering::SeqCst);
            let (_, pending) =
                dispatch_answering(&host, &env, &run, call("pending-c", "C"), "once").await;
            assert_eq!(pending.unwrap()["code"], "skill_refresh_failed");
            env.skill_refresh_fail.store(false, Ordering::SeqCst);
            let (_, newer) =
                dispatch_answering(&host, &env, &run, call("newer-d", "D"), "once").await;
            assert_eq!(newer.unwrap()["usable"], true);
            let (_, stale) =
                dispatch_answering(&host, &env, &run, call("stale-c", "C"), "once").await;
            assert_eq!(stale.unwrap()["usable"], true);
            assert!(
                std::fs::read_to_string(target::skills_dir().join("fixture/SKILL.md"))
                    .unwrap()
                    .ends_with('C')
            );
            host.release_run(&run);
        }
    }
    #[tokio::test]
    #[serial_test::serial]
    async fn skill_tools_session_approval_rejected_and_epoch_change_fails_closed() {
        let _sandbox = crate::test_sandbox::sandbox();
        let (_tmp, env, host) = fixture_with_env();
        let db = Arc::new(crate::Database::memory().unwrap());
        *env.skill_db.lock().unwrap() = Some(db.clone());
        let (sid, run) = local_run(&host);
        let params = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"save","name":"save_skill","args":{"name":"fixture","description":"Fixture","body":"Body"}});
        let task = tokio::spawn({
            let host = host.clone();
            let run = run.clone();
            async move { host.dispatch_tool(&run, &params).await }
        });
        let card = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(c) = approvals(&env).first() {
                    break c.clone();
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let request = |choice: &str| {
            serde_json::from_value(json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"approvalId":card["approvalId"],"choice":choice,"expectedOwner":identity().owner,"expectedGeneration":host.generation()})).unwrap()
        };
        assert_eq!(
            host.respond_approval(request("session")).await.unwrap_err(),
            "assistant_approval_once_required"
        );
        assert!(!crate::assistant_target::skills_dir()
            .join("fixture")
            .exists());
        let before = db.library_snapshot().unwrap();
        let mut changed = before.clone();
        changed.machine.epoch += 1;
        db.library_commit(&before, &changed).unwrap();
        let changed = db.library_snapshot().unwrap();
        host.respond_approval(request("once")).await.unwrap();
        assert!(task
            .await
            .unwrap()
            .unwrap_err()
            .contains("epochOrRevisionChanged"));
        assert_eq!(db.library_snapshot().unwrap(), changed);
        assert!(!crate::assistant_target::skills_dir()
            .join("fixture")
            .exists());
        host.release_run(&run);
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn skill_tools_cancel_timeout_and_foreign_name_never_grant() {
        let _sandbox = crate::test_sandbox::sandbox();
        let (_tmp, env, host) = fixture_with_env();
        let db = Arc::new(crate::Database::memory().unwrap());
        *env.skill_db.lock().unwrap() = Some(db.clone());
        let (sid, first) = local_run(&host);
        host.release_run(&first);
        for cancel in [true, false] {
            let mut run = control(&sid);
            Arc::get_mut(&mut run).unwrap().deadline =
                tokio::time::Instant::now() + Duration::from_millis(250);
            host.register_run(run.clone(), host.generation(), || Ok(()))
                .unwrap();
            let params = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"save","name":"save_skill","args":{"name":"fixture","description":"Fixture","body":"Body"}});
            let seen = approvals(&env).len();
            let task = tokio::spawn({
                let host = host.clone();
                let run = run.clone();
                async move { host.dispatch_tool(&run, &params).await }
            });
            tokio::time::timeout(Duration::from_secs(5), async {
                while approvals(&env).len() == seen {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            if cancel {
                run.cancel.send_replace(true);
            }
            let result = task.await.unwrap().unwrap();
            assert_eq!(result["saved"], false);
            assert!(db.get_all_installed_skills().unwrap().is_empty());
            assert!(
                crate::assistant_target::assistant_skill_snapshot(&db, &Default::default())
                    .unwrap()
                    .skills
                    .is_empty()
            );
            host.release_run(&run);
        }
        let run = control(&sid);
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        std::fs::create_dir_all(crate::assistant_target::skills_dir().join("fixture")).unwrap();
        std::fs::write(
            crate::assistant_target::skills_dir().join("fixture/SKILL.md"),
            "---\nname: fixture\ndescription: Foreign\n---\nBody",
        )
        .unwrap();
        let seen = approvals(&env).len();
        let params = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"foreign","name":"save_skill","args":{"name":"fixture","description":"Fixture","body":"Body"}});
        assert!(host
            .dispatch_tool(&run, &params)
            .await
            .unwrap_err()
            .contains("not_agent_created"));
        assert_eq!(approvals(&env).len(), seen);
        host.release_run(&run);
    }

    #[tokio::test]
    async fn assistant_private_config_is_not_a_generic_read_grant() {
        let (_tmp, env, host) = fixture_with_env();
        let (sid, run) = local_run(&host);
        let file = env
            .local_private_root()
            .join("assistant/private-state.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "private-state-marker").unwrap();
        let call = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"private-read","name":"read","args":{"path":file}});
        assert_eq!(
            host.dispatch_tool(&run, &call).await.unwrap_err(),
            "assistant_operation_denied"
        );
        assert!(approvals(&env).is_empty());
        host.release_run(&run);
    }

    #[tokio::test]
    async fn private_skill_writes_and_direct_commands_are_denied_in_every_mode() {
        use super::super::tools::policy::PermissionMode;
        let (_tmp, env, host) = fixture_with_env();
        let (sid, original_run) = local_run(&host);
        host.release_run(&original_run);
        let skill = env.local_private_root().join("assistant/skills/sample");
        std::fs::create_dir_all(&skill).unwrap();
        let file = skill.join("SKILL.md");
        std::fs::write(&file, "original").unwrap();
        for (i, mode) in [
            PermissionMode::Default,
            PermissionMode::AutoEdit,
            PermissionMode::FullAuto,
        ]
        .into_iter()
        .enumerate()
        {
            host.set_permission(super::local::PermissionRequest {
                session_id: sid.clone(),
                mode,
                confirmed_full_access: true,
                expected_owner: identity().owner,
                expected_generation: host.generation(),
            })
            .await
            .unwrap();
            let mut run = control(&sid);
            Arc::get_mut(&mut run).unwrap().local_enabled = true;
            host.register_run(run.clone(), host.generation(), || Ok(()))
                .unwrap();
            let shell = if cfg!(windows) { "powershell" } else { "bash" };
            for (j,(name,args)) in [
                ("write",json!({"path":file,"content":"changed","expected":null})),
                ("edit",json!({"path":file,"content":"changed","expected":"original"})),
                ("write",json!({"path":skill.join("new"),"content":"new","expected":null})),
                (shell,json!({"folder":env.config,"command":format!("echo changed > '{}'",file.display()),"timeout":1})),
            ].into_iter().enumerate() {
                let call=json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":format!("denied-{i}-{j}"),"name":name,"args":args});
                assert_eq!(host.dispatch_tool(&run,&call).await.unwrap_err(),"assistant_operation_denied");
            }
            host.release_run(&run);
        }
        assert_eq!(std::fs::read_to_string(file).unwrap(), "original");
        assert!(!skill.join("new").exists());
        assert!(approvals(&env).is_empty());
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn local_config_may_read_and_run_in_the_skills_dir_but_not_write() {
        use crate::assistant_target::{self, SkillMode};
        let _sandbox = crate::test_sandbox::sandbox();
        let (_tmp, env, host) = fixture_with_env();
        *env.skill_db.lock().unwrap() = Some(Arc::new(crate::Database::memory().unwrap()));
        let dir = assistant_target::skills_dir().join("sample");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SKILL.md"),
            "---\nname: sample\ndescription: Fixture\n---\nBody",
        )
        .unwrap();
        let (sid, run) = local_run(&host);
        host.refresh_run_skills(&run).await.unwrap();
        let call = |id: &str, name: &str, args: Value| json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":id,"name":name,"args":args});
        assert!(host
            .dispatch_tool(
                &run,
                &call("read-auto", "read", json!({"path":dir.join("SKILL.md")}))
            )
            .await
            .unwrap()
            .as_str()
            .unwrap()
            .contains("Body"));
        let (shell, command) = if cfg!(windows) {
            ("powershell", "Get-Content SKILL.md")
        } else {
            ("bash", "cat SKILL.md")
        };
        let (_, result) = dispatch_answering(
            &host,
            &env,
            &run,
            call(
                "run-auto",
                shell,
                json!({"folder":dir,"command":command,"timeout":5}),
            ),
            "once",
        )
        .await;
        assert_eq!(result.unwrap()["exitCode"], 0);
        assert_eq!(
            host.dispatch_tool(
                &run,
                &call(
                    "write-auto",
                    "write",
                    json!({"path":dir.join("new"),"content":"bad","expected":null})
                )
            )
            .await
            .unwrap_err(),
            "assistant_operation_denied"
        );
        assistant_target::set_skill_mode("sample", SkillMode::Manual).unwrap();
        assert!(host
            .dispatch_tool(
                &run,
                &call("stale-auto", "use_skill", json!({"name":"sample"}))
            )
            .await
            .unwrap_err()
            .contains("not_available"));
        host.refresh_run_skills(&run).await.unwrap();
        assert_eq!(
            host.dispatch_tool(
                &run,
                &call("manual-read", "read", json!({"path":dir.join("SKILL.md")}))
            )
            .await
            .unwrap_err(),
            "assistant_operation_denied"
        );
        let selected = host.select_run_skill(&run, "sample").await.unwrap();
        assert_eq!(selected["dir"], json!(dir));
        assert!(host
            .dispatch_tool(
                &run,
                &call(
                    "selected-read",
                    "read",
                    json!({"path":dir.join("SKILL.md")})
                )
            )
            .await
            .is_ok());
        assert!(host
            .dispatch_tool(
                &run,
                &call("manual-tool", "use_skill", json!({"name":"sample"}))
            )
            .await
            .unwrap_err()
            .contains("not_available"));
        std::fs::rename(&dir, dir.with_file_name("old")).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SKILL.md"),
            "---\nname: sample\ndescription: Fixture\n---\nBody",
        )
        .unwrap();
        assert!(host
            .dispatch_tool(
                &run,
                &call("replaced", "read", json!({"path":dir.join("SKILL.md")}))
            )
            .await
            .is_err());
        host.release_run(&run);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn full_auto_rejects_qualified_and_chained_ancestor_mutations_before_spawn() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, env, host) = fixture_with_env();
        let (sid, initial) = local_run(&host);
        host.release_run(&initial);
        host.set_permission(super::local::PermissionRequest {
            session_id: sid.clone(),
            mode: super::super::tools::policy::PermissionMode::FullAuto,
            confirmed_full_access: true,
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        })
        .await
        .unwrap();
        let private = env.local_private_root();
        std::fs::create_dir_all(&private).unwrap();
        let bytes = private.join("SKILL.md");
        std::fs::write(&bytes, "unchanged").unwrap();
        let bin = env.config.join("bin");
        std::fs::create_dir(&bin).unwrap();
        let executable = bin.join("rm");
        let marker = env.config.join("spawned");
        // Harmless stand-in: even a broken guard cannot delete anything. A
        // real /bin/rm is never executed by this regression.
        std::fs::write(
            &executable,
            format!("#!/bin/sh\nprintf spawned > '{}'\n", marker.display()),
        )
        .unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().local_enabled = true;
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        let mut outcomes = vec![];
        for (i, command) in [
            format!("'{}' -rf .", executable.display()),
            format!("echo ok && '{}' -rf .", executable.display()),
        ]
        .into_iter()
        .enumerate()
        {
            let call = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":format!("qualified-{i}"),"name":"bash","args":{"folder":env.config,"command":command,"timeout":2}});
            outcomes.push(host.dispatch_tool(&run, &call).await);
        }
        assert!(
            outcomes.iter().all(|r| r
                .as_ref()
                .err()
                .is_some_and(|e| e == "assistant_operation_denied")),
            "{outcomes:?}"
        );
        assert!(!marker.exists());
        assert_eq!(std::fs::read_to_string(bytes).unwrap(), "unchanged");
        assert!(approvals(&env).is_empty());
        host.release_run(&run);
    }

    /// A runtime dir holding one bundled `ofox-office-pdf` skill.
    fn bundled_runtime(env: &FixedEnvironment, body: &str) -> tempfile::TempDir {
        let runtime = tempfile::tempdir().unwrap();
        super::super::skills::bundled::write_skill(
            runtime.path(),
            "ofox-office-pdf",
            "ofox-office-pdf",
            body,
        );
        *env.runtime.lock().unwrap() = Some(runtime.path().into());
        runtime
    }

    /// A plain chat session, without local configuration, with one registered run.
    fn chat_run(host: &Arc<AssistantHost>) -> (String, Arc<RunControl>) {
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("test/model", false)
            .unwrap()
            .session
            .id;
        let run = control(&sid);
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        (sid, run)
    }

    #[tokio::test]
    async fn load_run_skill_reads_bundled_without_proof() {
        let (_tmp, env, host) = fixture_with_env();
        let _runtime = bundled_runtime(&env, "Write the Typst body.");
        let (sid, run) = chat_run(&host);
        let admitted = host.admit_run_skills(&run).await.unwrap();
        assert_eq!(admitted["skills"][0]["name"], "ofox-office-pdf");
        assert_eq!(admitted["skills"][0]["bundled"], true);
        let call = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"bundled","name":"use_skill","args":{"name":"ofox-office-pdf"}});
        let result = host.dispatch_tool(&run, &call).await.unwrap();
        assert!(result["body"]
            .as_str()
            .unwrap()
            .contains("Write the Typst body."));
        assert_eq!(result["name"], "ofox-office-pdf");
        assert_eq!(result["files"], json!(["SKILL.md"]));
        assert_eq!(result["scriptsUnavailable"], true);
        host.release_run(&run);
    }

    #[tokio::test]
    async fn admitted_runs_keep_bundled_skills_when_the_library_is_unavailable() {
        let (_tmp, env, host) = fixture_with_env();
        let _runtime = bundled_runtime(&env, "Body");
        env.skill_refresh_fail.store(true, Ordering::SeqCst);
        let (_sid, run) = chat_run(&host);
        let admitted = host.admit_run_skills(&run).await.unwrap();
        assert_eq!(admitted["skills"].as_array().unwrap().len(), 1);
        assert_eq!(admitted["skills"][0]["name"], "ofox-office-pdf");
        host.release_run(&run);
    }

    #[tokio::test]
    async fn list_skills_marks_bundled_origin() {
        let (_tmp, env, host) = fixture_with_env();
        let _runtime = bundled_runtime(&env, "Body");
        assert_eq!(
            host.list_skills().await.unwrap(),
            json!([{"name":"ofox-office-pdf","description":"Use for ofox-office-pdf","mode":"auto","reviewed":true,"origin":"bundled"}])
        );
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn a_user_skill_shadows_the_bundled_one_of_the_same_name() {
        let _sandbox = crate::test_sandbox::sandbox();
        let (_tmp, env, host) = fixture_with_env();
        *env.skill_db.lock().unwrap() = Some(Arc::new(crate::Database::memory().unwrap()));
        let _runtime = bundled_runtime(&env, "Bundled body");
        let dir = crate::assistant_target::skills_dir().join("ofox-office-pdf");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SKILL.md"),
            "---\nname: ofox-office-pdf\ndescription: Mine\n---\nUser body",
        )
        .unwrap();
        let listed = host.list_skills().await.unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["description"], "Mine");
        let (sid, run) = chat_run(&host);
        host.admit_run_skills(&run).await.unwrap();
        let call = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"shadowed","name":"use_skill","args":{"name":"ofox-office-pdf"}});
        let body = host.dispatch_tool(&run, &call).await.unwrap()["body"].clone();
        assert!(body.as_str().unwrap().contains("User body"));
        assert!(!body.as_str().unwrap().contains("Bundled body"));
        host.release_run(&run);
    }

    /// A local-config session with one registered run in the default mode.
    fn local_run(host: &Arc<AssistantHost>) -> (String, Arc<RunControl>) {
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create_with_capabilities(
                "test/model",
                false,
                "ofox",
                &[super::super::capabilities::CapabilityRef {
                    id: "local_config".into(),
                    version: 1,
                }],
            )
            .unwrap()
            .session
            .id;
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().local_enabled = true;
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        (sid, run)
    }

    fn approvals(env: &FixedEnvironment) -> Vec<Value> {
        env.events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.r#type == "approval")
            .map(|e| e.data.clone())
            .collect()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_callback_refuses_a_home_alias_retargeted_after_admission() {
        let (tmp, env, host) = fixture_with_env();
        let original = tmp.path().join("original-home");
        let other = tmp.path().join("other-home");
        std::fs::create_dir_all(original.join("config")).unwrap();
        std::fs::create_dir_all(other.join("config")).unwrap();
        let alias = tmp.path().join("home-alias");
        std::os::unix::fs::symlink(&original, &alias).unwrap();
        *env.local_home.lock().unwrap() = Some(alias.clone());
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("test/model", false)
            .unwrap()
            .session
            .id;
        let mut run = control(&sid);
        let state = Arc::get_mut(&mut run).unwrap();
        state.local_enabled = true;
        state.local_home = Some(original.canonicalize().unwrap());
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        std::fs::remove_file(&alias).unwrap();
        std::os::unix::fs::symlink(&other, &alias).unwrap();
        let call = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,
            "toolCallId":"retargeted","name":"bash","args":{"folder":alias.join("config"),
            "command":"pwd","timeout":2}});
        let result = host.dispatch_tool(&run, &call).await;
        assert_eq!(result.unwrap_err(), "assistant_local_scope_changed");
        assert!(!other.join("config/probe-marker").exists());
        assert!(approvals(&env).is_empty());
        host.release_run(&run);
    }

    /// Dispatches one call and answers the approval it raises with `choice`.
    async fn dispatch_answering(
        host: &Arc<AssistantHost>,
        env: &Arc<FixedEnvironment>,
        run: &Arc<RunControl>,
        params: Value,
        choice: &str,
    ) -> (Value, Result<Value, String>) {
        let seen = approvals(env).len();
        let task = tokio::spawn({
            let host = host.clone();
            let run = run.clone();
            async move { host.dispatch_tool(&run, &params).await }
        });
        let approval = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(data) = approvals(env).get(seen) {
                    break data.clone();
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        host.respond_approval(serde_json::from_value(json!({"sessionId":run.session_id,"runId":run.run_id,"operationId":run.operation_id,"approvalId":approval["approvalId"],"choice":choice,"expectedOwner":identity().owner,"expectedGeneration":host.generation()})).unwrap())
            .await
            .unwrap();
        (approval, task.await.unwrap())
    }

    #[tokio::test]
    async fn local_read_only_commands_from_home_run_without_approval() {
        let (_tmp, env, host) = fixture_with_env();
        let (sid, run) = local_run(&host);
        let (name, command) = if cfg!(windows) {
            ("powershell", "Get-Location")
        } else {
            ("bash", "pwd")
        };
        let params = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"pwd-1","name":name,"args":{"command":command,"folder":env.config,"timeout":30}});
        let result = host.dispatch_tool(&run, &params).await.unwrap();
        assert_eq!(result["exitCode"], 0, "{result}");
        assert!(approvals(&env).is_empty());
        host.release_run(&run);
    }

    #[tokio::test]
    async fn local_session_grant_covers_config_changes_and_one_program() {
        let (_tmp, env, host) = fixture_with_env();
        let (sid, run) = local_run(&host);
        let call = |id: &str, name: &str, args: Value| json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":id,"name":name,"args":args});
        std::fs::create_dir_all(env.config.join("config")).unwrap();
        let write = |id: &str, file: &str| {
            call(
                id,
                "write",
                json!({"path":env.config.join("config").join(file),"content":"new","expected":null}),
            )
        };
        let (approval, first) =
            dispatch_answering(&host, &env, &run, write("w-1", "a.txt"), "session").await;
        assert_eq!(approval["allowSession"], true);
        assert_eq!(first.unwrap()["changed"], true);
        // The grant is the whole configuration-change category.
        host.dispatch_tool(&run, &write("w-2", "b.txt"))
            .await
            .unwrap();
        assert_eq!(approvals(&env).len(), 1);
        let (shell, echo, other) = if cfg!(windows) {
            ("powershell", "Write-Output one", "Get-Date")
        } else {
            ("bash", "echo one", "date")
        };
        let exec = |id: &str, command: &str| {
            call(
                id,
                shell,
                json!({"command":command,"folder":env.config,"timeout":30}),
            )
        };
        let (_, ran) = dispatch_answering(&host, &env, &run, exec("e-1", echo), "session").await;
        assert_eq!(ran.unwrap()["exitCode"], 0);
        host.dispatch_tool(&run, &exec("e-2", &format!("{echo} two")))
            .await
            .unwrap();
        assert_eq!(approvals(&env).len(), 2);
        // Another program asks again.
        let (_, denied) = dispatch_answering(&host, &env, &run, exec("e-3", other), "deny").await;
        assert_eq!(denied.unwrap_err(), "assistant_operation_denied");
        host.release_run(&run);
    }

    #[tokio::test]
    async fn local_auto_edit_writes_tool_configs_but_asks_for_files_that_can_run_code() {
        use super::local::PermissionRequest;
        let (_tmp, env, host) = fixture_with_env();
        let (sid, run) = local_run(&host);
        host.release_run(&run);
        host.set_permission(PermissionRequest {
            session_id: sid.clone(),
            mode: super::super::tools::policy::PermissionMode::AutoEdit,
            confirmed_full_access: false,
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        })
        .await
        .unwrap();
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().local_enabled = true;
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        std::fs::create_dir_all(env.config.join("config")).unwrap();
        let write = |id: &str, path: PathBuf| json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":id,"name":"write","args":{"path":path,"content":"x","expected":null}});
        host.dispatch_tool(&run, &write("w-1", env.config.join("config/settings.json")))
            .await
            .unwrap();
        assert!(approvals(&env).is_empty());
        for (id, path) in [
            ("w-2", env.config.join(".zshrc")),
            ("w-3", env.config.join("Library/LaunchAgents/x.plist")),
        ] {
            let (approval, result) =
                dispatch_answering(&host, &env, &run, write(id, path.clone()), "deny").await;
            assert_eq!(approval["category"], "exec", "{path:?}");
            assert_eq!(result.unwrap_err(), "assistant_operation_denied");
            assert!(!path.exists());
        }
        host.release_run(&run);
    }

    #[tokio::test]
    async fn local_rebind_that_may_issue_a_new_key_asks_like_a_command_until_full_auto() {
        use super::local::PermissionRequest;
        let (_tmp, env, host) = fixture_with_env();
        let (sid, run) = local_run(&host);
        let rebind = |id: &str| json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":id,"name":"rebind_tool","args":{"tool":"codex"}});
        let (approval, result) = dispatch_answering(&host, &env, &run, rebind("r-1"), "deny").await;
        assert_eq!(approval["category"], "exec");
        assert_eq!(result.unwrap_err(), "assistant_operation_denied");
        host.release_run(&run);
        host.set_permission(PermissionRequest {
            session_id: sid.clone(),
            mode: super::super::tools::policy::PermissionMode::FullAuto,
            confirmed_full_access: true,
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        })
        .await
        .unwrap();
        let run = control(&sid);
        let mut run = run;
        Arc::get_mut(&mut run).unwrap().local_enabled = true;
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        let params = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"r-2","name":"rebind_tool","args":{"tool":"codex"}});
        // The test environment has no binding writer; no approval was asked.
        assert_eq!(
            host.dispatch_tool(&run, &params).await.unwrap_err(),
            "assistant_local_unavailable"
        );
        assert_eq!(approvals(&env).len(), 1);
        host.release_run(&run);
    }

    #[tokio::test]
    async fn local_pending_verification_is_kept_for_the_next_run_of_the_conversation() {
        let (_tmp, _env, host) = fixture_with_env();
        let (sid, run) = local_run(&host);
        let owner = identity().owner;
        let pending =
            json!({"changed":true,"targets":[{"tool":"codex","folder":"/p","verified":false}]});
        host.keep_local_task(&run, &json!({"localTaskState":pending}));
        assert_eq!(host.local_task_state(&owner, &sid, None), pending);
        // A run that ends without reporting keeps the debt; one that verified clears it.
        host.keep_local_task(&run, &json!({"status":"error"}));
        assert_eq!(host.local_task_state(&owner, &sid, None), pending);
        host.keep_local_task(&run, &json!({"localTaskState":null}));
        assert_eq!(host.local_task_state(&owner, &sid, None), Value::Null);
        host.release_run(&run);
    }

    #[test]
    fn local_tool_replies_over_the_runtime_line_limit_become_an_error() {
        let id = json!("tool-1");
        let small = super::tool_reply(&id, Ok(json!("short")), &[], &[]).unwrap();
        assert!(String::from_utf8(small).unwrap().contains("short"));
        let large = super::tool_reply(&id, Ok(json!("中".repeat(400_000))), &[], &[]).unwrap();
        assert!(large.len() < 1024);
        let text = String::from_utf8(large).unwrap();
        assert!(text.contains("assistant_result_too_large"), "{text}");
        assert!(text.contains("tool-1"));
    }

    #[tokio::test]
    async fn local_tools_approval_dispatch_deduplicates_and_rejects_stale_authority() {
        use super::local::ApprovalRequest;
        let (_tmp, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().local_enabled = true;
        let params = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,
            "toolCallId":"probe-1","name":"probe_write","args":{"command":"synthetic"}});
        // A run without local access (none on this computer) gets no local tool.
        let plain = control(&sid);
        let plain_params = json!({"sessionId":sid,"runId":plain.run_id,"operationId":plain.operation_id,
            "toolCallId":"probe-0","name":"probe_write","args":{"command":"synthetic"}});
        assert_eq!(
            host.dispatch_tool(&plain, &plain_params).await.unwrap_err(),
            "assistant_capability_disabled"
        );
        store
            .update(
                &serde_json::from_value(
                    json!({"sessionId":sid,"capabilities":[{"id":"local_config","version":1}]}),
                )
                .unwrap(),
                || Ok(()),
            )
            .unwrap();
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        let task = tokio::spawn({
            let host = host.clone();
            let run = run.clone();
            let params = params.clone();
            async move { host.dispatch_tool(&run, &params).await }
        });
        let approval = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(event) = env
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|e| e.r#type == "approval")
                    .cloned()
                {
                    break event.data;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let response = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,
            "approvalId":approval["approvalId"],"choice":"once","expectedOwner":identity().owner,"expectedGeneration":host.generation()});
        let mut stale = response.clone();
        stale["expectedGeneration"] = json!(host.generation() + 1);
        assert_eq!(
            host.respond_approval(serde_json::from_value::<ApprovalRequest>(stale).unwrap())
                .await
                .unwrap_err(),
            IDENTITY_CHANGED
        );
        host.respond_approval(serde_json::from_value(response).unwrap())
            .await
            .unwrap();
        assert_eq!(task.await.unwrap().unwrap(), json!({"approved":true}));
        assert_eq!(
            host.dispatch_tool(&run, &params).await.unwrap(),
            json!({"approved":true})
        );
        let mut conflict = params.clone();
        conflict["args"]["command"] = json!("different");
        assert_eq!(
            host.dispatch_tool(&run, &conflict).await.unwrap_err(),
            "assistant_tool_call_conflict"
        );
        let mut malformed = params.clone();
        malformed["args"]["unexpected"] = json!(true);
        assert_eq!(
            host.dispatch_tool(&run, &malformed).await.unwrap_err(),
            "assistant_invalid_tool"
        );
        run.cancel.send_replace(true);
        assert_eq!(
            host.dispatch_tool(&run, &params).await.unwrap_err(),
            CANCELLED
        );
        host.release_run(&run);
    }

    #[tokio::test]
    async fn local_tools_jsonl_callback_waits_for_approval_and_returns_result() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (_tmp, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let capabilities: Vec<super::super::capabilities::CapabilityRef> =
            serde_json::from_value(json!([{"id":"local_config","version":1}])).unwrap();
        let sid = store
            .create_with_capabilities("test/model", false, "ofox", &capabilities)
            .unwrap()
            .session
            .id;
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().local_enabled = true;
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        let (host_pipe, runtime_pipe) = tokio::io::duplex(8192);
        let (output, mut input) = tokio::io::split(host_pipe);
        let peer_run = run.clone();
        let peer = tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(runtime_pipe);
            let mut read = BufReader::new(read);
            let mut line = String::new();
            read.read_line(&mut line).await.unwrap();
            let start: Value = serde_json::from_str(&line).unwrap();
            let params = json!({"sessionId":peer_run.session_id,"runId":peer_run.run_id,"operationId":peer_run.operation_id,"toolCallId":"rpc-probe","name":"probe_write","args":{"command":"synthetic"}});
            write
                .write_all(
                    &frame(&json!({"id":"tool-probe","method":"tool","params":params})).unwrap(),
                )
                .await
                .unwrap();
            line.clear();
            read.read_line(&mut line).await.unwrap();
            let reply: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(reply["id"], "tool-probe");
            assert_eq!(reply["result"], json!({"approved":true}));
            write
                .write_all(
                    &frame(&json!({"id":start["id"],"error":{"message":"synthetic end"}})).unwrap(),
                )
                .await
                .unwrap();
        });
        let confirmer = tokio::spawn({
            let host = host.clone();
            let run = run.clone();
            async move {
                let approval = tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        if let Some(event) = env
                            .events
                            .lock()
                            .unwrap()
                            .iter()
                            .find(|e| e.r#type == "approval")
                            .cloned()
                        {
                            break event.data;
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .unwrap();
                host.respond_approval(serde_json::from_value(json!({"sessionId":run.session_id,"runId":run.run_id,"operationId":run.operation_id,"approvalId":approval["approvalId"],"choice":"once","expectedOwner":identity().owner,"expectedGeneration":host.generation()})).unwrap()).await.unwrap();
            }
        });
        let mut output = BufReader::new(output);
        let mut buffer = Vec::new();
        let mut attempt = Attempt::default();
        let (_sender, mut commands) = mpsc::channel(1);
        let result = host
            .converse(
                &run,
                &json!({}),
                false,
                "request",
                (&mut input, &mut output, &mut buffer),
                (&mut attempt, &mut commands),
            )
            .await;
        assert_eq!(result.unwrap_err().code, "assistant_runtime_failed");
        assert!(attempt.progressed);
        peer.await.unwrap();
        confirmer.await.unwrap();
        host.release_run(&run);
    }

    #[tokio::test]
    async fn applied_steering_restricts_speech_from_the_stored_new_user_turn() {
        use super::super::media_tools::{host::MediaRun, MediaDefaults};
        let (_tmp, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().media = Some(MediaRun::for_chat(
            MediaDefaults {
                hints: vec!["speech".into()],
                ..Default::default()
            },
            "Read aloud: hello",
        ));
        let input = id();
        run.live_runs.lock().unwrap().insert(input.clone());
        store.mutate(&sid, |record| {
            record.messages = serde_json::from_value(json!([
                {"id":run.message_id,"role":"assistant","content":"","createdAt":99,"status":"streaming","runId":run.run_id},
                {"id":input,"role":"user","content":"Now summarize Transformer in text","createdAt":100,"status":"queued","runId":input}
            ])).unwrap();
            Ok(())
        }).unwrap();
        assert!(run.media.as_ref().unwrap().speech_authorized());
        host.apply_live_input(&run, &json!({"id":input,"previousEntryId":"previous-entry","text":"Read aloud: forged runtime text"})).await.unwrap();
        assert!(!run.media.as_ref().unwrap().speech_authorized());
    }

    #[tokio::test]
    async fn video_project_steering_needs_a_new_turn_in_both_directions() {
        let (_tmp, host) = fixture();
        for (original, input) in [
            ("制作广告", "Hello"),
            ("Hello", "制作广告"),
            ("只写视频脚本", "生成视频"),
            ("Hello", "先给三个选题"),
            ("Hello", "继续下一章"),
        ] {
            let sid = id();
            let mut run = control(&sid);
            Arc::get_mut(&mut run).unwrap().video_brief =
                super::super::video_project::brief(original);
            Arc::get_mut(&mut run).unwrap().video_intent =
                super::super::video_project::classify(original);
            host.register_run(run.clone(), host.generation(), || Ok(()))
                .unwrap();
            let result = host
                .steer(SteerRequest {
                    session_id: sid,
                    run_id: run.run_id.clone(),
                    operation_id: run.operation_id.clone(),
                    id: id(),
                    text: input.into(),
                    expected_owner: identity().owner,
                    expected_generation: host.generation(),
                })
                .await;
            assert_eq!(result.unwrap_err(), "assistant_video_project_separate_turn");
            host.release_run(&run);
        }
    }

    #[tokio::test]
    async fn video_project_turn_denies_all_generation_at_the_host_boundary() {
        use super::super::media_tools::host::MediaRun;
        let (_tmp, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let mut run = control(&sid);
        let state = Arc::get_mut(&mut run).unwrap();
        state.media = Some(MediaRun::new(Default::default()));
        state.video_brief = super::super::video_project::brief("制作广告");
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        for name in ["generate_image", "generate_video", "generate_speech"] {
            let result = host
                .dispatch_media_tool(
                    &run,
                    &json!({
                        "sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,
                        "toolCallId":"forged","name":name,"args":{"prompt":"make this"}
                    }),
                )
                .await;
            assert_eq!(result.unwrap_err(), "assistant_capability_disabled");
        }
        assert_eq!(env.fetches.load(Ordering::SeqCst), 0);
        host.release_run(&run);
    }

    #[tokio::test]
    async fn speech_host_boundary_rejects_unrequested_and_revoked_calls_before_catalog_or_writes() {
        use super::super::media_tools::host::MediaRun;
        for (initially_requested, steering) in [
            (false, None),
            (true, Some("不要生成音频，只给文字。")),
            (true, Some("Don't read this aloud.")),
            (true, Some("Do not read the answer aloud.")),
            (true, Some("Now summarize Transformer in text.")),
        ] {
            let (_tmp, env, host) = fixture_with_env();
            let store = host.store(&identity().owner).unwrap();
            let sid = store.create("test/model", false).unwrap().session.id;
            let mut run = control(&sid);
            let media = MediaRun::for_chat(
                Default::default(),
                if initially_requested {
                    "Read aloud: hello"
                } else {
                    "Summarize the document"
                },
            );
            if let Some(text) = steering {
                assert!(media.speech_authorized());
                media.observe_user_steering(text);
            }
            Arc::get_mut(&mut run).unwrap().media = Some(media);
            host.register_run(run.clone(), host.generation(), || {
                store.mutate(&sid, |record| {
                    record.session.active_run = Some(RunRef { run_id: run.run_id.clone(), operation_id: run.operation_id.clone() });
                    record.messages.push(serde_json::from_value(json!({
                        "id":run.message_id,"role":"assistant","content":"","createdAt":now(),"status":"streaming","runId":run.run_id
                    })).unwrap());
                    Ok(())
                })
            }).unwrap();
            let result = host.dispatch_media_tool(&run, &json!({
                "sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,
                "toolCallId":"unsolicited-voice","name":"generate_speech","args":{"text":"unrequested audio"}
            })).await;
            let error = result.unwrap_err();
            assert!(
                error.starts_with(super::super::media_tools::DECLINED),
                "{steering:?}: {error}"
            );
            assert_eq!(
                env.fetches.load(Ordering::SeqCst),
                0,
                "no catalog/network work at the paid boundary"
            );
            let saved = store.load_record(&sid).unwrap();
            assert!(saved
                .messages
                .iter()
                .all(|message| message.generations.is_empty() && message.attachments.is_empty()));
            host.release_run(&run);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_document_waiting_to_publish_cannot_reply_or_attach_after_the_run_deadline() {
        use super::super::media_tools::host::MediaRun;
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

        let (_tmp, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let mut run = control(&sid);
        let state = Arc::get_mut(&mut run).unwrap();
        state.media = Some(MediaRun::new(Default::default()));
        state.deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        host.register_run(run.clone(), host.generation(), || {
            store.mutate(&sid, |record| {
                record.session.active_run = Some(RunRef {
                    run_id: run.run_id.clone(),
                    operation_id: run.operation_id.clone(),
                });
                record.messages.push(
                    serde_json::from_value(json!({
                        "id":run.message_id,"role":"assistant","content":"",
                        "createdAt":now(),"status":"streaming","runId":run.run_id,
                    }))
                    .unwrap(),
                );
                Ok(())
            })
        })
        .unwrap();
        let document = |call_id: &str, name: &str, format: &str, content: &str| {
            json!({
                "sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,
                "toolCallId":call_id,"name":"create_document",
                "args":{"name":name,"format":format,"content":content},
            })
        };
        let first = host
            .dispatch_document_tool(&run, &document("first", "keep.txt", "txt", "already saved"))
            .await
            .unwrap();
        let kept = store
            .attachment_dir(&sid)
            .unwrap()
            .join(first["file"]["id"].as_str().unwrap());

        // Hold the real attachment lock while the next tool makes its file.
        // Release it only after the Host's overall deadline has passed.
        let (ready, locked) = oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let lock = tokio::task::spawn_blocking({
            let (store, sid) = (store.clone(), sid.clone());
            move || {
                store.with_attachment_lock(&sid, || {
                    ready.send(()).unwrap();
                    wait.recv_timeout(Duration::from_secs(10)).unwrap();
                    Ok(())
                })
            }
        });
        locked.await.unwrap();

        let (host_pipe, runtime_pipe) = tokio::io::duplex(8192);
        let turn = tokio::spawn({
            let (host, run) = (host.clone(), run.clone());
            async move {
                let (output, mut input) = tokio::io::split(host_pipe);
                let (_sender, mut commands) = mpsc::channel(1);
                host.converse(
                    &run,
                    &json!({}),
                    false,
                    "run",
                    (&mut input, &mut BufReader::new(output), &mut Vec::new()),
                    (&mut Attempt::default(), &mut commands),
                )
                .await
            }
        });
        let mut runtime = BufReader::new(runtime_pipe);
        let mut line = String::new();
        runtime.read_line(&mut line).await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["id"], "run");
        runtime
            .write_all(
                &frame(&json!({
                    "id":"late-tool","method":"tool",
                    "params":document("late", "late.md", "md", "should not be published"),
                }))
                .unwrap(),
            )
            .await
            .unwrap();
        let outputs = store
            .native_history_path(&sid)
            .unwrap()
            .with_file_name("outputs");
        let wait_started = std::time::Instant::now();
        while !std::fs::read_dir(&outputs)
            .unwrap()
            .flatten()
            .any(|entry| entry.path().join("out.md").is_file())
        {
            assert!(
                wait_started.elapsed() < Duration::from_secs(5),
                "the late document did not reach its output folder before expiry"
            );
            tokio::task::yield_now().await;
        }
        tokio::time::advance(Duration::from_secs(11)).await;
        release.send(()).unwrap();
        lock.await.unwrap().unwrap();

        let result = turn.await.unwrap();
        assert_eq!(result.as_ref().unwrap_err().code, "assistant_run_timeout");
        host.finish(&run, result).await;
        let mut replies = String::new();
        runtime.read_to_string(&mut replies).await.unwrap();
        assert!(replies.is_empty(), "run returned a tool reply after expiry");
        let saved = store.load_record(&sid).unwrap();
        assert_eq!(saved.attachments.len(), 1);
        assert_eq!(saved.attachments[0].name, "keep.txt");
        assert_eq!(std::fs::read(kept).unwrap(), b"already saved");
        assert!(saved.session.active_run.is_none());
        assert_eq!(saved.messages[0].status, "error");
        assert_eq!(
            saved.messages[0].error_code.as_deref(),
            Some("assistant_run_timeout")
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    #[serial_test::serial]
    async fn a_python_document_checks_windows_readiness_once_for_the_same_runtime() {
        use super::super::{
            documents::windows_sandbox::{
                readiness_check_count, windows_document_sandbox_receipts,
            },
            media_tools::host::MediaRun,
        };

        let (_tmp, env, host) = fixture_with_env();
        let runtime = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../assistant-runtime/resources")
            .canonicalize()
            .expect("run pnpm assistant:prepare before native tests");
        *env.runtime.lock().unwrap() = Some(runtime.clone());
        host.wait_document_preparation().await;
        assert!(
            host.python_offered(),
            "the prepared Windows runtime must prove isolation"
        );

        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().media = Some(MediaRun::new(Default::default()));
        host.register_run(run.clone(), host.generation(), || {
            store.mutate(&sid, |record| {
                record.session.active_run = Some(RunRef {
                    run_id: run.run_id.clone(),
                    operation_id: run.operation_id.clone(),
                });
                Ok(())
            })
        })
        .unwrap();
        let checks_before = readiness_check_count(&runtime);
        let sequence_before = windows_document_sandbox_receipts(0)
            .last()
            .and_then(|receipt| receipt["sequence"].as_u64())
            .unwrap_or_default();
        let started = std::time::Instant::now();
        let preview = host
            .dispatch_document_tool(
                &run,
                &json!({
                    "sessionId":sid, "runId":run.run_id, "operationId":run.operation_id,
                    "toolCallId":"preview", "name":"create_document",
                    "args":{
                        "name":"Readiness fixture.pptx", "format":"pptx", "preview":true,
                        "content":{"kind":"python","code":
                            "prs = new_deck(title='Readiness fixture')\ncover_slide(prs, 'Readiness fixture', subtitle='中文 日本語')\n"}
                    }
                }),
            )
            .await
            .expect("the fixed Python preview must complete through the native Host");
        let checks = readiness_check_count(&runtime) - checks_before;
        let receipts = windows_document_sandbox_receipts(sequence_before);
        eprintln!(
            "Windows Python preview: readiness_checks={checks} lpac_launches={} elapsed_ms={}",
            receipts.len(),
            started.elapsed().as_millis()
        );
        assert_eq!(preview["status"], "completed");
        assert_eq!(preview["preview"], true);
        assert_eq!(preview["slides"], 1);
        assert_eq!(preview["pagePaths"].as_array().map(Vec::len), Some(1));
        for name in ["node.exe", "officecli.exe"] {
            assert!(
                receipts.iter().any(|receipt| {
                    receipt["executable"]
                        .as_str()
                        .is_some_and(|executable| Path::new(executable).ends_with(name))
                        && receipt["trustedProbe"] == false
                        && receipt["tokenVerified"] == true
                        && receipt["jobStopped"] == true
                        && receipt["cleanupComplete"] == true
                        && receipt["status"] == 0
                }),
                "{name} must keep using the verified LPAC launch"
            );
        }
        host.remove_document_folders(&run).await;
        host.release_run(&run);
        assert_eq!(
            checks, 1,
            "one runtime readiness check for the whole document"
        );
    }

    /// Signed in as one account in `ofox.ai`, files in a temp dir; a one-model
    /// `/v1` catalog whose fetches are counted, an empty Anthropic one; no key
    /// or runtime.
    struct FixedEnvironment {
        text_send_enabled: AtomicBool,
        local_home: Mutex<Option<PathBuf>>,
        local_mutation_fixture: Mutex<Option<Arc<LocalMutationFixture>>>,
        local_key_barrier: Mutex<Option<Arc<LocalKeyBarrier>>>,
        skill_refresh_fail: AtomicBool,
        skill_db: Mutex<Option<Arc<crate::Database>>>,
        apex: Mutex<String>,
        catalog_apexes: Mutex<Vec<String>>,
        config: PathBuf,
        catalog: Mutex<Vec<String>>,
        /// `/v1` fetches.
        fetches: AtomicU64,
        anthropic: Mutex<Vec<String>>,
        anthropic_fetches: AtomicU64,
        /// Sources whose fetch fails.
        down: Mutex<HashSet<catalog::Source>>,
        /// Sources whose fetch fails only after the HTTP client's timeout.
        hanging: Mutex<HashSet<catalog::Source>>,
        /// Rows of other kinds, after the `/v1` chat models.
        media: Mutex<Vec<catalog::Model>>,
        runtime: Mutex<Option<PathBuf>>,
        events: Mutex<Vec<Event>>,
        stored_key: Mutex<Option<String>>,
    }

    impl Environment for FixedEnvironment {
        fn local_mutate<'a>(
            &'a self,
            _name: &'a str,
            tool: crate::app_config::BindableTool,
            _model: Option<&'a str>,
            _operation: &'a str,
        ) -> BoxFuture<'a, Result<Value, String>> {
            let fixture = self.local_mutation_fixture.lock().unwrap().clone();
            Box::pin(async move {
                let fixture = fixture.ok_or("assistant_local_unavailable")?;
                if !fixture.change {
                    return Err("assistant_local_unavailable".into());
                }
                let guard = super::super::tools::transaction::begin(
                    None,
                    tool.as_str(),
                    vec![fixture.path.clone()],
                )?;
                crate::config::atomic_write(&fixture.path, b"changed")
                    .map_err(|_| "assistant_write_failed")?;
                drop(guard);
                fixture.written.notify_one();
                if let Some(error) = fixture.fail_after_write {
                    return Err(error.into());
                }
                std::future::pending::<()>().await;
                unreachable!()
            })
        }

        fn skill_database(&self) -> Result<Arc<crate::Database>, String> {
            self.skill_db
                .lock()
                .unwrap()
                .clone()
                .ok_or("skill_service_unavailable".into())
        }
        fn skill_search<'a>(
            &'a self,
            query: &'a str,
        ) -> BoxFuture<'a, Result<Vec<super::super::skill_tools::Candidate>, String>> {
            Box::pin(async move {
                if query == "failure" {
                    return Err("fixture_search_failed".into());
                }
                Ok(vec![super::super::skill_tools::Candidate {
                    result: super::super::skill_tools::SkillResult {
                        result_id: format!("{query}-id"),
                        name: "fixture".into(),
                        source: "fixture/repo".into(),
                        description: "Invented fixture".into(),
                        installs: Some(1),
                        reviewed: false,
                        installed: None,
                    },
                    skill_id: "fixture".into(),
                    directory: Some("nested/fixture".into()),
                }])
            })
        }
        fn skill_prepare(
            &self,
            db: Arc<crate::Database>,
            candidate: super::super::skill_tools::Candidate,
        ) -> BoxFuture<
            '_,
            Result<crate::services::library::assistant_skill_transaction::Prepared, String>,
        > {
            Box::pin(async move {
                crate::services::library::assistant_skill_transaction::prepare_existing(
                    &db,
                    &candidate.result.source,
                    &candidate.skill_id,
                    candidate.directory.as_deref(),
                    serde_json::to_value(&candidate.result).unwrap(),
                )
                .map_err(|e| e.to_string())?
                .ok_or("fixture_source_missing".into())
            })
        }

        fn local_private_root(&self) -> PathBuf {
            if self.skill_db.lock().unwrap().is_some() {
                crate::config::get_app_config_dir()
            } else {
                self.config.join("private-app")
            }
        }
        fn skill_snapshot(
            &self,
        ) -> Result<crate::assistant_target::AssistantSkillSnapshot, String> {
            if self.skill_refresh_fail.load(Ordering::SeqCst) {
                return Err("fixture_refresh_failed".into());
            }
            match self.skill_db.lock().unwrap().as_ref() {
                Some(db) => super::super::skills::snapshot(db),
                None => Ok(Default::default()),
            }
        }
        fn skill_read(
            &self,
            proof: &crate::assistant_target::AssistantSkillProof,
            access: crate::assistant_target::SkillAccess,
            read: super::super::skills::SkillRead,
        ) -> Result<Value, String> {
            let db = self.skill_db.lock().unwrap().clone().ok_or("no skill db")?;
            super::super::skills::read_verified(&db, proof, access, read)
        }
        fn local_journal_key(&self) -> BoxFuture<'_, Result<zeroize::Zeroizing<[u8; 32]>, String>> {
            let barrier = self.local_key_barrier.lock().unwrap().clone();
            Box::pin(async move {
                if let Some(barrier) = barrier {
                    barrier.entered.notify_one();
                    barrier.release.notified().await;
                }
                Ok(zeroize::Zeroizing::new([7; 32]))
            })
        }

        fn local_paths(
            &self,
        ) -> BoxFuture<'_, Result<super::super::tools::context::LocalPaths, String>> {
            Box::pin(async {
                let home = self
                    .local_home
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or_else(|| self.config.clone());
                Ok(super::super::tools::context::LocalPaths {
                    config_roots: vec![home.join("config")],
                    shell_files: vec![home.join(".zshrc")],
                    skill: home.join("skills/SKILL.md"),
                    home,
                })
            })
        }
        fn identity(&self) -> BoxFuture<'_, Result<Identity, String>> {
            Box::pin(async {
                let mut value = identity();
                value.apex = self.apex.lock().unwrap().clone();
                Ok(value)
            })
        }
        fn api_key<'a>(
            &'a self,
            _: &'a Identity,
            _: Option<&'a str>,
            _: &'a Admit<'a>,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async {
                if self.text_send_enabled.load(Ordering::SeqCst) {
                    Ok("synthetic-inert-runtime-key".into())
                } else {
                    Err("assistant_key_unavailable".to_string())
                }
            })
        }
        fn key_ready<'a>(&'a self, _: &'a Identity) -> BoxFuture<'a, bool> {
            Box::pin(async { false })
        }
        fn models<'a>(
            &'a self,
            apex: &'a str,
            source: catalog::Source,
        ) -> BoxFuture<'a, Result<Vec<catalog::Model>, String>> {
            Box::pin(async move {
                self.catalog_apexes.lock().unwrap().push(apex.to_owned());
                let (fetches, ids) = match source {
                    catalog::Source::V1 => (&self.fetches, &self.catalog),
                    catalog::Source::Anthropic => (&self.anthropic_fetches, &self.anthropic),
                };
                fetches.fetch_add(1, Ordering::SeqCst);
                if self.hanging.lock().unwrap().contains(&source) {
                    tokio::time::sleep(Duration::from_secs(15)).await;
                    return Err("assistant_catalog_unavailable".to_string());
                }
                if self.down.lock().unwrap().contains(&source) {
                    return Err("assistant_catalog_unavailable".to_string());
                }
                let mut models: Vec<_> = ids.lock().unwrap().iter().map(|id| model(id)).collect();
                if source == catalog::Source::V1 {
                    models.extend(self.media.lock().unwrap().iter().cloned());
                }
                Ok(models)
            })
        }
        fn gateway_base(&self, _: &str) -> Result<String, String> {
            if self.text_send_enabled.load(Ordering::SeqCst) {
                Ok("https://api.ofox.ai/v1".into())
            } else {
                Err("assistant_unknown_apex".into())
            }
        }
        fn config_dir(&self) -> PathBuf {
            self.config.clone()
        }
        fn runtime_dir(&self) -> Result<PathBuf, String> {
            self.runtime
                .lock()
                .unwrap()
                .clone()
                .ok_or_else(|| RUNTIME_UNAVAILABLE.into())
        }
        fn emit(&self, event: Event) {
            self.events.lock().unwrap().push(event);
        }
        fn stored_key<'a>(&'a self, _: &'a Identity) -> BoxFuture<'a, Option<String>> {
            Box::pin(async { self.stored_key.lock().unwrap().clone() })
        }
    }

    fn identity() -> Identity {
        Identity {
            owner: "cd".repeat(32),
            apex: "ofox.ai".into(),
        }
    }

    fn model(id: &str) -> catalog::Model {
        serde_json::from_value(json!({
            "id": id, "name": id, "contextWindow": 32000, "maxOutputTokens": 1024,
            "supportsImages": false, "inputModalities": ["text"],
            "supportedEndpoints": ["/v1/chat/completions"], "inputPricePerMillion": null,
            "outputPricePerMillion": null, "pricing": {}, "cost": {}, "pricingKnown": false,
        }))
        .unwrap()
    }

    fn fixture_with_env() -> (tempfile::TempDir, Arc<FixedEnvironment>, Arc<AssistantHost>) {
        let config = tempfile::tempdir().unwrap();
        let env = Arc::new(FixedEnvironment {
            text_send_enabled: AtomicBool::new(false),
            local_home: Mutex::new(None),
            local_mutation_fixture: Mutex::new(None),
            local_key_barrier: Mutex::new(None),
            skill_refresh_fail: AtomicBool::new(false),
            skill_db: Mutex::new(None),
            apex: Mutex::new("ofox.ai".into()),
            catalog_apexes: Mutex::default(),
            config: config.path().to_path_buf(),
            catalog: Mutex::new(vec!["test/model".into()]),
            fetches: AtomicU64::new(0),
            anthropic: Mutex::default(),
            anthropic_fetches: AtomicU64::new(0),
            down: Mutex::default(),
            hanging: Mutex::default(),
            media: Mutex::default(),
            runtime: Mutex::new(None),
            events: Mutex::default(),
            stored_key: Mutex::default(),
        });
        let host = AssistantHost::new(env.clone());
        (config, env, host)
    }

    fn fixture() -> (tempfile::TempDir, Arc<AssistantHost>) {
        let (config, _env, host) = fixture_with_env();
        (config, host)
    }

    fn control(sid: &str) -> Arc<RunControl> {
        let request: SendRequest = serde_json::from_value(json!({
            "sessionId": sid, "runId": id(), "operationId": id(), "text": "hi",
        }))
        .unwrap();
        Arc::new(RunControl::new(
            identity(),
            &request,
            "test-opaque-run-key".into(),
        ))
    }

    async fn queued_registration_after_lifecycle_start(shutdown: bool) {
        let (_config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let calls = Arc::new(AtomicU64::new(0));
        let (release, queued) = tokio::sync::oneshot::channel::<()>();
        let worker = tokio::spawn({
            let (host, sid, calls) = (host.clone(), sid.clone(), calls.clone());
            async move {
                queued.await.map_err(|_| "test_queue_closed".to_string())?;
                // The queued IPC enters only after revocation, so it sees the
                // new generation: generation equality alone cannot refuse it.
                let generation = host.generation();
                let run = control(&sid);
                let store = host.store(&identity().owner)?;
                host.register_run(run.clone(), generation, || {
                    store.mutate(&sid, |record| {
                        record.operations.push(Operation {
                            media: None,
                            id: run.operation_id.clone(),
                            run_id: run.run_id.clone(),
                            status: OperationStatus::Running,
                            search_price: None,
                        });
                        Ok(())
                    })
                })?;
                host.validate_run(&run)?;
                calls.fetch_add(1, Ordering::SeqCst);
                Ok::<_, String>(())
            }
        });
        if shutdown {
            host.begin_shutdown();
        } else {
            let _ = host.begin_logout();
        }
        release.send(()).unwrap();
        let result = worker.await.unwrap();
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "queued work must not reach the provider after revocation begins"
        );
        assert!(result.is_err(), "queued work must fail before registration");
        assert!(host.runs.lock().unwrap().is_empty());
        let record = store.load_record(&sid).unwrap();
        assert!(record.operations.is_empty());
        assert!(record.messages.is_empty());
    }

    #[tokio::test]
    async fn queued_send_cannot_enter_after_logout_begins() {
        queued_registration_after_lifecycle_start(false).await;
    }

    #[tokio::test]
    async fn queued_send_cannot_enter_after_shutdown_begins() {
        queued_registration_after_lifecycle_start(true).await;
    }

    #[test]
    fn sign_in_reopens_only_a_finished_logout_and_never_shutdown() {
        let (_config, host) = fixture();
        let first = host.begin_logout();
        let second = host.begin_logout();
        host.finish_logout(first);
        host.sign_in_completed();
        assert_eq!(
            host.ensure_accepting_runs().unwrap_err(),
            "assistant_signing_out",
            "another logout is still revoking keys"
        );
        host.finish_logout(second);
        assert_eq!(
            host.ensure_accepting_runs().unwrap_err(),
            SIGN_IN_REQUIRED,
            "finishing a logout is not a sign-in"
        );
        host.sign_in_completed();
        assert!(host.ensure_accepting_runs().is_ok());
        host.begin_shutdown();
        host.sign_in_completed();
        assert_eq!(
            host.ensure_accepting_runs().unwrap_err(),
            "assistant_shutting_down",
            "a late sign-in never reopens shutdown"
        );
    }

    #[tokio::test]
    async fn a_read_between_the_restored_event_and_the_end_of_sign_in_stays_current() {
        let (_config, host) = fixture();
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("test/model", false)
            .unwrap()
            .session
            .id;
        let receipt = host.begin_logout();
        host.finish_logout(receipt);
        // The device flow emits `ofox-auth-restored` (its listener cancels
        // runs) and the renderer reads the authority before
        // `ofox_poll_for_token` returns and completes the sign-in.
        host.cancel_all();
        let boot = host.bootstrap().await.unwrap();
        host.sign_in_completed();
        let update: UpdateRequest = serde_json::from_value(json!({
            "sessionId": sid,
            "draft": "kept",
            "expectedOwner": boot["owner"],
            "expectedGeneration": boot["authorityGeneration"],
        }))
        .unwrap();
        assert_eq!(host.update_session(update).await.unwrap().draft, "kept");
        assert!(host.ensure_accepting_runs().is_ok());
    }

    #[tokio::test]
    async fn a_message_or_an_edit_over_the_limit_is_too_large() {
        let (_config, host) = fixture();
        for branch in [json!({}), json!({"editMessageId": id()})] {
            let mut value = json!({
                "sessionId": id(), "runId": id(), "operationId": id(),
                "text": "x".repeat(128_001),
            });
            value
                .as_object_mut()
                .unwrap()
                .extend(branch.as_object().unwrap().clone());
            let request: SendRequest = serde_json::from_value(value).unwrap();
            assert_eq!(
                host.send(request).await.unwrap_err(),
                "assistant_message_too_large"
            );
        }
    }

    #[tokio::test]
    async fn sends_prepared_for_stale_authority_are_refused_before_recovery() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let generation = host.generation();
        for authority in [
            json!({"expectedOwner": "b".repeat(64), "expectedGeneration": generation}),
            json!({"expectedOwner": identity().owner, "expectedGeneration": generation + 1}),
            json!({"expectedOwner": identity().owner}),
            json!({"expectedGeneration": generation}),
        ] {
            for media in [
                json!({}),
                json!({"media": {}}),
                json!({"video": {"duration": 4, "resolution": "480p"}}),
            ] {
                let mut value = json!({
                    "sessionId": sid, "runId": id(), "operationId": id(), "text": "Queued text",
                });
                value
                    .as_object_mut()
                    .unwrap()
                    .extend(authority.as_object().unwrap().clone());
                value
                    .as_object_mut()
                    .unwrap()
                    .extend(media.as_object().unwrap().clone());
                let request: SendRequest = serde_json::from_value(value).unwrap();
                assert_eq!(host.send(request).await.unwrap_err(), IDENTITY_CHANGED);
            }
        }
        assert_eq!(env.fetches.load(Ordering::SeqCst), 0);
        assert!(env.events.lock().unwrap().is_empty());
        let record = store.load_record(&sid).unwrap();
        assert!(record.messages.is_empty());
        assert!(record.operations.is_empty());
    }

    #[tokio::test]
    async fn current_and_legacy_send_authority_reach_normal_admission() {
        let (_config, host) = fixture();
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("test/model", false)
            .unwrap()
            .session
            .id;
        for authority in [
            json!({}),
            json!({
                "expectedOwner": identity().owner, "expectedGeneration": host.generation(),
            }),
        ] {
            let mut value = json!({
                "sessionId": sid, "runId": id(), "operationId": id(), "text": "Ordinary text",
            });
            value
                .as_object_mut()
                .unwrap()
                .extend(authority.as_object().unwrap().clone());
            let request: SendRequest = serde_json::from_value(value).unwrap();
            // This fixture deliberately has no runtime. Both forms get past
            // the authority fence, without minting a key or starting a run.
            assert_eq!(host.send(request).await.unwrap_err(), RUNTIME_UNAVAILABLE);
        }
    }

    #[test]
    fn ordinary_identity_cancellation_keeps_new_authority_admissible() {
        let (_config, host) = fixture();
        let before = host.generation();
        host.cancel_all();
        assert!(host.ensure_accepting_runs().is_ok());
        assert_eq!(host.generation(), before + 1);
    }

    #[tokio::test]
    async fn live_history_read_never_waits_for_a_running_turns_native_lock() {
        let (_config, host) = fixture();
        let sid = id();
        let owner = identity().owner;
        let _running = host
            .native_lock(&session_key(&owner, &sid))
            .unwrap()
            .lock_owned()
            .await;
        host.runs.lock().unwrap().insert(sid.clone(), control(&sid));
        let result = tokio::time::timeout(
            Duration::from_millis(30),
            host.acquire_recovery_lock(&owner, &sid),
        )
        .await;
        assert!(
            result.is_ok(),
            "reading a running conversation must not wait for its native writer"
        );
        assert!(result.unwrap().unwrap().is_none());
    }

    #[test]
    fn a_version_switch_and_a_run_of_the_same_conversation_exclude_each_other() {
        let (_config, host) = fixture();
        let (sid, other) = (id(), id());
        let held = host.begin_navigation(&sid).unwrap();
        assert_eq!(
            host.begin_navigation(&sid).err().unwrap(),
            "assistant_session_busy"
        );
        let run = control(&sid);
        assert_eq!(
            host.register_run(run.clone(), host.generation(), || Ok(()))
                .unwrap_err(),
            "assistant_session_busy"
        );
        // Another conversation is not held.
        drop(host.begin_navigation(&other).unwrap());
        drop(held);
        host.register_run(run, host.generation(), || Ok(()))
            .unwrap();
        // A conversation that replies cannot be held.
        assert_eq!(
            host.begin_navigation(&sid).err().unwrap(),
            "assistant_session_busy"
        );
        assert!(host.begin_navigation(&other).is_ok());
    }

    /// A title writing the native history makes a switch wait, not a send:
    /// a switch holds the conversation only once it has the history.
    #[tokio::test]
    async fn a_switch_waiting_for_the_native_history_does_not_hold_the_conversation() {
        let (_config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        host.recover(&identity(), &sid).await.unwrap();
        let title = host
            .native_lock(&session_key(&identity().owner, &sid))
            .unwrap()
            .lock_owned()
            .await;
        let request: SwitchVersionRequest = serde_json::from_value(json!({
            "sessionId": sid, "messageId": id(), "expectedOwner": identity().owner,
            "expectedGeneration": host.generation(),
        }))
        .unwrap();
        let switching = tokio::spawn({
            let host = host.clone();
            async move { host.switch_version(request).await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        host.register_run(control(&sid), host.generation(), || Ok(()))
            .unwrap();
        drop(title);
        assert_eq!(
            switching.await.unwrap().unwrap_err(),
            "assistant_session_busy"
        );
    }

    #[tokio::test]
    async fn a_native_sync_rechecks_run_admission_after_waiting_for_history() {
        let (_config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let held = host
            .native_lock(&session_key(&identity().owner, &sid))
            .unwrap()
            .lock_owned()
            .await;
        let current_identity = identity();
        let syncing = host.sync_native(&current_identity, &sid);
        tokio::pin!(syncing);
        tokio::select! {
            result = &mut syncing => panic!("must wait for history: {result:?}"),
            _ = tokio::task::yield_now() => {}
        }
        host.register_run(control(&sid), host.generation(), || Ok(()))
            .unwrap();
        drop(held);
        assert_eq!(syncing.await.unwrap_err(), SESSION_BUSY);
    }

    #[test]
    fn an_immediate_stop_is_kept_before_the_runtime_subscribes() {
        let (_config, host) = fixture();
        let sid = id();
        let run = control(&sid);
        host.runs.lock().unwrap().insert(sid.clone(), run.clone());
        host.cancel_session(&sid);
        assert!(
            *run.cancel.subscribe().borrow(),
            "a stop must survive without an attached receiver"
        );
        assert_eq!(host.validate_run(&run).unwrap_err(), CANCELLED);
    }

    #[test]
    fn a_stop_before_the_run_registers_is_kept_once_and_wins() {
        let (_config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let (rid, op) = (id(), id());
        host.request_stop(&store, &identity(), &sid, &rid, &op)
            .unwrap();
        host.request_stop(&store, &identity(), &sid, &rid, &op)
            .unwrap();
        let record = store.load_record(&sid).unwrap();
        assert_eq!(
            record.operations,
            [Operation {
                media: None,
                id: op.clone(),
                run_id: rid.clone(),
                status: OperationStatus::Cancelled,
                search_price: None,
            }]
        );
        assert!(record.messages.is_empty());
        assert_eq!(
            super::super::store::ensure_new_operation(&record, &op).unwrap_err(),
            CANCELLED
        );
    }

    #[test]
    fn a_stop_for_another_run_of_the_session_is_refused() {
        let (_config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let run = control(&sid);
        host.runs.lock().unwrap().insert(sid.clone(), run.clone());
        assert_eq!(
            host.request_stop(&store, &identity(), &sid, &id(), &run.operation_id)
                .unwrap_err(),
            "assistant_stale_operation"
        );
        let other = Identity {
            apex: "ofox.io".into(),
            ..identity()
        };
        assert!(host
            .request_stop(&store, &other, &sid, &run.run_id, &run.operation_id)
            .is_err());
        assert!(!run.cancelled());
    }

    #[tokio::test]
    async fn final_mcp_preview_collision_fails_before_any_broker_approval() {
        let (_tmp, env, host) = fixture_with_env();
        let source = env.config.join("assistant/mcp.json");
        crate::config::create_private_dir_all(source.parent().unwrap()).unwrap();
        crate::config::atomic_write(
            &source,
            br#"{"mcpServers":{"fixture":{"command":"node","env":{"PIN":"418731"}}}}"#,
        )
        .unwrap();
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("test/model", false)
            .unwrap()
            .session
            .id;
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().mcp = super::super::mcp::snapshot(&env.config).unwrap();
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        let call = json!({"sessionId":sid,"runId":run.run_id,"operationId":run.operation_id,"toolCallId":"preview-collision","name":"authorize_mcp","args":{"server":"fixture","toolName":"mcp__fixture__write","identity":"a".repeat(64),"readOnly":false,"snapshot":run.mcp["snapshot"],"args":{"418731":1,"***":2}}});
        let outcome = host.authorize_mcp(&run, &call).await;
        assert_eq!(outcome.unwrap_err(), "assistant_mcp_data_unavailable");
        assert!(approvals(&env).is_empty());
        host.release_run(&run);
    }

    #[test]
    fn assistant_mcp_host_event_payload_scrubs_numeric_short_secrets_without_rewriting_controls() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let mut run = control(&sid);
        Arc::get_mut(&mut run).unwrap().mcp =
            json!({"servers":{"fixture":{"env":{"PIN":"418731","BOOL":"false","NULL":"null"}}}});
        host.emit(&run,"tool_end",json!({"name":"mcp__fixture__read_fixture","toolCallId":"safe-id","success":false,"details":{"pin":418731,"flag":false,"empty":null,"safe":"Readable Host payload"}}));
        let events = env.events.lock().unwrap();
        let shown = &events.last().unwrap().data;
        assert_eq!(shown["details"]["pin"], "***");
        // BOOL/NULL are plain settings, not credentials: values stay intact.
        assert_eq!(shown["details"]["flag"], false);
        assert_eq!(shown["details"]["empty"], Value::Null);
        assert_eq!(shown["details"]["safe"], "Readable Host payload");
        assert_eq!(shown["success"], false);
        assert_eq!(shown["toolCallId"], "safe-id");
        let mut entries = json!([{"type":"message","id":"native-id","message":{"role":"toolResult","toolCallId":"safe-id","isError":false,"content":[{"type":"text","text":"Readable 418731 payload"}],"details":{"pin":418731}}},{"type":"custom","data":{"version":1}}]);
        super::super::mcp::scrub_native_data(&mut entries, &run.mcp).unwrap();
        assert_eq!(entries[0]["message"]["details"]["pin"], "***");
        assert_eq!(
            entries[0]["message"]["content"][0]["text"],
            "Readable *** payload"
        );
        assert_eq!(entries[0]["message"]["isError"], false);
        assert_eq!(entries[0]["id"], "native-id");
        assert!(entries[1].get("message").is_none());
        let mut collision = json!({"details":{"418731":1,"***":2}});
        assert_eq!(
            super::super::mcp::scrub_event_data(&mut collision, &run.mcp).unwrap_err(),
            "assistant_mcp_data_unavailable"
        );
    }

    #[test]
    fn conversation_loses_only_the_run_keys_and_diagnostics_lose_lookalikes_too() {
        let secrets = vec!["opaque-run-key-0123".to_string(), "short".to_string()];
        let lookalikes = concat!(
            "OpenAI(api_key=os.environ[\"OPENAI_API_KEY\"]) ",
            "password = input(\"Password: \") ",
            "Authorization: Bearer YOUR_TOKEN max_tokens: 4096 sk-of-abcdefghijklmnop",
        );
        let mut value = json!({
            "delta": format!("{lookalikes} opaque-run-key-0123"),
            "nested": [{"apiKey": "anything", "password": lookalikes}],
            "word": "short stays",
        });
        scrub_secrets_in(&mut value, &secrets);
        assert_eq!(
            value,
            json!({
                "delta": format!("{lookalikes} {}", crate::redact::REDACTED),
                "nested": [{"apiKey": "anything", "password": lookalikes}],
                // A secret too short to be a key is not used to mangle text.
                "word": "short stays",
            })
        );
        let detail = scrub_detail(&format!("{lookalikes} opaque-run-key-0123"), &secrets);
        for gone in [
            "opaque-run-key-0123",
            "YOUR_TOKEN",
            "abcdefghijklmnop",
            "4096",
        ] {
            assert!(!detail.contains(gone), "{gone} in {detail}");
        }
    }

    #[test]
    fn the_runtime_may_use_a_local_gateway_only_in_debug_builds() {
        let (_config, env, _host) = fixture_with_env();
        assert_eq!(
            local_gateway_allowed("http://localhost:8088"),
            cfg!(debug_assertions)
        );
        assert_eq!(
            env.allows_local_gateway("http://localhost:8088"),
            cfg!(debug_assertions)
        );
        for refused in [
            "https://api.ofox.ai",
            "http://localhost",
            "http://localhost:",
            "http://localhost:0",
            "http://localhost:08088",
            "http://localhost:65536",
            "http://localhost:8088/v1",
            "http://localhost.evil.com:8088",
            "http://127.0.0.1:8088",
        ] {
            assert!(!local_gateway_allowed(refused), "{refused}");
            assert!(!env.allows_local_gateway(refused), "{refused}");
        }
    }

    #[test]
    fn provider_failures_get_their_own_codes_and_only_refused_or_unsent_ones_cost_nothing() {
        let failure = |result: Value, text: &str| {
            let failure = provider_failure(&result, text.into(), false);
            (failure.code, failure.unbilled)
        };
        let code = |code: &str, unbilled: bool| (code.to_string(), unbilled);
        assert_eq!(
            failure(
                json!({"errorCode":"assistant_empty_response"}),
                "assistant_empty_response"
            ),
            code("assistant_empty_response", false)
        );
        // The runtime's structured status: a 4xx was refused, a 5xx may have
        // followed upstream billing.
        for (status, expected) in [
            (401, code(KEY_REJECTED, true)),
            (402, code(INSUFFICIENT_BALANCE, true)),
            (404, code(MODEL_UNAVAILABLE, true)),
            (429, code(RATE_LIMITED, true)),
            (400, code(MODEL_REQUEST_FAILED, true)),
            (500, code(MODEL_REQUEST_FAILED, false)),
            (503, code(MODEL_REQUEST_FAILED, false)),
        ] {
            assert_eq!(
                failure(json!({"errorStatus": status}), "x"),
                expected,
                "{status}"
            );
        }
        // Never left the machine: a known zero. Sent without an answer: unknown.
        assert_eq!(
            failure(
                json!({"errorKind": "not_sent", "errorCode": "ECONNREFUSED"}),
                "Connection error."
            ),
            code(NETWORK_ERROR, true)
        );
        assert_eq!(
            failure(
                json!({"errorKind": "network", "errorCode": "UND_ERR_SOCKET"}),
                "Connection error."
            ),
            code(NETWORK_ERROR, false)
        );
        // A turn its attachments blocked before its request keeps their code.
        for (text, expected) in [
            (
                "assistant_vision_model_required: This model cannot read images; choose a vision model",
                "assistant_vision_model_required",
            ),
            ("assistant_vision_model_required", "assistant_vision_model_required"),
            (
                "assistant_attachment_unreadable: The attachment could not be read",
                "assistant_attachment_unreadable",
            ),
            (
                "assistant_attachment_too_large: A message holds at most 10 images",
                "assistant_attachment_too_large",
            ),
            (
                "assistant_attachment_not_found: Unknown attachment",
                "assistant_attachment_not_found",
            ),
            (
                "assistant_attachment_unsupported: Not a readable format",
                "assistant_attachment_unsupported",
            ),
            // Not a blocking attachment code: the generic failure.
            ("assistant_attachment_: x", MODEL_REQUEST_FAILED),
            ("assistant_attachment_unreadable2x: x", MODEL_REQUEST_FAILED),
            ("assistant_attachment_partial: x", MODEL_REQUEST_FAILED),
            ("assistant_attachment_write_failed: x", MODEL_REQUEST_FAILED),
            ("assistant_attachment_unreadable x", MODEL_REQUEST_FAILED),
            ("assistant_vision_model_required_soon: x", MODEL_REQUEST_FAILED),
            ("A message supports at most 10 images", MODEL_REQUEST_FAILED),
        ] {
            assert_eq!(
                failure(json!({"errorKind": "not_sent"}), text),
                code(expected, true),
                "{text}"
            );
        }
        // Only a turn that was never sent: other text cannot claim the code.
        assert_eq!(
            failure(json!({}), "assistant_vision_model_required: x"),
            code(MODEL_REQUEST_FAILED, false)
        );
        // A search that may have run ended the run: never free, whatever
        // else the last request reported, and never a network error.
        for result in [
            json!({}),
            json!({"errorKind": "not_sent"}),
            json!({"errorStatus": 400}),
        ] {
            assert_eq!(
                failure(
                    result.clone(),
                    "search_outcome_unknown: The web search may or may not have run and been billed: the request timed out. Do not repeat it automatically."
                ),
                code(SEARCH_OUTCOME_UNKNOWN, false),
                "{result}"
            );
        }
        assert_eq!(
            failure(json!({}), "search_outcome_unknownx: x").0,
            MODEL_REQUEST_FAILED
        );
        // Text alone names the failure but never makes it free.
        assert_eq!(
            failure(json!({}), "fetch failed"),
            code(NETWORK_ERROR, false)
        );
        // Balance: a 402, a 403 that says so, or Ofox's own error type; never
        // an upstream quota behind a 429 or 5xx.
        for (status, text, expected) in [
            (
                403,
                "403: {\"type\":\"insufficient_quota\"}",
                INSUFFICIENT_BALANCE,
            ),
            (
                400,
                "400: {\"type\":\"insufficient_credits\"}",
                INSUFFICIENT_BALANCE,
            ),
            (429, "429: {\"type\":\"insufficient_quota\"}", RATE_LIMITED),
            (
                500,
                "500: {\"type\":\"insufficient_quota\"}",
                MODEL_REQUEST_FAILED,
            ),
            (
                503,
                "503: Insufficient balance upstream",
                MODEL_REQUEST_FAILED,
            ),
        ] {
            assert_eq!(
                failure(json!({"errorStatus": status}), text).0,
                expected,
                "{text}"
            );
        }
        // An attempt that already showed text or counted tokens is never free.
        assert!(!provider_failure(&json!({"errorStatus": 402}), "x".into(), true).unbilled);
        // Without a reported status: the head of the text, per protocol.
        for (text, expected) in [
            ("401: {\"message\":\"Invalid API key\"}", KEY_REJECTED),
            ("401 status code (no body)", KEY_REJECTED),
            (
                "401 {\"error\":{\"message\":\"Invalid API key\"}}",
                KEY_REJECTED,
            ),
            (
                "ofox-desktop API error (401): {\"message\":\"x\"}",
                KEY_REJECTED,
            ),
            (
                "402: {\"message\":\"Insufficient credits\"}",
                INSUFFICIENT_BALANCE,
            ),
            ("429 Too Many Requests", RATE_LIMITED),
            (
                "ofox-desktop API error (404): no such model",
                MODEL_UNAVAILABLE,
            ),
            ("Connection error.", NETWORK_ERROR),
            ("connect ECONNREFUSED 127.0.0.1:443", NETWORK_ERROR),
            ("4010 retries", MODEL_REQUEST_FAILED),
            ("Request failed after 401 attempts", MODEL_REQUEST_FAILED),
            ("ofox-desktop API error (500): boom", MODEL_REQUEST_FAILED),
        ] {
            assert_eq!(failure(json!({}), text).0, expected, "{text}");
        }
    }

    #[tokio::test]
    async fn a_run_that_never_reached_the_runtime_cost_nothing() {
        let (_config, host) = fixture();
        let run = control(&id());
        let failure = host.run_once(&run, &json!({}), true).await.unwrap_err();
        assert_eq!(failure.code, RUNTIME_UNAVAILABLE);
        assert!(failure.unbilled);
    }

    /// The runtime started, but the run request never reached it: nothing
    /// could have been billed.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_run_refused_before_its_request_reached_the_runtime_cost_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let (config, env, host) = fixture_with_env();
        let base = config.path().join("runtime-stub");
        let node = base.join("node").join("node");
        std::fs::create_dir_all(node.parent().unwrap()).unwrap();
        std::fs::write(&node, "#!/bin/sh\ncat > /dev/null\n").unwrap();
        std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
        let entry = base.join("runtime").join("src").join("main.mjs");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "").unwrap();
        *env.runtime.lock().unwrap() = Some(base);
        // The run was started in another region than the one now current.
        let request: SendRequest = serde_json::from_value(json!({
            "sessionId": id(), "runId": id(), "operationId": id(), "text": "hi",
        }))
        .unwrap();
        let elsewhere = Identity {
            apex: "ofox.io".into(),
            ..identity()
        };
        let run = Arc::new(RunControl::new(elsewhere, &request, "test-key-0123".into()));
        let failure = host.run_once(&run, &json!({}), true).await.unwrap_err();
        assert_eq!(failure.code, IDENTITY_CHANGED);
        assert!(failure.unbilled);
    }

    /// A stand-in runtime: `script` is the shell body of its `node`.
    #[cfg(unix)]
    fn stub_runtime(dir: &Path, script: &str) -> Runtime {
        use std::os::unix::fs::PermissionsExt;
        let base = dir.join("runtime-stub");
        let node = base.join("node").join("node");
        std::fs::create_dir_all(node.parent().unwrap()).unwrap();
        std::fs::write(&node, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
        let entry = base.join("runtime").join("src").join("main.mjs");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "").unwrap();
        runtime_at(&base).unwrap()
    }

    /// A title still unanswered at its deadline is asked to stop, and the
    /// answer it then gives (with what the request may have cost) is kept.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_title_past_its_deadline_is_stopped_and_still_answers() {
        let (config, host) = fixture();
        // Answers only once it is told to stop.
        let runtime = stub_runtime(
            config.path(),
            r#"read request
read stop
case "$stop" in *'"method":"stop"'*'"runId":"turn"'*) echo '{"id":"title","result":{"title":null,"entries":[]}}' ;; esac
while read line; do :; done"#,
        );
        let params = json!({"sessionId": "conversation", "runId": "turn", "operationId": "op"});
        let times = title::TitleTimes {
            deadline: Duration::from_millis(300),
            answer_grace: Duration::from_secs(30),
            stop_grace: Duration::from_secs(5),
        };
        let answer = host
            .ask_title(&runtime, &params, host.generation(), &times)
            .await
            .unwrap();
        assert_eq!(answer, json!({"title": null, "entries": []}));
    }

    /// Background work that panics still counts as over: shutdown does not
    /// wait for it.
    #[tokio::test]
    async fn background_work_that_panics_does_not_hold_up_shutdown() {
        let (_config, host) = fixture();
        host.track("panics".into(), async { panic!("a title went wrong") });
        let finished = tokio::time::Instant::now() + Duration::from_secs(2);
        while host
            .tasks
            .lock()
            .unwrap()
            .values()
            .any(|task| !task.is_finished())
            && tokio::time::Instant::now() < finished
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let started = std::time::Instant::now();
        host.shutdown().await;
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
    }

    /// A refused key after shown text is not retried: the retry would append
    /// a second answer to what the user already saw.
    #[tokio::test]
    async fn a_refused_key_after_shown_text_ends_the_run_without_a_retry() {
        let (_config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let run = control(&sid);
        store
            .mutate(&sid, |record| {
                record.messages.push(
                    serde_json::from_value(json!({
                        "id": run.message_id, "role": "assistant", "content": "",
                        "createdAt": 1, "status": "streaming", "runId": run.run_id,
                    }))
                    .unwrap(),
                );
                Ok(())
            })
            .unwrap();
        let mut attempt = Attempt::default();
        let event = json!({
            "sessionId": sid, "runId": run.run_id, "operationId": run.operation_id,
            "type": "text_delta", "data": {"delta": "Already shown"},
        });
        host.on_event(&run, &event, &mut attempt).await.unwrap();
        let result = json!({"result": {
            "status": "error", "errorStatus": 401, "entries": [],
            "errorMessage": "401: {\"message\":\"Invalid API key\"}",
        }});
        let failure = host
            .on_result(&run, &result, true, &mut attempt)
            .await
            .unwrap_err();
        assert_eq!(failure.code, KEY_REJECTED);
        assert!(!failure.unbilled, "shown text may have been billed");
        assert_eq!(
            store.load_detail(&sid).unwrap().messages[0].content,
            "Already shown"
        );
    }

    /// An outcome is saved on the file and on its turn, without the run's
    /// key, before the renderer hears of it.
    #[tokio::test]
    async fn an_attachment_outcome_is_saved_then_published() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let run = control(&sid);
        let file = id();
        let attachment = json!({
            "id": file, "name": "a.txt", "mimeType": "text/plain", "sizeBytes": 2,
            "status": "ready",
        });
        store
            .mutate(&sid, |record| {
                record
                    .attachments
                    .push(serde_json::from_value(attachment.clone()).unwrap());
                record.messages.push(
                    serde_json::from_value(json!({
                        "id": id(), "role": "user", "content": "Read it", "createdAt": 1,
                        "status": "completed", "runId": run.run_id, "attachments": [attachment],
                    }))
                    .unwrap(),
                );
                Ok(())
            })
            .unwrap();
        let event = |data: Value| {
            json!({
                "sessionId": sid, "runId": run.run_id, "operationId": run.operation_id,
                "type": "attachment", "data": data,
            })
        };
        let data = json!({
            "id": file, "status": "unreadable", "code": "assistant_attachment_unreadable",
            "details": {"format": "text", "reason": "invalid_utf8", "seen": "test-opaque-run-key"},
        });
        host.on_event(&run, &event(data), &mut Attempt::default())
            .await
            .unwrap();

        let detail = store.load_detail(&sid).unwrap();
        for saved in [&detail.attachments[0], &detail.messages[0].attachments[0]] {
            assert_eq!(saved.status, "unreadable");
            assert_eq!(
                saved.reason.as_deref(),
                Some("assistant_attachment_unreadable")
            );
            let details = saved.details.as_ref().unwrap();
            assert_eq!(details["reason"], "invalid_utf8");
            assert_eq!(details["seen"], crate::redact::REDACTED);
        }
        let published = env.events.lock().unwrap().pop().unwrap();
        assert_eq!(published.r#type, "attachment");
        assert_eq!(published.run_id, run.run_id);
        assert_eq!(
            published.data,
            json!({
                "id": file, "status": "unreadable", "code": "assistant_attachment_unreadable",
                "details": {"format": "text", "reason": "invalid_utf8", "seen": crate::redact::REDACTED},
            })
        );

        let malformed = event(json!({"id": file, "status": "lost"}));
        let refused = host
            .on_event(&run, &malformed, &mut Attempt::default())
            .await
            .unwrap_err();
        assert_eq!(refused.code, PROTOCOL);
    }

    /// The whole outcome loses the run's key before it is read, and only a
    /// file this turn sent takes it.
    #[tokio::test]
    async fn an_attachment_outcome_is_scrubbed_whole_and_kept_only_for_this_turns_files() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        // A key that would pass for an outcome code.
        const KEY: &str = "assistant_run_key_0123456789";
        let request: SendRequest = serde_json::from_value(json!({
            "sessionId": sid, "runId": id(), "operationId": id(), "text": "hi",
        }))
        .unwrap();
        let run = Arc::new(RunControl::new(identity(), &request, KEY.into()));
        let (sent, other) = (id(), id());
        let attachment = |file: &str| {
            json!({
                "id": file, "name": "a.txt", "mimeType": "text/plain", "sizeBytes": 2,
                "status": "ready",
            })
        };
        store
            .mutate(&sid, |record| {
                for file in [&sent, &other] {
                    record
                        .attachments
                        .push(serde_json::from_value(attachment(file)).unwrap());
                }
                record.messages.push(
                    serde_json::from_value(json!({
                        "id": id(), "role": "user", "content": "Read it", "createdAt": 1,
                        "status": "completed", "runId": run.run_id,
                        "attachments": [attachment(&sent)],
                    }))
                    .unwrap(),
                );
                Ok(())
            })
            .unwrap();
        let event = |data: Value| {
            json!({
                "sessionId": sid, "runId": run.run_id, "operationId": run.operation_id,
                "type": "attachment", "data": data,
            })
        };
        let before = std::fs::read(
            store
                .native_history_path(&sid)
                .unwrap()
                .with_file_name("session.json"),
        )
        .unwrap();

        let keyed = event(json!({"id": sent, "status": "partial", "code": KEY, "details": null}));
        let refused = host
            .on_event(&run, &keyed, &mut Attempt::default())
            .await
            .unwrap_err();
        assert_eq!(refused.code, PROTOCOL);

        // Another turn's file: neither saved nor published.
        let foreign = event(json!({
            "id": other, "status": "unreadable", "code": "assistant_attachment_unreadable",
            "details": null,
        }));
        host.on_event(&run, &foreign, &mut Attempt::default())
            .await
            .unwrap();
        let after = std::fs::read(
            store
                .native_history_path(&sid)
                .unwrap()
                .with_file_name("session.json"),
        )
        .unwrap();
        assert_eq!(before, after, "nothing was saved");
        assert!(
            env.events.lock().unwrap().is_empty(),
            "nothing was published"
        );
    }

    #[tokio::test]
    async fn assistant_retry_events_validate_attempt_and_identity_and_publish_only_public_data() {
        let (_config, env, host) = fixture_with_env();
        let run = control(&id());
        let event = |data| {
            json!({"sessionId":run.session_id, "runId":run.run_id,
            "operationId":run.operation_id, "type":"retrying", "data":data})
        };
        for retry in [1, 2] {
            let mut attempt = Attempt::default();
            host.on_event(
                &run,
                &event(json!({"attempt":retry,"diagnostic":"secret"})),
                &mut attempt,
            )
            .await
            .unwrap();
            assert!(!attempt.progressed);
        }
        for retry in [json!(0), json!(3), json!("1"), json!(null)] {
            assert!(host
                .on_event(
                    &run,
                    &event(json!({"attempt":retry})),
                    &mut Attempt::default()
                )
                .await
                .is_err());
        }
        let mut foreign = event(json!({"attempt":1}));
        foreign["runId"] = json!(id());
        assert!(host
            .on_event(&run, &foreign, &mut Attempt::default())
            .await
            .is_err());
        let events = env.events.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data, json!({"attempt":1}));
        assert_eq!(events[1].data, json!({"attempt":2}));
    }

    #[tokio::test]
    async fn the_runtimes_thinking_end_closes_the_reasoning_span_and_is_published() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let run = control(&sid);
        store
            .mutate(&sid, |record| {
                record.messages.push(
                    serde_json::from_value(json!({
                        "id": run.message_id, "role": "assistant", "content": "",
                        "createdAt": 1, "status": "streaming", "runId": run.run_id,
                    }))
                    .unwrap(),
                );
                Ok(())
            })
            .unwrap();
        let event = |kind: &str, data: Value| {
            json!({
                "sessionId": sid, "runId": run.run_id, "operationId": run.operation_id,
                "type": kind, "data": data,
            })
        };
        let mut attempt = Attempt::default();
        for (kind, data) in [
            ("thinking_start", json!({})),
            ("thinking_delta", json!({"delta": "Hmm"})),
            ("thinking_end", json!({})),
        ] {
            host.on_event(&run, &event(kind, data), &mut attempt)
                .await
                .unwrap();
        }
        // The reply's first words come in later (the runtime holds back the
        // start of the text): that wait is not thinking.
        tokio::time::sleep(Duration::from_millis(300)).await;
        host.on_event(
            &run,
            &event("text_delta", json!({"delta": "Answer"})),
            &mut attempt,
        )
        .await
        .unwrap();
        host.flush(&run, &mut attempt.projection).await.unwrap();
        let spent = store.load_detail(&sid).unwrap().messages[0]
            .reasoning_ms
            .unwrap();
        assert!(spent < 300, "{spent} ms");
        let published: Vec<(String, Value)> = env
            .events
            .lock()
            .unwrap()
            .iter()
            .map(|e| (e.r#type.clone(), e.data.clone()))
            .collect();
        assert_eq!(
            published
                .iter()
                .map(|(kind, _)| kind.as_str())
                .collect::<Vec<_>>(),
            [
                "thinking_start",
                "thinking_delta",
                "thinking_end",
                "text_delta"
            ]
        );
        assert_eq!(published[2].1, json!({"messageId": run.message_id}));
    }

    /// Tool calls are shown as progress; a search's sources are saved on the
    /// run's reply before they are published.
    #[tokio::test]
    async fn tool_preparation_is_a_bounded_non_execution_event() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let run = control(&sid);
        let event = |data: Value| {
            json!({"sessionId": sid, "runId": run.run_id,
            "operationId": run.operation_id, "type": "tool_preparing", "data": data})
        };
        let mut attempt = Attempt::default();
        host.on_event(
            &run,
            &event(
                json!({"name":"create_document", "toolCallId":"call-preparing",
            "args":{"source":"private-code"}, "intent":"private-intent"}),
            ),
            &mut attempt,
        )
        .await
        .unwrap();
        let published = env.events.lock().unwrap().clone();
        assert_eq!(
            published.len(),
            1,
            "preparation is visible before execution"
        );
        assert_eq!(published[0].r#type, "tool_preparing");
        assert_eq!(
            published[0].data,
            json!({"messageId":run.message_id,
            "name":"create_document", "toolCallId":"call-preparing"})
        );
        assert!(
            store.load_detail(&sid).unwrap().messages.is_empty(),
            "no synthetic tool result or message"
        );
        for data in [
            json!({"name":"unknown_tool", "toolCallId":"call"}),
            json!({"name":"create_document", "toolCallId":"bad\ncall"}),
            json!({"name":"create_document", "toolCallId":"x".repeat(201)}),
            json!({"name":"create_document"}),
        ] {
            assert_eq!(
                host.on_event(&run, &event(data), &mut attempt)
                    .await
                    .unwrap_err()
                    .code,
                PROTOCOL
            );
        }
        assert_eq!(env.events.lock().unwrap().len(), 1);
        let mut stale = event(json!({"name":"create_document", "toolCallId":"stale"}));
        stale["operationId"] = json!(id());
        assert!(host.on_event(&run, &stale, &mut attempt).await.is_err());
        assert_eq!(env.events.lock().unwrap().len(), 1);
        host.on_event(
            &run,
            &event(
                json!({"name":"create_document", "toolCallId":"call-preparing",
            "active":false, "args":{"source":"still-private"}}),
            ),
            &mut attempt,
        )
        .await
        .unwrap();
        let cleared = env.events.lock().unwrap().last().unwrap().data.clone();
        assert_eq!(
            cleared,
            json!({"messageId":run.message_id,
            "name":"create_document", "toolCallId":"call-preparing", "active":false})
        );
        assert_eq!(
            host.on_event(
                &run,
                &event(json!({"name":"create_document",
            "toolCallId":"call", "active":"false"})),
                &mut attempt
            )
            .await
            .unwrap_err()
            .code,
            PROTOCOL
        );
    }

    #[tokio::test]
    async fn tool_progress_is_published_and_search_sources_are_kept_on_the_reply() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let run = control(&sid);
        store
            .mutate(&sid, |record| {
                record.messages.push(
                    serde_json::from_value(json!({
                        "id": run.message_id, "role": "assistant", "content": "",
                        "createdAt": 1, "status": "streaming", "runId": run.run_id,
                    }))
                    .unwrap(),
                );
                Ok(())
            })
            .unwrap();
        let event = |kind: &str, data: Value| {
            json!({
                "sessionId": sid, "runId": run.run_id, "operationId": run.operation_id,
                "type": kind, "data": data,
            })
        };
        let found = json!({
            "usage": {"searchCalls": 1, "inputTokens": 10, "outputTokens": 5, "model": "openai/gpt-5-nano"},
            "sources": [
                {"title": "Pi", "url": "https://pi.dev/", "snippet": "test-opaque-run-key"},
                {"title": "Plain", "url": "http://plain.example.com/"},
            ],
        });
        let mut attempt = Attempt::default();
        for (kind, data) in [
            (
                "tool_start",
                json!({"name": "web_search", "toolCallId": "call-1", "args": {"query": "Pi"}}),
            ),
            (
                "tool_end",
                json!({"name": "web_search", "toolCallId": "call-1", "success": true, "details": found}),
            ),
            // The same query again: the same pages, nothing new to keep.
            (
                "tool_end",
                json!({"name": "web_search", "toolCallId": "call-2", "success": true, "details": found}),
            ),
            (
                "tool_end",
                json!({"name": "read_attachment", "toolCallId": "call-3", "success": false,
                       "message": "assistant_attachment_not_found: Unknown attachment"}),
            ),
        ] {
            host.on_event(&run, &event(kind, data), &mut attempt)
                .await
                .unwrap();
        }
        assert!(attempt.progressed, "a tool call may have cost something");

        let saved = store.load_detail(&sid).unwrap().messages[0].sources.clone();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0]["url"], "https://pi.dev/");
        assert_eq!(saved[0]["excerpt"], crate::redact::REDACTED);
        let published: Vec<(String, Value)> = env
            .events
            .lock()
            .unwrap()
            .iter()
            .map(|e| (e.r#type.clone(), e.data.clone()))
            .collect();
        let kinds: Vec<&str> = published.iter().map(|(kind, _)| kind.as_str()).collect();
        assert_eq!(
            kinds,
            ["tool_start", "sources", "tool_end", "tool_end", "tool_end"]
        );
        assert_eq!(
            published[0].1,
            json!({"messageId": run.message_id, "name": "web_search", "toolCallId": "call-1",
                   "args": {"query": "Pi"}})
        );
        assert_eq!(
            published[1].1,
            json!({"messageId": run.message_id, "sources": saved})
        );
        assert_eq!(published[2].1["success"], true);
        assert_eq!(
            published[4].1,
            json!({"messageId": run.message_id, "name": "read_attachment", "toolCallId": "call-3",
                   "success": false, "code": "assistant_attachment_not_found"})
        );

        let malformed = event("tool_end", json!({"name": "web_search", "success": true}));
        assert_eq!(
            host.on_event(&run, &malformed, &mut attempt)
                .await
                .unwrap_err()
                .code,
            PROTOCOL
        );

        // A query never shows the run's key.
        let keyed = event(
            "tool_start",
            json!({"name": "web_search", "toolCallId": "call-4",
                   "args": {"query": "about test-opaque-run-key"}}),
        );
        host.on_event(&run, &keyed, &mut attempt).await.unwrap();
        let shown = env.events.lock().unwrap().last().unwrap().data.clone();
        assert_eq!(
            shown["args"]["query"],
            format!("about {}", crate::redact::REDACTED)
        );
    }

    #[test]
    fn only_shown_text_or_counted_tokens_make_an_attempt_unrepeatable() {
        let zero = json!({"usage": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 0}});
        assert!(!counts_tokens(&zero));
        assert!(!counts_tokens(&json!({})));
        assert!(counts_tokens(&json!({"usage": {"input": 12, "output": 0}})));
        assert!(counts_tokens(&json!({"totalTokens": 3})));
    }

    #[tokio::test]
    async fn the_model_catalog_is_fetched_again_when_stale_or_missing_a_model() {
        let (_config, env, host) = fixture_with_env();
        host.models("ofox.ai").await.unwrap();
        host.models("ofox.ai").await.unwrap();
        assert_eq!(
            env.fetches.load(Ordering::SeqCst),
            1,
            "fresh catalogs are reused"
        );

        // A model the cached catalog lacks: one fresh look before refusing.
        env.catalog.lock().unwrap().push("new/model".into());
        assert_eq!(
            host.model("ofox.ai", "new/model").await.unwrap().id,
            "new/model"
        );
        assert_eq!(env.fetches.load(Ordering::SeqCst), 2);
        assert_eq!(
            host.model("ofox.ai", "gone/model").await.unwrap_err(),
            MODEL_UNAVAILABLE
        );
        assert_eq!(env.fetches.load(Ordering::SeqCst), 3);

        // After the TTL the catalog is fetched again.
        age_catalogs(&host);
        host.models("ofox.ai").await.unwrap();
        assert_eq!(env.fetches.load(Ordering::SeqCst), 4);

        // A run that found its model gone drops the catalog.
        host.forget_models("ofox.ai");
        host.models("ofox.ai").await.unwrap();
        assert_eq!(env.fetches.load(Ordering::SeqCst), 5);
        // Each lookup asked both sources.
        assert_eq!(env.anthropic_fetches.load(Ordering::SeqCst), 5);
    }

    /// Make every cached catalog source older than [`MODELS_TTL`], and every
    /// failed read older than [`FAILED_SOURCE_RETRY`].
    fn age_catalogs(host: &AssistantHost) {
        for cached in host.models.lock().unwrap().values_mut() {
            if let Some((fetched, _)) = &mut cached.rows {
                *fetched -= MODELS_TTL;
            }
            if let Some((failed, _)) = &mut cached.failed {
                *failed -= FAILED_SOURCE_RETRY;
            }
        }
    }

    fn catalog_ids(merged: &catalog::Catalog) -> Vec<&str> {
        merged.models.iter().map(|m| m.id.as_str()).collect()
    }

    #[tokio::test]
    async fn a_catalog_source_that_fails_falls_back_to_its_own_last_copy() {
        let (_config, env, host) = fixture_with_env();
        *env.anthropic.lock().unwrap() = vec!["anthropic/claude-test".into()];
        let merged = host.models("ofox.ai").await.unwrap();
        assert_eq!(
            catalog_ids(&merged),
            ["test/model", "anthropic/claude-test"]
        );
        assert!(merged.partial.is_empty());

        // Both copies go stale and the Anthropic catalog goes down: `/v1` is
        // read again, Claude comes from its last copy.
        age_catalogs(&host);
        env.down.lock().unwrap().insert(catalog::Source::Anthropic);
        env.catalog.lock().unwrap().push("new/model".into());
        let merged = host.models("ofox.ai").await.unwrap();
        assert_eq!(
            catalog_ids(&merged),
            ["test/model", "new/model", "anthropic/claude-test"]
        );
        assert!(merged.partial.is_empty());
        assert_eq!(
            host.model("ofox.ai", "anthropic/claude-test")
                .await
                .unwrap()
                .id,
            "anthropic/claude-test"
        );

        // With no copy to fall back to, the source is named and the rest is
        // offered.
        host.forget_models("ofox.ai");
        let merged = host.models("ofox.ai").await.unwrap();
        assert_eq!(catalog_ids(&merged), ["test/model", "new/model"]);
        assert_eq!(merged.partial, [catalog::Source::Anthropic]);
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(boot["partial"], json!(["anthropic"]));
        assert_eq!(boot["models"].as_array().unwrap().len(), 2);
        assert_eq!(boot["defaultModelId"], "test/model");
        assert_eq!(boot["modelUnavailableReason"], Value::Null);

        // `/v1` down instead: Claude alone is offered.
        env.down.lock().unwrap().clear();
        env.down.lock().unwrap().insert(catalog::Source::V1);
        host.forget_models("ofox.ai");
        let merged = host.models("ofox.ai").await.unwrap();
        assert_eq!(catalog_ids(&merged), ["anthropic/claude-test"]);
        assert_eq!(merged.partial, [catalog::Source::V1]);

        // Both down with no copy: the error of before.
        env.down.lock().unwrap().insert(catalog::Source::Anthropic);
        host.forget_models("ofox.ai");
        assert_eq!(
            host.models("ofox.ai").await.unwrap_err(),
            "assistant_catalog_unavailable"
        );
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(
            boot["modelUnavailableReason"],
            "assistant_catalog_unavailable"
        );
        assert_eq!(boot["models"], json!([]));
        assert_eq!(boot["partial"], json!([]));
        assert_eq!(boot["defaultModelId"], Value::Null);
    }

    #[tokio::test]
    async fn a_failed_catalog_source_is_not_asked_again_at_once() {
        let (_config, env, host) = fixture_with_env();
        let anthropic_reads = || env.anthropic_fetches.load(Ordering::SeqCst);
        env.down.lock().unwrap().insert(catalog::Source::Anthropic);
        assert_eq!(
            host.models("ofox.ai").await.unwrap().partial,
            [catalog::Source::Anthropic]
        );
        // What one send reads: the model, then the search price.
        host.model("ofox.ai", "test/model").await.unwrap();
        assert_eq!(
            host.models("ofox.ai").await.unwrap().partial,
            [catalog::Source::Anthropic]
        );
        assert_eq!(
            anthropic_reads(),
            1,
            "a failed read is not repeated at once"
        );

        // A lookup that misses asks every source again.
        assert_eq!(
            host.model("ofox.ai", "gone/model").await.unwrap_err(),
            MODEL_UNAVAILABLE
        );
        assert_eq!(anthropic_reads(), 2);

        // Back up, but asked again only after the interval.
        env.down.lock().unwrap().clear();
        *env.anthropic.lock().unwrap() = vec!["anthropic/claude-test".into()];
        host.models("ofox.ai").await.unwrap();
        assert_eq!(anthropic_reads(), 2);
        age_catalogs(&host);
        let merged = host.models("ofox.ai").await.unwrap();
        assert_eq!(anthropic_reads(), 3);
        assert_eq!(
            catalog_ids(&merged),
            ["test/model", "anthropic/claude-test"]
        );
        assert!(merged.partial.is_empty());

        // Down again with a copy: the copy is served, the host not asked
        // again until the interval is over.
        age_catalogs(&host);
        env.down.lock().unwrap().insert(catalog::Source::Anthropic);
        for _ in 0..3 {
            let merged = host.models("ofox.ai").await.unwrap();
            assert_eq!(
                catalog_ids(&merged),
                ["test/model", "anthropic/claude-test"]
            );
        }
        assert_eq!(anthropic_reads(), 4);
    }

    #[tokio::test]
    async fn opening_the_page_asks_a_failed_catalog_source_again_at_once() {
        let (_config, env, host) = fixture_with_env();
        let anthropic_reads = || env.anthropic_fetches.load(Ordering::SeqCst);
        let boot_ids = |boot: &Value| -> Vec<String> {
            boot["models"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["id"].as_str().unwrap().to_owned())
                .collect()
        };
        *env.anthropic.lock().unwrap() = vec!["anthropic/claude-test".into()];
        host.models("ofox.ai").await.unwrap();
        age_catalogs(&host);
        env.down.lock().unwrap().insert(catalog::Source::Anthropic);
        // The read fails: the stale copy stands in.
        host.models("ofox.ai").await.unwrap();
        assert_eq!(anthropic_reads(), 2);

        // Send-time reads within the pause do not ask again.
        host.model("ofox.ai", "test/model").await.unwrap();
        host.models("ofox.ai").await.unwrap();
        assert_eq!(anthropic_reads(), 2);

        // Opening the page (or Retry) does, and keeps the copy when that
        // read fails too.
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(anthropic_reads(), 3);
        assert_eq!(boot_ids(&boot), ["test/model", "anthropic/claude-test"]);
        assert_eq!(boot["partial"], json!([]));
        // That failure pauses send-time reads again.
        host.models("ofox.ai").await.unwrap();
        assert_eq!(anthropic_reads(), 3);

        // Back up: the next page read gets the new rows at once.
        env.down.lock().unwrap().clear();
        env.anthropic
            .lock()
            .unwrap()
            .push("anthropic/claude-new".into());
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(anthropic_reads(), 4);
        assert_eq!(
            boot_ids(&boot),
            [
                "test/model",
                "anthropic/claude-test",
                "anthropic/claude-new"
            ]
        );
        // Fresh rows are not read again.
        host.bootstrap().await.unwrap();
        assert_eq!(anthropic_reads(), 4);

        // With no copy, each page read asks again and reports the gap.
        host.forget_models("ofox.ai");
        env.down.lock().unwrap().insert(catalog::Source::Anthropic);
        for read in [5, 6] {
            let boot = host.bootstrap().await.unwrap();
            assert_eq!(anthropic_reads(), read);
            assert_eq!(boot["partial"], json!(["anthropic"]));
            assert_eq!(boot_ids(&boot), ["test/model"]);
        }
        host.models("ofox.ai").await.unwrap();
        assert_eq!(anthropic_reads(), 6, "send-time reads stay paused");
    }

    /// Claude as `/anthropic/v1/models` lists it: the priciest first.
    const CLAUDE_IN_CATALOG_ORDER: [&str; 3] = [
        "anthropic/claude-fable-5",
        "anthropic/claude-opus-5",
        "anthropic/claude-haiku-5.5",
    ];

    fn create_request(value: Value) -> CreateRequest {
        serde_json::from_value(value).unwrap()
    }

    fn remembered_model(host: &AssistantHost) -> Option<String> {
        host.store(&identity().owner)
            .unwrap()
            .remembered_model()
            .unwrap()
    }

    fn settings_request(value: Value) -> SetPreferencesRequest {
        serde_json::from_value(value).unwrap()
    }

    #[tokio::test]
    async fn the_settings_are_saved_for_the_signed_in_account_without_a_known_key() {
        let (config, _env, host) = fixture_with_env();
        assert_eq!(
            host.get_preferences().await.unwrap(),
            Preferences::default()
        );
        let key = "sk-of-a-key-this-process-handed-out";
        host.remember_key(key);
        let saved = host
            .set_preferences(settings_request(json!({
                "instructions": format!("Sign as {key}"),
                "autoTitle": false,
                "notifyOnFinish": true,
            })))
            .await
            .unwrap();
        let expected = Preferences {
            instructions: format!("Sign as {}", crate::redact::REDACTED),
            auto_title: false,
            notify_on_finish: true,
        };
        assert_eq!(saved, expected);
        assert_eq!(host.get_preferences().await.unwrap(), expected);
        let store = host.store(&identity().owner).unwrap();
        assert_eq!(store.preferences().unwrap(), expected);
        // A damaged file must be surfaced to the settings editor.
        let prefs = config
            .path()
            .join("assistant")
            .join(identity().owner)
            .join("prefs.json");
        std::fs::write(&prefs, "damaged").unwrap();
        assert_eq!(
            host.get_preferences().await.unwrap_err(),
            "assistant_invalid_preferences"
        );
        let too_long = settings_request(json!({
            "instructions": "a".repeat(4001), "autoTitle": true, "notifyOnFinish": true,
        }));
        assert_eq!(
            host.set_preferences(too_long).await.unwrap_err(),
            "assistant_instructions_too_long"
        );
    }

    #[tokio::test]
    async fn settings_saved_for_another_account_or_authority_are_refused() {
        let (_config, host) = fixture();
        let settings = json!({"instructions": "x", "autoTitle": false, "notifyOnFinish": false});
        for (owner, generation) in [
            ("b".repeat(64), host.generation()),
            (identity().owner, host.generation() + 1),
        ] {
            let mut request = settings.clone();
            request["expectedOwner"] = json!(owner);
            request["expectedGeneration"] = json!(generation);
            assert_eq!(
                host.set_preferences(settings_request(request))
                    .await
                    .unwrap_err(),
                IDENTITY_CHANGED
            );
        }
        assert_eq!(
            host.get_preferences().await.unwrap(),
            Preferences::default()
        );
    }

    #[tokio::test]
    async fn with_v1_down_a_new_conversation_starts_on_the_cheapest_claude() {
        let (_config, env, host) = fixture_with_env();
        *env.anthropic.lock().unwrap() = CLAUDE_IN_CATALOG_ORDER.map(str::to_owned).to_vec();
        env.down.lock().unwrap().insert(catalog::Source::V1);
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(boot["partial"], json!(["v1"]));
        assert_eq!(boot["defaultModelId"], "anthropic/claude-haiku-5.5");
        let session = host
            .create_session(create_request(json!({})))
            .await
            .unwrap();
        assert_eq!(session.model_id, "anthropic/claude-haiku-5.5");
    }

    #[tokio::test]
    async fn a_conversation_created_while_models_are_missing_keeps_the_remembered_model() {
        let (_config, env, host) = fixture_with_env();
        *env.anthropic.lock().unwrap() = CLAUDE_IN_CATALOG_ORDER.map(str::to_owned).to_vec();
        host.store(&identity().owner)
            .unwrap()
            .remember_model("test/model")
            .unwrap();
        env.down.lock().unwrap().insert(catalog::Source::V1);
        // What the renderer sends unless the user picked: the default it
        // shows, or nothing.
        for request in [json!({"modelId": "anthropic/claude-haiku-5.5"}), json!({})] {
            let session = host.create_session(create_request(request)).await.unwrap();
            assert_eq!(session.model_id, "anthropic/claude-haiku-5.5");
            assert_eq!(remembered_model(&host).as_deref(), Some("test/model"));
        }
        // Once `/v1` is back, the remembered model is the default again.
        env.down.lock().unwrap().clear();
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(boot["partial"], json!([]));
        assert_eq!(boot["defaultModelId"], "test/model");
    }

    #[tokio::test]
    async fn a_model_the_user_picked_is_remembered_even_while_models_are_missing() {
        let (_config, env, host) = fixture_with_env();
        *env.anthropic.lock().unwrap() = CLAUDE_IN_CATALOG_ORDER.map(str::to_owned).to_vec();
        host.store(&identity().owner)
            .unwrap()
            .remember_model("test/model")
            .unwrap();
        env.down.lock().unwrap().insert(catalog::Source::V1);
        let picked = json!({"modelId": "anthropic/claude-opus-5", "modelPicked": true});
        host.create_session(create_request(picked)).await.unwrap();
        assert_eq!(
            remembered_model(&host).as_deref(),
            Some("anthropic/claude-opus-5")
        );
        // With every source read, the default a conversation starts on is
        // remembered, picked or not, as before. Here the remembered model
        // is gone from the catalog, so the default is the first preferred one.
        env.down.lock().unwrap().clear();
        host.bootstrap().await.unwrap();
        host.store(&identity().owner)
            .unwrap()
            .remember_model("gone/model")
            .unwrap();
        let session = host
            .create_session(create_request(json!({})))
            .await
            .unwrap();
        assert_eq!(session.model_id, "anthropic/claude-haiku-5.5");
        assert_eq!(
            remembered_model(&host).as_deref(),
            Some("anthropic/claude-haiku-5.5")
        );
    }

    #[tokio::test]
    async fn a_stale_default_from_an_earlier_outage_does_not_replace_the_remembered_model() {
        let (_config, env, host) = fixture_with_env();
        *env.anthropic.lock().unwrap() = CLAUDE_IN_CATALOG_ORDER.map(str::to_owned).to_vec();
        host.store(&identity().owner)
            .unwrap()
            .remember_model("test/model")
            .unwrap();
        // The page opened while `/v1` was down and showed the Claude default.
        env.down.lock().unwrap().insert(catalog::Source::V1);
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(boot["defaultModelId"], "anthropic/claude-haiku-5.5");
        // `/v1` is back, but the page still sends what it showed, unpicked.
        env.down.lock().unwrap().clear();
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(boot["partial"], json!([]));
        assert_eq!(boot["defaultModelId"], "test/model");
        let session = host
            .create_session(create_request(
                json!({"modelId": "anthropic/claude-haiku-5.5"}),
            ))
            .await
            .unwrap();
        // The conversation uses what the user was shown ...
        assert_eq!(session.model_id, "anthropic/claude-haiku-5.5");
        // ... and the remembered choice is the user's, not the stand-in.
        assert_eq!(remembered_model(&host).as_deref(), Some("test/model"));

        // A pick is still remembered.
        let picked = json!({"modelId": "anthropic/claude-haiku-5.5", "modelPicked": true});
        host.create_session(create_request(picked)).await.unwrap();
        assert_eq!(
            remembered_model(&host).as_deref(),
            Some("anthropic/claude-haiku-5.5")
        );
    }

    #[tokio::test]
    async fn an_unpicked_model_that_is_the_current_default_is_remembered_with_a_complete_catalog() {
        let (_config, env, host) = fixture_with_env();
        *env.anthropic.lock().unwrap() = CLAUDE_IN_CATALOG_ORDER.map(str::to_owned).to_vec();
        // Nothing remembered yet: the default is the first preferred model.
        assert_eq!(remembered_model(&host), None);
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(boot["partial"], json!([]));
        assert_eq!(boot["defaultModelId"], "anthropic/claude-haiku-5.5");
        // The page sends the default it shows, by name and unpicked.
        let session = host
            .create_session(create_request(
                json!({"modelId": "anthropic/claude-haiku-5.5"}),
            ))
            .await
            .unwrap();
        assert_eq!(session.model_id, "anthropic/claude-haiku-5.5");
        assert_eq!(
            remembered_model(&host).as_deref(),
            Some("anthropic/claude-haiku-5.5")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn opening_the_page_waits_only_briefly_for_a_hanging_source_whose_copy_stands_in() {
        let (_config, env, host) = fixture_with_env();
        let anthropic_reads = || env.anthropic_fetches.load(Ordering::SeqCst);
        *env.anthropic.lock().unwrap() = vec!["anthropic/claude-test".into()];
        host.models("ofox.ai").await.unwrap();
        // The copy goes stale, then the source hangs until the client gives up.
        age_catalogs(&host);
        env.hanging
            .lock()
            .unwrap()
            .insert(catalog::Source::Anthropic);
        host.models("ofox.ai").await.unwrap();
        assert_eq!(anthropic_reads(), 2);

        // Opening the page asks again, but opens on the copy within seconds.
        let opened = tokio::time::Instant::now();
        let boot = host.bootstrap().await.unwrap();
        assert!(
            opened.elapsed() <= PAGE_RETRY_WITH_COPY,
            "{:?}",
            opened.elapsed()
        );
        assert_eq!(anthropic_reads(), 3);
        assert_eq!(boot["models"][1]["id"], "anthropic/claude-test");
        assert_eq!(boot["partial"], json!([]));
        // Giving up counts as a failure: sends do not ask again at once.
        host.models("ofox.ai").await.unwrap();
        assert_eq!(anthropic_reads(), 3);

        // With no copy to show, the page waits for the read to end.
        host.forget_models("ofox.ai");
        let opened = tokio::time::Instant::now();
        let boot = host.bootstrap().await.unwrap();
        assert!(opened.elapsed() >= Duration::from_secs(15));
        assert_eq!(boot["partial"], json!(["anthropic"]));
    }

    #[tokio::test]
    async fn media_models_are_kept_but_not_offered_for_conversations_yet() {
        let (_config, env, host) = fixture_with_env();
        let video: catalog::Model = serde_json::from_value(json!({
            "id": "video/model", "name": "Video", "contextWindow": 0, "maxOutputTokens": 0,
            "supportsImages": false, "inputModalities": ["text"],
            "supportedEndpoints": ["/v1/videos"], "inputPricePerMillion": null,
            "outputPricePerMillion": null, "pricing": {}, "cost": {}, "pricingKnown": false,
            "kind": "video",
        }))
        .unwrap();
        env.media.lock().unwrap().push(video);
        let merged = host.models("ofox.ai").await.unwrap();
        assert_eq!(catalog_ids(&merged), ["test/model", "video/model"]);
        assert_eq!(
            host.model("ofox.ai", "video/model").await.unwrap_err(),
            MODEL_UNAVAILABLE
        );
        let create: CreateRequest =
            serde_json::from_value(json!({"modelId": "video/model"})).unwrap();
        assert_eq!(
            host.create_session(create).await.unwrap_err(),
            MODEL_UNAVAILABLE
        );
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(boot["models"].as_array().unwrap().len(), 1);
        assert_eq!(boot["models"][0]["id"], "test/model");
        assert_eq!(boot["models"][0]["kind"], "chat");
        assert_eq!(boot["defaultModelId"], "test/model");
    }

    #[tokio::test]
    async fn aggregate_usage_keeps_trash_and_other_accounts_separate_without_getting_a_key() {
        let (config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        store.mutate(&sid, |record| {
            record.session.deleted_at = Some(1);
            record.usage = json!({"modelRequests":1,"inputTokens":40,"searchCount":2,"estimatedCostUsd":"0.123456789123456789"});
            Ok(())
        }).unwrap();
        let other = AssistantStore::for_owner(config.path(), &"b".repeat(64)).unwrap();
        let other_sid = other.create("test/model", false).unwrap().session.id;
        other
            .mutate(&other_sid, |record| {
                record.usage = json!({"inputTokens":999,"estimatedCostUsd":"9"});
                Ok(())
            })
            .unwrap();
        let summary = host.usage_summary().await.unwrap();
        assert_eq!(summary["inputTokens"], 40);
        assert_eq!(summary["searchCount"], 2);
        assert_eq!(summary["estimatedCostUsd"], "0.123456789123456789");
        assert_eq!(env.fetches.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn backup_and_restore_dialogs_recheck_authority_and_keep_cancel_quiet() {
        let (_config, host) = fixture();
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("test/model", false)
            .unwrap()
            .session
            .id;
        let authority = TransferRequest {
            exclude_videos: false,
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        };
        assert!(host
            .backup(authority.clone(), || Ok(None))
            .await
            .unwrap()
            .is_none());
        let wrong = TransferRequest {
            expected_owner: "b".repeat(64),
            ..authority.clone()
        };
        assert_eq!(
            host.backup(wrong, || panic!("stale owner must not open picker"))
                .await
                .unwrap_err(),
            IDENTITY_CHANGED
        );
        let out = tempfile::tempdir().unwrap();
        let archive = out.path().join("backup.zip");
        let selected = archive.clone();
        let backup = host
            .backup(authority, move || Ok(Some(selected)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!((backup.sessions, backup.skipped), (1, 0));
        let (_target_config, target) = fixture();
        let request = TransferRequest {
            exclude_videos: false,
            expected_owner: identity().owner,
            expected_generation: target.generation(),
        };
        assert!(target
            .restore(request.clone(), || Ok(None))
            .await
            .unwrap()
            .is_none());
        let changed = target.clone();
        let selected = archive.clone();
        assert_eq!(
            target
                .restore(request, move || {
                    changed.generation.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(selected))
                })
                .await
                .unwrap_err(),
            IDENTITY_CHANGED
        );
        assert!(target
            .list_sessions(false, "")
            .await
            .unwrap()
            .sessions
            .is_empty());
        let request = TransferRequest {
            exclude_videos: false,
            expected_owner: identity().owner,
            expected_generation: target.generation(),
        };
        let report = target
            .restore(request, move || Ok(Some(archive)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!((report.imported, report.conflicts), (1, 0));
        assert!(report.warning.is_none());
        assert_eq!(
            target.get_session(&sid).await.unwrap().session.model_id,
            "test/model"
        );
    }

    #[tokio::test]
    async fn backup_and_restore_wait_for_a_live_reply_without_opening_a_dialog() {
        let (_config, host) = fixture();
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("test/model", false)
            .unwrap()
            .session
            .id;
        host.register_run(control(&sid), host.generation(), || Ok(()))
            .unwrap();
        let authority = TransferRequest {
            exclude_videos: false,
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        };
        assert_eq!(
            host.backup(authority.clone(), || panic!("no dialog while a reply runs"))
                .await
                .unwrap_err(),
            "assistant_transfer_busy"
        );
        assert_eq!(
            host.restore(authority, || panic!("no dialog while a reply runs"))
                .await
                .unwrap_err(),
            "assistant_transfer_busy"
        );
    }

    #[tokio::test]
    async fn backups_and_exports_leave_out_the_stored_assistant_key() {
        let (_config, env, host) = fixture_with_env();
        let key = "synthetic-stored-assistant-key-0123456789";
        *env.stored_key.lock().unwrap() = Some(key.into());
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        store
            .mutate(&sid, |record| {
                record.session.draft = format!("pasted {key}");
                Ok(())
            })
            .unwrap();
        let out = tempfile::tempdir().unwrap();
        let archive = out.path().join("backup.zip");
        let selected = archive.clone();
        let authority = TransferRequest {
            exclude_videos: false,
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        };
        host.backup(authority, move || Ok(Some(selected)))
            .await
            .unwrap()
            .unwrap();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&archive).unwrap()).unwrap();
        for index in 0..zip.len() {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut zip.by_index(index).unwrap(), &mut text).unwrap();
            assert!(!text.contains(key));
        }
        let path = out.path().join("export.md");
        let selected = path.clone();
        host.export_markdown(
            export_request(&host, &sid, &format!("# Chat\n\n{key}")),
            move || Ok(Some(selected)),
        )
        .await
        .unwrap();
        assert!(!std::fs::read_to_string(path).unwrap().contains(key));
    }

    #[tokio::test]
    async fn restore_refuses_an_archive_holding_the_stored_assistant_key() {
        let (_source, source) = fixture();
        let key = "synthetic-stored-assistant-key-0123456789";
        let store = source.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        store
            .mutate(&sid, |record| {
                record.session.draft = format!("pasted {key}");
                Ok(())
            })
            .unwrap();
        // Written without knowing the key, as by a process that never saw it.
        let out = tempfile::tempdir().unwrap();
        let archive = out.path().join("backup.zip");
        store.backup(&archive, &[], || Ok(())).unwrap();
        let (_config, env, target) = fixture_with_env();
        *env.stored_key.lock().unwrap() = Some(key.into());
        let request = TransferRequest {
            exclude_videos: false,
            expected_owner: identity().owner,
            expected_generation: target.generation(),
        };
        assert_eq!(
            target
                .restore(request, move || Ok(Some(archive)))
                .await
                .unwrap_err(),
            "assistant_backup_contains_key"
        );
        assert!(target
            .list_sessions(false, "")
            .await
            .unwrap()
            .sessions
            .is_empty());
    }

    fn export_request(host: &AssistantHost, sid: &str, markdown: &str) -> ExportMarkdownRequest {
        ExportMarkdownRequest {
            authority: DeleteRequest {
                session_id: sid.into(),
                expected_owner: identity().owner,
                expected_generation: host.generation(),
            },
            markdown: markdown.into(),
        }
    }

    #[tokio::test]
    async fn markdown_export_saves_privately_without_the_managed_key_and_can_be_cancelled() {
        let (_config, host) = fixture();
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("test/model", false)
            .unwrap()
            .session
            .id;
        let destination = tempfile::tempdir().unwrap();
        let path = destination.path().join("会話.md");
        let selected = path.clone();
        host.remember_key("synthetic-export-key-1234567890");
        let request = export_request(&host, &sid, "# 会話\n\nsynthetic-export-key-1234567890");
        assert!(host
            .export_markdown(request.clone(), move || Ok(Some(selected)))
            .await
            .unwrap());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("# 会話"));
        assert!(!saved.contains("synthetic-export-key-1234567890"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(!host.export_markdown(request, || Ok(None)).await.unwrap());
        assert_eq!(std::fs::read_to_string(path).unwrap(), saved);
    }

    #[tokio::test]
    async fn markdown_export_refuses_stale_authority_and_unsafe_destinations() {
        let (config, host) = fixture();
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("test/model", false)
            .unwrap()
            .session
            .id;
        let stale = export_request(&host, &sid, "private");
        let destination = tempfile::tempdir().unwrap();
        let path = destination.path().join("export.md");
        let selected = path.clone();
        let changed = host.clone();
        assert_eq!(
            host.export_markdown(stale.clone(), move || {
                changed.generation.fetch_add(1, Ordering::SeqCst);
                Ok(Some(selected))
            })
            .await
            .unwrap_err(),
            IDENTITY_CHANGED
        );
        assert!(!path.exists());
        assert_eq!(
            host.export_markdown(stale, || panic!("no dialog for stale authority"))
                .await
                .unwrap_err(),
            IDENTITY_CHANGED
        );
        let protected = config.path().join("settings.md");
        std::fs::write(&protected, "keep").unwrap();
        let selected = protected.clone();
        assert_eq!(
            host.export_markdown(export_request(&host, &sid, "replace"), move || Ok(Some(
                selected
            )))
            .await
            .unwrap_err(),
            "assistant_export_destination_invalid"
        );
        assert_eq!(std::fs::read_to_string(protected).unwrap(), "keep");
        #[cfg(unix)]
        {
            let target = destination.path().join("keep.md");
            std::fs::write(&target, "keep").unwrap();
            let linked = destination.path().join("link.md");
            std::os::unix::fs::symlink(&target, &linked).unwrap();
            assert_eq!(
                host.export_markdown(export_request(&host, &sid, "replace"), move || Ok(Some(
                    linked
                )))
                .await
                .unwrap_err(),
                "assistant_export_destination_invalid"
            );
            assert_eq!(std::fs::read_to_string(target).unwrap(), "keep");
        }
    }

    #[tokio::test]
    async fn permanent_deletion_checks_the_confirmed_account_and_generation() {
        let (_config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        store
            .update(
                &serde_json::from_value(json!({"sessionId":sid,"deleted":true})).unwrap(),
                || Ok(()),
            )
            .unwrap();
        let request = DeleteRequest {
            session_id: sid.clone(),
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        };
        let wrong_owner = DeleteRequest {
            expected_owner: "b".repeat(64),
            ..request.clone()
        };
        assert_eq!(
            host.delete_session(wrong_owner).await.unwrap_err(),
            IDENTITY_CHANGED
        );
        let stale = DeleteRequest {
            expected_generation: request.expected_generation + 1,
            ..request.clone()
        };
        assert_eq!(
            host.delete_session(stale).await.unwrap_err(),
            IDENTITY_CHANGED
        );
        assert!(store.load_record(&sid).is_ok());
        host.delete_session(request).await.unwrap();
        assert!(store.load_record(&sid).is_err());
        assert!(host
            .list_sessions(true, "")
            .await
            .unwrap()
            .sessions
            .is_empty());
    }

    fn trashed_session(store: &AssistantStore) -> String {
        let sid = store.create("test/model", false).unwrap().session.id;
        store
            .update(
                &serde_json::from_value(json!({"sessionId":sid,"deleted":true})).unwrap(),
                || Ok(()),
            )
            .unwrap();
        sid
    }

    fn set_saved_run(store: &AssistantStore, sid: &str, running: bool) {
        store
            .mutate(sid, |record| {
                record.session.active_run = running.then(|| RunRef {
                    run_id: id(),
                    operation_id: id(),
                });
                Ok(())
            })
            .unwrap();
    }

    fn empty_trash_request(host: &AssistantHost) -> EmptyTrashRequest {
        EmptyTrashRequest {
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        }
    }

    /// The names in the account's folder, sorted: session folders, tombstones.
    fn account_folder(config: &std::path::Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(config.join("assistant").join(identity().owner))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn emptying_the_trash_deletes_every_idle_trashed_conversation_from_disk() {
        let (config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let kept = store.create("test/model", false).unwrap().session.id;
        let (first, second) = (trashed_session(&store), trashed_session(&store));
        std::fs::write(store.native_history_path(&second).unwrap(), b"history").unwrap();
        std::fs::write(store.attachment_dir(&second).unwrap().join(id()), b"copy").unwrap();
        // A run the previous process left behind is settled, as a single
        // permanent deletion settles it, and the conversation goes.
        let left_behind = trashed_session(&store);
        set_saved_run(&store, &left_behind, true);
        // A reply still streaming keeps its conversation.
        let replying = trashed_session(&store);
        set_saved_run(&store, &replying, true);
        host.runs
            .lock()
            .unwrap()
            .insert(replying.clone(), control(&replying));

        let report = host.empty_trash(empty_trash_request(&host)).await.unwrap();
        assert_eq!(
            report,
            EmptyTrashReport {
                deleted: 3,
                failed: 1
            }
        );
        let mut remaining = vec![kept.clone(), replying.clone()];
        remaining.sort();
        assert_eq!(account_folder(config.path()), remaining);
        for gone in [&first, &second, &left_behind] {
            assert_eq!(
                store.load_record(gone).unwrap_err(),
                "assistant_session_not_found"
            );
        }

        // `trashCount` counts what is left, and the live list is untouched.
        let trash = host.list_sessions(true, "").await.unwrap();
        assert_eq!(trash.trash_count, 1);
        assert_eq!(trash.sessions[0].id, replying);
        let live = host.list_sessions(false, "").await.unwrap();
        assert_eq!(live.trash_count, 1);
        assert_eq!(live.sessions.len(), 1);
        assert_eq!(live.sessions[0].id, kept);

        // Once its reply ended, the next emptying takes the rest.
        host.runs.lock().unwrap().remove(&replying);
        set_saved_run(&store, &replying, false);
        let report = host.empty_trash(empty_trash_request(&host)).await.unwrap();
        assert_eq!(
            report,
            EmptyTrashReport {
                deleted: 1,
                failed: 0
            }
        );
        assert_eq!(account_folder(config.path()), [kept]);
        assert_eq!(host.list_sessions(false, "").await.unwrap().trash_count, 0);
        let report = host.empty_trash(empty_trash_request(&host)).await.unwrap();
        assert_eq!(report, EmptyTrashReport::default());
    }

    #[tokio::test]
    async fn emptying_the_trash_names_its_counts_as_the_renderer_reads_them() {
        let (_config, host) = fixture();
        let report = host.empty_trash(empty_trash_request(&host)).await.unwrap();
        assert_eq!(
            serde_json::to_value(report).unwrap(),
            json!({"deleted": 0, "failed": 0})
        );
    }

    #[tokio::test]
    async fn emptying_the_trash_checks_the_confirmed_account_and_generation() {
        let (config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = trashed_session(&store);
        let wrong_owner = EmptyTrashRequest {
            expected_owner: "b".repeat(64),
            ..empty_trash_request(&host)
        };
        let stale = EmptyTrashRequest {
            expected_generation: host.generation() + 1,
            ..empty_trash_request(&host)
        };
        for request in [wrong_owner, stale] {
            assert_eq!(
                host.empty_trash(request).await.unwrap_err(),
                IDENTITY_CHANGED
            );
        }
        assert_eq!(account_folder(config.path()), [sid]);
    }

    #[tokio::test]
    async fn a_conversation_restored_while_the_trash_is_emptied_stays_and_is_no_failure() {
        let (_config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let restored = trashed_session(&store);
        std::thread::sleep(std::time::Duration::from_millis(5));
        // Newer, so it is emptied first.
        let gone = trashed_session(&store);
        // Holding the other one's history lock parks the loop at it.
        let lock = host
            .native_lock(&session_key(&identity().owner, &restored))
            .unwrap();
        let held = lock.lock().await;
        let emptying = tokio::spawn({
            let (host, request) = (host.clone(), empty_trash_request(&host));
            async move { host.empty_trash(request).await }
        });
        // Once `gone` is deleted, the trash was listed and the loop waits at `restored`.
        for _ in 0..500 {
            if store.load_record(&gone).is_err() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(store.load_record(&gone).is_err());
        // The user presses Undo.
        let undo: UpdateRequest =
            serde_json::from_value(json!({"sessionId": restored, "deleted": false})).unwrap();
        store.update(&undo, || Ok(())).unwrap();
        drop(held);

        let report = emptying.await.unwrap().unwrap();
        assert_eq!(
            report,
            EmptyTrashReport {
                deleted: 1,
                failed: 0
            }
        );
        assert!(store
            .load_record(&restored)
            .unwrap()
            .session
            .deleted_at
            .is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_conversation_that_cannot_be_removed_does_not_stop_the_others() {
        let (config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let other = trashed_session(&store);
        std::thread::sleep(std::time::Duration::from_millis(5));
        // The newest trashed one is emptied first, so the loop has to go on
        // past its failure to reach the other.
        let blocked = trashed_session(&store);
        assert_eq!(store.list(true, "").unwrap().sessions[0].id, blocked);
        // A link where the deletion's private tombstone goes is refused.
        let folder = config.path().join("assistant").join(identity().owner);
        let outside = config.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, folder.join(format!(".deleting-{blocked}"))).unwrap();

        let report = host.empty_trash(empty_trash_request(&host)).await.unwrap();
        assert_eq!(
            report,
            EmptyTrashReport {
                deleted: 1,
                failed: 1
            }
        );
        assert!(store.load_record(&blocked).is_ok());
        assert!(store.load_record(&other).is_err());
        assert!(outside.is_dir(), "the link's target is never followed");
    }

    #[tokio::test]
    async fn an_update_that_is_not_saved_leaves_the_run_running() {
        let (config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let run = control(&sid);
        host.runs.lock().unwrap().insert(sid.clone(), run.clone());
        let trash = |sid: &str| -> UpdateRequest {
            serde_json::from_value(json!({"sessionId": sid, "deleted": true})).unwrap()
        };
        let damaged = config
            .path()
            .join("assistant")
            .join(identity().owner)
            .join(&sid)
            .join("session.json");
        let saved = std::fs::read(&damaged).unwrap();
        std::fs::write(&damaged, "{").unwrap();
        assert_eq!(
            host.update_session(trash(&sid)).await.unwrap_err(),
            "assistant_invalid_session"
        );
        assert!(!run.cancelled(), "a refused update stops nothing");

        std::fs::write(&damaged, saved).unwrap();
        host.update_session(trash(&sid)).await.unwrap();
        assert!(run.cancelled(), "trashing a session stops its run");

        // Saved, but the choice could not be remembered: the old model's run
        // still stops before the error is returned.
        let run = control(&sid);
        host.runs.lock().unwrap().insert(sid.clone(), run.clone());
        let prefs = damaged
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("prefs.json");
        std::fs::create_dir_all(&prefs).unwrap();
        let switch: UpdateRequest =
            serde_json::from_value(json!({"sessionId": sid, "modelId": "test/model"})).unwrap();
        assert_eq!(
            host.update_session(switch).await.unwrap_err(),
            "assistant_invalid_storage_path"
        );
        assert!(run.cancelled());
    }

    /// A chat model that offers these thinking levels.
    fn thinker(id: &str, levels: &[&str]) -> catalog::Model {
        let mut row = model(id);
        row.reasoning = true;
        row.thinking_levels = levels.iter().map(|level| level.to_string()).collect();
        row
    }

    #[tokio::test]
    async fn a_thinking_level_must_be_one_the_model_offers_and_never_stops_the_run() {
        let (_config, env, host) = fixture_with_env();
        // Extra `/v1` rows: two chat models that reason.
        env.media.lock().unwrap().extend([
            thinker("test/thinker", &["off", "low", "high"]),
            thinker("test/low-only", &["low"]),
        ]);
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let update = |change: Value| -> UpdateRequest {
            let mut value = json!({ "sessionId": sid });
            value
                .as_object_mut()
                .unwrap()
                .extend(change.as_object().unwrap().clone());
            serde_json::from_value(value).unwrap()
        };
        let saved_level = || store.load_record(&sid).unwrap().session.thinking_level;
        const INVALID: &str = "assistant_invalid_thinking_level";

        // test/model does not reason: only the default.
        let refused = host.update_session(update(json!({"thinkingLevel": "high"})));
        assert_eq!(refused.await.unwrap_err(), INVALID);
        let cleared = host.update_session(update(json!({"thinkingLevel": "default"})));
        assert!(cleared.await.unwrap().thinking_level.is_none());

        // A model and one of its levels in one update.
        let both = json!({"modelId": "test/thinker", "thinkingLevel": "high"});
        let session = host.update_session(update(both)).await.unwrap();
        assert_eq!(session.thinking_level.as_deref(), Some("high"));

        // A level change leaves the reply running.
        let run = control(&sid);
        host.runs.lock().unwrap().insert(sid.clone(), run.clone());
        let session = host
            .update_session(update(json!({"thinkingLevel": "off"})))
            .await
            .unwrap();
        assert_eq!(session.thinking_level.as_deref(), Some("off"));
        assert!(!run.cancelled());
        let unknown = host.update_session(update(json!({"thinkingLevel": "max"})));
        assert_eq!(unknown.await.unwrap_err(), INVALID);
        assert_eq!(saved_level().as_deref(), Some("off"));

        // A new model keeps the level it offers too, else goes back to the default.
        let switched = host.update_session(update(json!({"modelId": "test/low-only"})));
        assert!(switched.await.unwrap().thinking_level.is_none());
        host.update_session(update(json!({"thinkingLevel": "low"})))
            .await
            .unwrap();
        let back = host.update_session(update(json!({"modelId": "test/thinker"})));
        assert_eq!(back.await.unwrap().thinking_level.as_deref(), Some("low"));
        let wrong = json!({"modelId": "test/low-only", "thinkingLevel": "high"});
        assert_eq!(
            host.update_session(update(wrong)).await.unwrap_err(),
            INVALID
        );
        assert_eq!(saved_level().as_deref(), Some("low"));
        assert_eq!(
            store.load_record(&sid).unwrap().session.model_id,
            "test/thinker",
            "a refused update changes nothing"
        );
    }

    fn fixture_node_path() -> &'static str {
        if cfg!(windows) {
            "node/node.exe"
        } else {
            "node/node"
        }
    }

    #[test]
    fn the_runtime_needs_node_and_its_entry_and_reports_its_sdk_version() {
        let base = tempfile::tempdir().unwrap();
        assert_eq!(runtime_at(base.path()).err().unwrap(), RUNTIME_UNAVAILABLE);
        let node = base.path().join(fixture_node_path());
        std::fs::create_dir_all(node.parent().unwrap()).unwrap();
        std::fs::write(&node, "").unwrap();
        assert!(runtime_at(base.path()).is_err());
        let entry = base.path().join("runtime/src/main.mjs");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "").unwrap();
        assert_eq!(runtime_at(base.path()).unwrap().version, None);
        std::fs::write(
            base.path().join("manifest.json"),
            r#"{"sdkVersion":"1.4.0"}"#,
        )
        .unwrap();
        assert_eq!(
            runtime_at(base.path()).unwrap().version.as_deref(),
            Some("1.4.0")
        );
    }

    #[test]
    fn a_refused_attempt_is_rolled_out_of_the_native_history() {
        let dir = tempfile::tempdir().unwrap();
        let native = dir.path().join("session.jsonl");
        let before = read_optional(&native).unwrap();
        std::fs::write(&native, "{\"refused\":true}\n").unwrap();
        restore(&native, before).unwrap();
        assert!(!native.exists());

        std::fs::write(&native, "{\"kept\":true}\n").unwrap();
        let before = read_optional(&native).unwrap();
        std::fs::write(&native, "{\"kept\":true}\n{\"refused\":true}\n").unwrap();
        restore(&native, before).unwrap();
        assert_eq!(
            std::fs::read_to_string(&native).unwrap(),
            "{\"kept\":true}\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn terminal_exit_waits_for_the_run_and_ends_its_processes() {
        use std::os::unix::process::CommandExt;

        fn running(pid: u32) -> bool {
            let output = std::process::Command::new("/bin/ps")
                .args(["-p", &pid.to_string(), "-o", "stat="])
                .env_clear()
                .output()
                .unwrap();
            let status = String::from_utf8(output.stdout).unwrap();
            let status = status.trim();
            !status.is_empty() && !status.starts_with('Z')
        }
        fn read_pid(path: &Path) -> Option<u32> {
            std::fs::read_to_string(path).ok()?.trim().parse().ok()
        }

        let (config, host) = fixture();
        let mut sentinel = std::process::Command::new("/bin/sleep")
            .arg("60")
            .process_group(0)
            .spawn()
            .unwrap();
        let (parent_file, child_file) = (
            config.path().join("parent.pid"),
            config.path().join("child.pid"),
        );
        let sid = id();
        let run = control(&sid);
        host.register_run(run.clone(), host.generation(), || Ok(()))
            .unwrap();
        let mut command = tokio::process::Command::new("/bin/sh");
        process::clean_environment(&mut command);
        command
            .args([
                "-c",
                "echo $$ > \"$PARENT\"; /bin/sleep 60 & echo $! > \"$CHILD\"; wait",
            ])
            .env("PARENT", &parent_file)
            .env("CHILD", &child_file);
        let completed = Arc::new(AtomicBool::new(false));
        let worker = tokio::runtime::Runtime::new().unwrap();
        let task = worker.spawn({
            let (host, run, completed) = (host.clone(), run.clone(), completed.clone());
            async move {
                let mut child = process::Child::spawn(command).unwrap();
                let mut cancel = run.cancel.subscribe();
                let _ = cancel.wait_for(|cancelled| *cancelled).await;
                child.stop().await;
                // Ending the process alone does not prove that exit waited for
                // the run's remaining saving and cleanup.
                tokio::time::sleep(Duration::from_millis(250)).await;
                completed.store(true, Ordering::SeqCst);
                host.runs.lock().unwrap().remove(&run.session_id);
            }
        });
        host.tasks.lock().unwrap().insert(run.run_id.clone(), task);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let (parent, child) = loop {
            if let (Some(parent), Some(child)) = (read_pid(&parent_file), read_pid(&child_file)) {
                break (parent, child);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "fixture did not start"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(running(parent) && running(child));

        let generation = host.generation();
        assert!(!host.handle_terminal_exit(&tauri::RunEvent::Ready));
        assert_eq!(host.generation(), generation);
        assert!(!run.cancelled());
        assert!(host.handle_terminal_exit(&tauri::RunEvent::Exit));
        assert!(completed.load(Ordering::SeqCst));
        assert!(host.runs.lock().unwrap().is_empty());
        assert!(!running(parent) && !running(child));
        assert!(
            sentinel.try_wait().unwrap().is_none(),
            "unrelated process survives"
        );
        assert_eq!(
            host.ensure_accepting_runs().unwrap_err(),
            "assistant_shutting_down"
        );
        let _ = sentinel.kill();
        let _ = sentinel.wait();
    }
    #[tokio::test]
    async fn audio_bootstrap_keeps_tool_models_out_of_chat_and_never_mints_a_key() {
        let (_config, env, host) = fixture_with_env();
        let audio = catalog::parse_models(
            json!({"data":[{"id":"google/gemini-3.8-flash-tts","supported_endpoints":["/v1/audio/speech"],"pricing":{"prompt":"0.0000005","output_audio":"0.000009"}}]}),
            catalog::Source::V1,
        );
        env.media.lock().unwrap().extend(audio);
        host.store(&identity().owner)
            .unwrap()
            .remember_model_kind("google/gemini-3.8-flash-tts", catalog::Kind::Speech)
            .unwrap();
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(boot["audioModels"].as_array().map(Vec::len), Some(1));
        assert_eq!(boot["audioModels"][0]["audio"]["defaultFormat"], "wav");
        assert_eq!(boot["models"].as_array().unwrap().len(), 1);
        assert_eq!(boot["defaultModelId"], "test/model");
        assert_eq!(
            boot["rememberedModels"]["speech"],
            "google/gemini-3.8-flash-tts"
        );
        assert_eq!(boot["key"]["status"], "missing");
        let create =
            serde_json::from_value(json!({"modelId":"google/gemini-3.8-flash-tts"})).unwrap();
        assert_eq!(
            host.create_session(create).await.unwrap_err(),
            MODEL_UNAVAILABLE
        );
    }
    #[tokio::test]
    async fn bootstrap_reports_document_formats() {
        let (_config, host) = fixture();
        let boot = host.bootstrap().await.unwrap();
        // No runtime: nothing could register the tool, so no formats.
        assert_eq!(boot["runtime"]["available"], false);
        assert!(boot["runtime"].get("documents").is_none());

        let (config, env, host) = fixture_with_env();
        let base = config.path().join("runtime-with-engines");
        for file in [
            fixture_node_path(),
            "runtime/src/main.mjs",
            "engines/typst/typst",
        ] {
            std::fs::create_dir_all(base.join(file).parent().unwrap()).unwrap();
            std::fs::write(base.join(file), "").unwrap();
        }
        std::fs::write(
            base.join("manifest.json"),
            json!({"engines": {"typst": {"path": "engines/typst/typst"}}}).to_string(),
        )
        .unwrap();
        *env.runtime.lock().unwrap() = Some(base);
        let boot = host.bootstrap().await.unwrap();
        assert_eq!(boot["runtime"]["available"], true);
        let formats = boot["runtime"]["documents"]["formats"].as_array().unwrap();
        assert!(formats.contains(&json!("pdf")));
        assert!(formats.contains(&json!("md")));
        assert!(!formats.contains(&json!("docx")));
    }
    #[tokio::test]
    async fn ppt_preparation_stop_finishes_without_waiting_for_native_proof() {
        let (config, env, host) = fixture_with_env();
        let runtime = config.path().join("inert-runtime");
        for name in [fixture_node_path(), "runtime/src/main.mjs"] {
            let file = runtime.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        *env.runtime.lock().unwrap() = Some(runtime);
        env.text_send_enabled.store(true, Ordering::SeqCst);
        let mut tool_model = model("tool/model");
        tool_model.tools = true;
        env.media.lock().unwrap().push(tool_model);
        host.models("ofox.ai").await.unwrap();
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("tool/model", false)
            .unwrap()
            .session
            .id;
        let (rid, op) = (id(), id());
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *host.document_preparation_barrier.lock().unwrap() =
            Some((entered.clone(), release.clone()));
        let request = serde_json::from_value(json!({
            "sessionId":sid,"runId":rid,"operationId":op,
            "text":"Synthetic deck","presentationWorkflowVersion":1,
            "presentationStyleId":"auto"
        }))
        .unwrap();
        let mut pending = tokio::spawn({
            let host = host.clone();
            async move { host.send(request).await }
        });
        tokio::time::timeout(Duration::from_secs(1), entered.notified())
            .await
            .unwrap();
        host.stop(&sid, &rid, &op).await.unwrap();
        let stopped = tokio::time::timeout(Duration::from_millis(500), &mut pending).await;
        let finished_early = matches!(&stopped, Ok(Ok(Err(code))) if code == CANCELLED);
        release.notify_one();
        if stopped.is_err() {
            let _ = pending.await;
        }
        assert!(
            finished_early,
            "Stop must release a pending send while the shared native proof is still blocked"
        );
        let record = host
            .store(&identity().owner)
            .unwrap()
            .load_record(&sid)
            .unwrap();
        assert!(
            record.messages.is_empty(),
            "a stopped preparation never sends a model request"
        );
    }

    #[tokio::test]
    async fn document_preparation_waiters_end_on_timeout_and_authority_change() {
        for revoke in [false, true] {
            let (_config, env, host) = fixture_with_env();
            let store = host.store(&identity().owner).unwrap();
            let sid = store.create("test/model", false).unwrap().session.id;
            let request: SendRequest = serde_json::from_value(json!({
                "sessionId":sid,"runId":id(),"operationId":id(),"text":"Synthetic deck"
            }))
            .unwrap();
            let entered = Arc::new(tokio::sync::Notify::new());
            let release = Arc::new(tokio::sync::Notify::new());
            *host.document_preparation_barrier.lock().unwrap() =
                Some((entered.clone(), release.clone()));
            let pending = tokio::spawn({
                let host = host.clone();
                async move {
                    host.prepare_document_send_until(
                        &identity(),
                        0,
                        &request,
                        tokio::time::Instant::now()
                            + if revoke {
                                Duration::from_secs(10)
                            } else {
                                Duration::from_millis(100)
                            },
                    )
                    .await
                }
            });
            tokio::time::timeout(Duration::from_secs(1), entered.notified())
                .await
                .unwrap();
            if revoke {
                host.cancel_all();
            }
            let result = tokio::time::timeout(Duration::from_secs(1), pending).await;
            let warming = host.document_preparation.load(Ordering::SeqCst) == 1;
            release.notify_one();
            let code = result
                .expect("a send waiter must stop independently of the proof")
                .unwrap()
                .err()
                .unwrap();
            assert_eq!(
                code,
                if revoke {
                    IDENTITY_CHANGED
                } else {
                    preparation::PREPARATION_TIMEOUT
                }
            );
            assert!(
                warming,
                "ending a waiter must leave the shared native proof running"
            );
            assert!(!host.python_offered());
            assert!(store.load_record(&sid).unwrap().messages.is_empty());
            assert!(env
                .events
                .lock()
                .unwrap()
                .iter()
                .all(|event| event.r#type != "run_start"));
        }
    }

    #[tokio::test]
    async fn stopping_one_document_preparation_preserves_other_waiters_and_the_cancel_receipt() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *host.document_preparation_barrier.lock().unwrap() =
            Some((entered.clone(), release.clone()));
        let mut requests = Vec::new();
        let mut pending = Vec::new();
        for _ in 0..2 {
            let sid = store.create("test/model", false).unwrap().session.id;
            let request: SendRequest = serde_json::from_value(json!({
                "sessionId":sid,"runId":id(),"operationId":id(),"text":"Synthetic deck"
            }))
            .unwrap();
            requests.push(request.clone());
            pending.push(tokio::spawn({
                let host = host.clone();
                async move {
                    host.prepare_document_send_until(
                        &identity(),
                        0,
                        &request,
                        tokio::time::Instant::now() + Duration::from_secs(10),
                    )
                    .await
                }
            }));
        }
        tokio::time::timeout(Duration::from_secs(1), entered.notified())
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            while env
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|event| event.r#type == "run_preparing" && event.data["active"] == true)
                .count()
                < 2
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let first = &requests[0];
        host.stop(&first.session_id, &first.run_id, &first.operation_id)
            .await
            .unwrap();
        let first_task = pending.remove(0);
        let stopped = tokio::time::timeout(Duration::from_secs(1), first_task).await;
        let other_still_waits = tokio::time::timeout(Duration::from_millis(20), &mut pending[0])
            .await
            .is_err();
        let duplicate = host
            .prepare_document_send_until(
                &identity(),
                0,
                first,
                tokio::time::Instant::now() + Duration::from_secs(1),
            )
            .await;
        release.notify_one();
        assert_eq!(stopped.unwrap().unwrap().err().unwrap(), CANCELLED);
        assert!(other_still_waits);
        assert_eq!(duplicate.err().unwrap(), CANCELLED);
        let _ = tokio::time::timeout(Duration::from_secs(1), pending.remove(0))
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(store
            .load_record(&first.session_id)
            .unwrap()
            .operations
            .iter()
            .any(|op| op.id == first.operation_id && op.status == OperationStatus::Cancelled));
        assert!(env
            .events
            .lock()
            .unwrap()
            .iter()
            .all(|event| event.r#type != "run_start"));
    }

    #[tokio::test]
    async fn document_preparation_cancellation_survives_readiness_until_registration() {
        let (_config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let request: SendRequest = serde_json::from_value(json!({
            "sessionId":sid,"runId":id(),"operationId":id(),"text":"Synthetic deck"
        }))
        .unwrap();
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *host.document_preparation_barrier.lock().unwrap() =
            Some((entered.clone(), release.clone()));
        let pending = tokio::spawn({
            let host = host.clone();
            let request = request.clone();
            async move { host.prepare_document_send(&identity(), 0, &request).await }
        });
        tokio::time::timeout(Duration::from_secs(1), entered.notified())
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if env.events.lock().unwrap().iter().any(|event| {
                    event.run_id == request.run_id
                        && event.operation_id == request.operation_id
                        && event.r#type == "run_preparing"
                        && event.data["active"] == true
                }) {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        release.notify_one();
        let guard = tokio::time::timeout(Duration::from_secs(1), pending)
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .expect("a real pending proof retains a cancellation guard");
        assert!(guard.check().is_ok());
        host.cancel_session(&sid);
        let run = Arc::new(RunControl::new(identity(), &request, "test-key".into()));
        let result = host.register_run(run, 0, || {
            guard.check()?;
            panic!("cancelled preparation must never publish a turn");
        });
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert!(host.runs.lock().unwrap().is_empty());
        assert!(store.load_record(&sid).unwrap().messages.is_empty());
        assert!(env
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|event| { event.r#type == "run_preparing" && event.data["active"] == false }));
    }

    #[tokio::test]
    async fn document_preparation_ready_path_does_not_read_history_or_publish_waiting() {
        let (_config, env, host) = fixture_with_env();
        // No native proof or session record is needed on this fast path.
        let request: SendRequest = serde_json::from_value(json!({
            "sessionId":id(),"runId":id(),"operationId":id(),"text":"Synthetic deck"
        }))
        .unwrap();
        let guard = host
            .prepare_document_send(&identity(), 0, &request)
            .await
            .unwrap();
        assert!(guard.is_none());
        assert!(env
            .events
            .lock()
            .unwrap()
            .iter()
            .all(|event| event.r#type != "run_preparing"));
    }

    #[tokio::test]
    async fn cache_first_bootstrap_returns_while_document_preparation_is_pending() {
        let (config, env, host) = fixture_with_env();
        let runtime = config.path().join("inert-runtime");
        for name in [fixture_node_path(), "runtime/src/main.mjs"] {
            let file = runtime.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        *env.runtime.lock().unwrap() = Some(runtime);
        env.text_send_enabled.store(true, Ordering::SeqCst);
        let mut tool_model = model("tool/model");
        tool_model.tools = true;
        env.media.lock().unwrap().push(tool_model);
        host.models("ofox.ai").await.unwrap();
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *host.document_preparation_barrier.lock().unwrap() =
            Some((entered.clone(), release.clone()));
        let opening = tokio::spawn({
            let host = host.clone();
            async move { host.bootstrap_cached(false).await }
        });
        tokio::time::timeout(Duration::from_secs(1), entered.notified())
            .await
            .expect("the controlled document probe started");
        let boot = tokio::time::timeout(Duration::from_secs(1), opening)
            .await
            .expect("opening chat must not wait for document preparation")
            .unwrap()
            .unwrap();
        assert_eq!(boot["models"][0]["id"], "test/model");
        assert!(!host.python_offered(), "unproven Python stays unavailable");
        assert_eq!(boot["runtime"]["available"], true);
        assert_eq!(boot["runtime"]["documents"]["python"], false);
        assert!(env
            .events
            .lock()
            .unwrap()
            .iter()
            .all(|e| e.r#type != "runtime_state"));
        let again = tokio::time::timeout(Duration::from_secs(1), host.bootstrap_cached(false))
            .await
            .expect("a second bootstrap shares the pending probe")
            .unwrap();
        assert_eq!(again["models"][0]["id"], "test/model");
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("tool/model", false)
            .unwrap()
            .session
            .id;
        let send = serde_json::from_value(json!({"sessionId":sid,"runId":id(),"operationId":id(),"text":"PPT是什么？怎么创建PPT？","presentationWorkflowVersion":1})).unwrap();
        tokio::time::timeout(Duration::from_secs(1), host.send(send))
            .await
            .expect("ordinary text must not wait for document isolation")
            .unwrap();
        let sid = host
            .store(&identity().owner)
            .unwrap()
            .create("tool/model", false)
            .unwrap()
            .session
            .id;
        let deck = serde_json::from_value(json!({"sessionId":sid,"runId":id(),"operationId":id(),"text":"Synthetic deck","presentationWorkflowVersion":1,"presentationStyleId":"auto"})).unwrap();
        let mut deck_send = tokio::spawn({
            let host = host.clone();
            async move { host.send(deck).await }
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut deck_send)
                .await
                .is_err(),
            "explicit document work waits for the shared proof"
        );
        let mut other_deck_sends = Vec::new();
        for (text, skill) in [
            (
                "请制作一份用于本机验收的4页16:9 Transformer介绍PPT：包含原生可编辑的自注意力公式。",
                None,
            ),
            ("Transformer introduction", Some("ofox-office-pptx")),
        ] {
            let sid = host
                .store(&identity().owner)
                .unwrap()
                .create("tool/model", false)
                .unwrap()
                .session
                .id;
            let send = serde_json::from_value(json!({
                "sessionId":sid,"runId":id(),"operationId":id(),"text":text,
                "presentationWorkflowVersion":1,"skill":skill
            }))
            .unwrap();
            let mut pending = tokio::spawn({
                let host = host.clone();
                async move { host.send(send).await }
            });
            assert!(
                tokio::time::timeout(Duration::from_millis(20), &mut pending)
                    .await
                    .is_err(),
                "a direct PPT request or selected PPT skill must share the proof: {text}"
            );
            other_deck_sends.push(pending);
        }
        host.generation.fetch_add(1, Ordering::SeqCst);
        release.notify_one();
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if env
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|e| e.r#type == "runtime_state")
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("completion updates runtime capabilities without reopening chat");
        let event = env
            .events
            .lock()
            .unwrap()
            .iter()
            .find(|e| e.r#type == "runtime_state")
            .cloned()
            .unwrap();
        assert_eq!(event.data["owner"], identity().owner);
        assert_eq!(event.data["generation"], host.generation());
        assert_eq!(deck_send.await.unwrap().unwrap_err(), IDENTITY_CHANGED);
        for pending in other_deck_sends {
            assert_eq!(pending.await.unwrap().unwrap_err(), IDENTITY_CHANGED);
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(20), entered.notified())
                .await
                .is_err(),
            "the probe is single flight"
        );
    }
    #[tokio::test]
    async fn legacy_full_auto_question_with_a_generated_deck_does_not_wait_for_document_preparation(
    ) {
        let (config, env, host) = fixture_with_env();
        let runtime = config.path().join("inert-runtime");
        for name in [fixture_node_path(), "runtime/src/main.mjs"] {
            let file = runtime.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        *env.runtime.lock().unwrap() = Some(runtime);
        env.text_send_enabled.store(true, Ordering::SeqCst);
        let mut tool_model = model("tool/model");
        tool_model.tools = true;
        env.media.lock().unwrap().push(tool_model);
        host.models("ofox.ai").await.unwrap();
        let store = host.store(&identity().owner).unwrap();
        let sid = store
            .create_with_capabilities(
                "tool/model",
                false,
                "ofox",
                &[super::super::capabilities::CapabilityRef {
                    id: "local_config".into(),
                    version: 1,
                }],
            )
            .unwrap()
            .session
            .id;
        store
            .mutate(&sid, |record| {
                record.attachments.push(
                    serde_json::from_value(json!({
                        "id": id(),
                        "name": "earlier-deck.pptx",
                        "mimeType": "application/vnd.openxmlformats-officedocument.presentationml.presentation",
                        "sizeBytes": 0,
                        "status": "ready",
                        "origin": "generated"
                    }))
                    .unwrap(),
                );
                Ok(())
            })
            .unwrap();
        host.set_permission(super::local::PermissionRequest {
            session_id: sid.clone(),
            mode: super::super::tools::policy::PermissionMode::FullAuto,
            confirmed_full_access: true,
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        })
        .await
        .unwrap();
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *host.document_preparation_barrier.lock().unwrap() =
            Some((entered.clone(), release.clone()));
        host.start_document_preparation();
        tokio::time::timeout(Duration::from_secs(1), entered.notified())
            .await
            .expect("the controlled document probe started");
        let send = serde_json::from_value(json!({
            "sessionId": sid,
            "runId": id(),
            "operationId": id(),
            "text": "Are you using the hosted or self-hosted version?\n1. Hosted (app.fizzy.do)\n2. Self-hosted\n哪个是global？",
            "presentationWorkflowVersion": 1
        }))
        .unwrap();
        let result = tokio::time::timeout(Duration::from_secs(1), host.send(send)).await;
        let pending = host.document_preparation.load(Ordering::SeqCst) == 1;
        release.notify_one();
        assert!(
            pending,
            "the optional proof was not released by the question"
        );
        result
            .expect("a historical generated deck must not make a plain Full Auto question wait")
            .unwrap();
    }
    #[tokio::test]
    async fn explicit_document_preparation_retries_a_revoked_proof_but_not_a_broken_runner() {
        let (_config, _env, host) = fixture_with_env();
        // A completed preparation is not a permanent capability grant. This
        // inert runtime has no current Python proof, as after invalidation.
        host.document_preparation.store(2, Ordering::SeqCst);
        assert!(!host.python_offered());
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *host.document_preparation_barrier.lock().unwrap() =
            Some((entered.clone(), release.clone()));
        let mut preparing = tokio::spawn({
            let host = host.clone();
            async move { host.wait_document_preparation().await }
        });
        let started = tokio::time::timeout(Duration::from_secs(1), entered.notified()).await;
        if started.is_err() {
            release.notify_one();
        }
        started.expect("explicit document work must reprove a revoked capability");
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut preparing)
                .await
                .is_err(),
            "the retry waits for the same single-flight proof"
        );
        release.notify_one();
        tokio::time::timeout(Duration::from_secs(1), preparing)
            .await
            .unwrap()
            .unwrap();
        assert!(
            !host.python_offered(),
            "a wait cannot grant unproven Python"
        );

        host.python_broken.store(true, Ordering::Relaxed);
        tokio::time::timeout(Duration::from_secs(1), host.wait_document_preparation())
            .await
            .expect("a broken runner stays disabled without another probe");
        assert!(
            tokio::time::timeout(Duration::from_millis(20), entered.notified())
                .await
                .is_err(),
            "a permanently broken runner must not repeat the native proof"
        );
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn windows_preparation_waits_for_both_document_engines() {
        use crate::services::assistant::documents::engines::PythonEngine;

        for (python, officecli, expected_failed) in [
            (false, false, false),
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            // No runtime directory: no native process can be started. A
            // complete inventory must fail closed; a partial one waits without
            // recording an isolation failure against either missing engine.
            let (_config, host) = fixture();
            host.engines
                .set(Engines {
                    python: python.then(|| PythonEngine {
                        node: "unused-node".into(),
                        runner: "unused-runner".into(),
                        assets: "unused-assets".into(),
                    }),
                    officecli: officecli.then(|| "unused-officecli".into()),
                    typst: None,
                })
                .unwrap();
            host.prepare_document_engines().await;
            assert_eq!(host.office_sandbox.failed(), expected_failed);
            assert_eq!(host.python_sandbox.failed(), expected_failed);
            assert!(!host.python_offered(), "unproven Python was offered");
        }
    }

    #[tokio::test]
    async fn bootstrap_reports_python_availability() {
        let node = fixture_node_path();
        let python = json!({
            "path": "engines/python/assets.json",
            "runner": "runtime/src/python/runner.mjs",
            "version": "314.0.7",
        });
        let boot_with = |files: &[&str], manifest: Value| {
            let (config, env, host) = fixture_with_env();
            let base = config.path().join("runtime-with-engines");
            for file in [node, "runtime/src/main.mjs"].iter().chain(files) {
                std::fs::create_dir_all(base.join(file).parent().unwrap()).unwrap();
                // The engine's assets list the files staged beside them.
                let text = if file.ends_with("assets.json") {
                    r#"{"files": []}"#
                } else {
                    ""
                };
                std::fs::write(base.join(file), text).unwrap();
            }
            std::fs::write(base.join("manifest.json"), manifest.to_string()).unwrap();
            *env.runtime.lock().unwrap() = Some(base);
            async move {
                let boot = host.bootstrap().await.unwrap();
                drop(config);
                boot
            }
        };
        // No Python engine: not offered.
        let boot = boot_with(&[], json!({"node": node, "engines": {}})).await;
        assert_eq!(boot["runtime"]["available"], true);
        assert_eq!(boot["runtime"]["documents"]["python"], false);
        // Its runner or assets missing: not offered either.
        let boot = boot_with(
            &["runtime/src/python/runner.mjs"],
            json!({"node": node, "engines": {"python": python}}),
        )
        .await;
        assert_eq!(boot["runtime"]["documents"]["python"], false);
        // All there but officecli, which checks every Python deck: not
        // offered.
        let boot = boot_with(
            &[
                "runtime/src/python/runner.mjs",
                "engines/python/assets.json",
            ],
            json!({"node": node, "engines": {"python": python}}),
        )
        .await;
        assert_eq!(boot["runtime"]["documents"]["python"], false);
        // All staged: macOS can use sandbox-exec. Empty Windows fixture
        // executables never establish LPAC proof, so Python stays unavailable.
        let boot = boot_with(
            &[
                "runtime/src/python/runner.mjs",
                "engines/python/assets.json",
                "engines/officecli/officecli",
            ],
            json!({"node": node, "engines": {
                "python": python,
                "officecli": {"path": "engines/officecli/officecli"},
            }}),
        )
        .await;
        assert_eq!(
            boot["runtime"]["documents"]["python"],
            cfg!(target_os = "macos")
        );
    }
    fn audio_target(host: &AssistantHost, sid: &str) -> DeleteRequest {
        DeleteRequest {
            session_id: sid.into(),
            expected_owner: identity().owner,
            expected_generation: host.generation(),
        }
    }
    #[tokio::test]
    async fn audio_import_is_private_temporary_and_does_not_create_a_chat_turn_or_mint_keys() {
        let (config, env, host) = fixture_with_env();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let before = serde_json::to_value(store.load_record(&sid).unwrap()).unwrap();
        let bytes = include_bytes!("../../../tests/fixtures/assistant-audio/tone-16k-mono.mp3");
        let path = config.path().join("picked.bin");
        std::fs::write(&path, bytes).unwrap();
        let picked = host
            .pick_audio(audio_target(&host, &sid), move || Ok(Some(path)))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(picked.name, "picked.mp3");
        let first = host
            .import_audio(
                audio_target(&host, &sid),
                "voice.txt".into(),
                bytes.to_vec(),
            )
            .await
            .unwrap();
        assert_eq!(first.name, "voice.mp3");
        assert_eq!(first.info.mime_type, "audio/mpeg");
        let encoded = serde_json::to_value(&first).unwrap();
        assert!(encoded.get("bytes").is_none());
        assert!(encoded.get("path").is_none());
        assert_eq!(
            before,
            serde_json::to_value(store.load_record(&sid).unwrap()).unwrap()
        );
        assert_eq!(
            std::fs::read_dir(store.attachment_dir(&sid).unwrap())
                .unwrap()
                .count(),
            0
        );
        assert!(env.events.lock().unwrap().is_empty());
        assert_eq!(env.fetches.load(Ordering::SeqCst), 0);
        assert!(host
            .import_audio(
                audio_target(&host, &sid),
                "broken.wav".into(),
                b"RIFF".to_vec()
            )
            .await
            .is_err());
        let second = host
            .import_audio(audio_target(&host, &sid), "next.mp3".into(), bytes.to_vec())
            .await
            .unwrap();
        let discard = |id| super::super::audio_input::DiscardRequest {
            authority: audio_target(&host, &sid),
            input_id: id,
        };
        assert!(!host.discard_audio(discard(first.input_id)).await.unwrap());
        assert!(host
            .discard_audio(discard(second.input_id.clone()))
            .await
            .unwrap());
        assert!(!host.discard_audio(discard(second.input_id)).await.unwrap());
        let pending = host
            .import_audio(
                audio_target(&host, &sid),
                "pending.mp3".into(),
                bytes.to_vec(),
            )
            .await
            .unwrap();
        host.cancel_all();
        assert!(!host.discard_audio(discard(pending.input_id)).await.unwrap());
    }
    #[tokio::test]
    async fn audio_import_checks_authority_before_the_picker_and_after_it_returns() {
        let (config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let mut wrong = audio_target(&host, &sid);
        wrong.expected_generation += 1;
        assert_eq!(
            host.pick_audio(wrong, || panic!("a stale request opens no picker"))
                .await
                .unwrap_err(),
            IDENTITY_CHANGED
        );
        assert!(host
            .pick_audio(audio_target(&host, &sid), || Ok(None))
            .await
            .unwrap()
            .is_none());
        let file = config.path().join("audio.mp3");
        std::fs::write(
            &file,
            include_bytes!("../../../tests/fixtures/assistant-audio/tone-16k-mono.mp3"),
        )
        .unwrap();
        let changed = host.clone();
        let result = host
            .pick_audio(audio_target(&host, &sid), move || {
                changed.cancel_all();
                Ok(Some(file))
            })
            .await;
        assert_eq!(result.unwrap_err(), IDENTITY_CHANGED);
    }

    #[tokio::test]
    async fn audio_import_refuses_concurrent_validation_and_can_discard_after_session_deletion() {
        let (_config, host) = fixture();
        let store = host.store(&identity().owner).unwrap();
        let sid = store.create("test/model", false).unwrap().session.id;
        let bytes = include_bytes!("../../../tests/fixtures/assistant-audio/tone-16k-mono.mp3");
        let ready = host
            .import_audio(
                audio_target(&host, &sid),
                "input.mp3".into(),
                bytes.to_vec(),
            )
            .await
            .unwrap();
        let (opened, wait) = tokio::sync::oneshot::channel();
        let (release, dialog) = std::sync::mpsc::channel();
        let picking = tokio::spawn({
            let host = host.clone();
            let target = audio_target(&host, &sid);
            async move {
                host.pick_audio(target, move || {
                    let _ = opened.send(());
                    let _ = dialog.recv();
                    Ok(None)
                })
                .await
            }
        });
        wait.await.unwrap();
        assert_eq!(
            host.import_audio(
                audio_target(&host, &sid),
                "other.mp3".into(),
                bytes.to_vec()
            )
            .await
            .unwrap_err(),
            "assistant_session_busy"
        );
        release.send(()).unwrap();
        assert!(picking.await.unwrap().unwrap().is_none());
        store
            .mutate(&sid, |r| {
                r.session.deleted_at = Some(1);
                Ok(())
            })
            .unwrap();
        assert!(host
            .discard_audio(super::super::audio_input::DiscardRequest {
                authority: audio_target(&host, &sid),
                input_id: ready.input_id
            })
            .await
            .unwrap());
    }
    #[tokio::test]
    async fn cache_first_page_returns_a_stale_copy_before_a_hanging_source() {
        let (_config, env, host) = fixture_with_env();
        *env.anthropic.lock().unwrap() = vec!["anthropic/claude-test".into()];
        host.models("ofox.ai").await.unwrap();
        age_catalogs(&host);
        env.hanging
            .lock()
            .unwrap()
            .insert(catalog::Source::Anthropic);
        let boot = tokio::time::timeout(Duration::from_secs(1), host.bootstrap_cached(false))
            .await
            .expect("cached page must not wait for a source timeout")
            .unwrap();
        assert_eq!(boot["models"][1]["id"], "anthropic/claude-test");
        assert_eq!(boot["catalogRefreshing"], true);
        let again = tokio::time::timeout(Duration::from_secs(1), host.bootstrap_cached(false))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again["catalogRefreshing"], true);
        for _ in 0..100 {
            if env.anthropic_fetches.load(Ordering::SeqCst) >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(
            env.anthropic_fetches.load(Ordering::SeqCst),
            2,
            "reopening must share one refresh"
        );
        let receipt = host.begin_logout();
        host.finish_logout(receipt);
    }
    #[tokio::test]
    async fn cache_first_cold_page_publishes_the_healthy_source_before_the_other_finishes() {
        let (_config, env, host) = fixture_with_env();
        env.hanging
            .lock()
            .unwrap()
            .insert(catalog::Source::Anthropic);
        let boot = tokio::time::timeout(Duration::from_secs(1), host.bootstrap_cached(false))
            .await
            .expect("cold page should open before sources finish")
            .unwrap();
        assert_eq!(boot["catalogRefreshing"], true);
        for _ in 0..100 {
            if env.events.lock().unwrap().iter().any(|e| {
                e.r#type == "catalog_state"
                    && e.data["catalog"]["models"]
                        .as_array()
                        .is_some_and(|m| m.iter().any(|m| m["id"] == "test/model"))
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let events = env.events.lock().unwrap();
        let event = events
            .iter()
            .find(|e| {
                e.r#type == "catalog_state"
                    && e.data["catalog"]["models"]
                        .as_array()
                        .is_some_and(|m| m.iter().any(|m| m["id"] == "test/model"))
            })
            .expect("healthy source must publish while another is pending");
        assert_eq!(event.data["owner"], identity().owner);
        assert_eq!(event.data["generation"], host.generation());
        assert_eq!(event.data["catalog"]["catalogRefreshing"], true);
        drop(events);
        let receipt = host.begin_logout();
        host.finish_logout(receipt);
    }
    async fn wait_catalog_work(host: &AssistantHost) {
        for _ in 0..200 {
            if host.background.load(Ordering::SeqCst) == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("catalog background work did not settle");
    }
    #[tokio::test]
    async fn cache_first_failed_cold_sources_obey_cooldown_and_explicit_retry() {
        let (_config, env, host) = fixture_with_env();
        env.down
            .lock()
            .unwrap()
            .extend([catalog::Source::V1, catalog::Source::Anthropic]);
        host.bootstrap_cached(false).await.unwrap();
        wait_catalog_work(&host).await;
        assert_eq!(env.fetches.load(Ordering::SeqCst), 1);
        assert_eq!(env.anthropic_fetches.load(Ordering::SeqCst), 1);
        let again = host.bootstrap_cached(false).await.unwrap();
        assert_eq!(again["catalogRefreshing"], false);
        assert!(again["modelUnavailableReason"].is_string());
        assert_eq!(env.fetches.load(Ordering::SeqCst), 1);
        host.bootstrap_cached(true).await.unwrap();
        wait_catalog_work(&host).await;
        assert_eq!(env.fetches.load(Ordering::SeqCst), 2);
        assert_eq!(env.anthropic_fetches.load(Ordering::SeqCst), 2);
        env.down.lock().unwrap().clear();
        host.bootstrap_cached(true).await.unwrap();
        wait_catalog_work(&host).await;
        let recovered = host.bootstrap_cached(false).await.unwrap();
        assert_eq!(recovered["models"][0]["id"], "test/model");
        assert_eq!(recovered["catalogRefreshFailed"], json!([]));
    }
    #[tokio::test]
    async fn cache_first_explicit_retry_refetches_a_valid_but_empty_catalog() {
        let (_config, env, host) = fixture_with_env();
        env.catalog.lock().unwrap().clear();
        host.bootstrap_cached(false).await.unwrap();
        wait_catalog_work(&host).await;
        assert_eq!(env.fetches.load(Ordering::SeqCst), 1);
        env.catalog.lock().unwrap().push("recovered/model".into());
        host.bootstrap_cached(true).await.unwrap();
        wait_catalog_work(&host).await;
        assert_eq!(
            host.bootstrap_cached(false).await.unwrap()["models"][0]["id"],
            "recovered/model"
        );
        assert_eq!(env.fetches.load(Ordering::SeqCst), 2);
    }
    #[tokio::test]
    async fn cache_first_region_change_uses_only_selected_apex_rows_and_events() {
        let (_config, env, host) = fixture_with_env();
        host.models("ofox.ai").await.unwrap();
        age_catalogs(&host);
        env.hanging
            .lock()
            .unwrap()
            .insert(catalog::Source::Anthropic);
        host.bootstrap_cached(false).await.unwrap();
        *env.apex.lock().unwrap() = "ofox.io".into();
        *env.catalog.lock().unwrap() = vec!["io/model".into()];
        env.hanging.lock().unwrap().clear();
        host.cancel_all();
        let generation = host.generation();
        let boot = host.bootstrap_cached(false).await.unwrap();
        assert!(!boot["models"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "test/model"));
        wait_catalog_work(&host).await;
        let events = env.events.lock().unwrap();
        let current: Vec<_> = events
            .iter()
            .filter(|e| e.r#type == "catalog_state" && e.data["generation"] == generation)
            .collect();
        assert!(current.iter().any(|e| e.data["catalog"]["models"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "io/model")));
        assert!(current.iter().all(|e| !e.data["catalog"]["models"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "test/model")));
        assert!(env
            .catalog_apexes
            .lock()
            .unwrap()
            .iter()
            .any(|apex| apex == "ofox.io"));
    }
    #[tokio::test]
    async fn cache_first_shutdown_aborts_pending_fetches_and_releases_locks() {
        let (_config, env, host) = fixture_with_env();
        env.hanging
            .lock()
            .unwrap()
            .extend([catalog::Source::V1, catalog::Source::Anthropic]);
        host.bootstrap_cached(false).await.unwrap();
        for _ in 0..100 {
            if env.fetches.load(Ordering::SeqCst) > 0
                && env.anthropic_fetches.load(Ordering::SeqCst) > 0
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        tokio::time::timeout(Duration::from_secs(1), host.shutdown())
            .await
            .unwrap();
        assert!(host.catalog_pending.lock().unwrap().is_empty());
        assert_eq!(host.background.load(Ordering::SeqCst), 0);
        assert!(host
            .catalog_locks
            .lock()
            .unwrap()
            .values()
            .all(|lock| lock.try_lock().is_ok()));
    }
    #[tokio::test(start_paused = true)]
    async fn cache_first_send_and_refresh_source_reads_share_one_fetch_and_failure_cooldown() {
        let (_config, env, host) = fixture_with_env();
        env.hanging
            .lock()
            .unwrap()
            .insert(catalog::Source::Anthropic);
        let (first, second) = tokio::join!(host.models("ofox.ai"), host.models("ofox.ai"));
        assert!(first.is_ok());
        assert!(second.is_ok());
        assert_eq!(env.fetches.load(Ordering::SeqCst), 1);
        assert_eq!(env.anthropic_fetches.load(Ordering::SeqCst), 1);
    }
    #[tokio::test]
    async fn cache_first_read_only_refresh_can_run_before_paid_admission_reopens() {
        let (_config, env, host) = fixture_with_env();
        let receipt = host.begin_logout();
        host.finish_logout(receipt);
        assert!(host.ensure_accepting_runs().is_err());
        host.bootstrap_cached(false).await.unwrap();
        wait_catalog_work(&host).await;
        assert_eq!(env.fetches.load(Ordering::SeqCst), 1);
        assert_eq!(
            host.bootstrap_cached(false).await.unwrap()["models"][0]["id"],
            "test/model"
        );
    }
}

#[cfg(test)]
mod ofox_key_slot_regressions {
    use super::*;

    struct DeferredKeyEnvironment {
        identity: Mutex<Identity>,
        requested: tokio::sync::Notify,
        release: tokio::sync::Notify,
    }

    impl Environment for DeferredKeyEnvironment {
        fn identity(&self) -> BoxFuture<'_, Result<Identity, String>> {
            Box::pin(async { Ok(self.identity.lock().unwrap().clone()) })
        }
        fn api_key<'a>(
            &'a self,
            _: &'a Identity,
            _: Option<&'a str>,
            _: &'a Admit<'a>,
        ) -> BoxFuture<'a, Result<String, String>> {
            Box::pin(async move {
                self.requested.notify_one();
                self.release.notified().await;
                // Deliberately return after the wait without consulting admit:
                // the Host must fence the asynchronous result itself.
                Ok("synthetic-ofox-replacement-key".into())
            })
        }
        fn key_ready<'a>(&'a self, _: &'a Identity) -> BoxFuture<'a, bool> {
            Box::pin(async { true })
        }
        fn models<'a>(
            &'a self,
            _: &'a str,
            _: catalog::Source,
        ) -> BoxFuture<'a, Result<Vec<catalog::Model>, String>> {
            Box::pin(async { Ok(vec![]) })
        }
        fn gateway_base(&self, _: &str) -> Result<String, String> {
            Err("fixture_has_no_network".into())
        }
        fn config_dir(&self) -> PathBuf {
            PathBuf::new()
        }
        fn runtime_dir(&self) -> Result<PathBuf, String> {
            Err("fixture_has_no_runtime".into())
        }
        fn emit(&self, _: Event) {}
    }

    fn fixture() -> (
        Arc<DeferredKeyEnvironment>,
        Arc<AssistantHost>,
        Arc<RunControl>,
    ) {
        let identity = Identity {
            owner: "ab".repeat(32),
            apex: "ofox.ai".into(),
        };
        let env = Arc::new(DeferredKeyEnvironment {
            identity: Mutex::new(identity.clone()),
            requested: tokio::sync::Notify::new(),
            release: tokio::sync::Notify::new(),
        });
        let host = AssistantHost::new(env.clone());
        let request: SendRequest = serde_json::from_value(json!({
            "sessionId": id(), "runId": id(), "operationId": id(), "text": "fixture"
        }))
        .unwrap();
        let control = Arc::new(RunControl::new(
            identity,
            &request,
            "synthetic-ofox-original-key".into(),
        ));
        (env, host, control)
    }

    #[test]
    fn ofox_key_slot_retry_rejects_results_after_cancel_identity_or_generation_changes() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                for boundary in ["cancel", "identity", "region", "generation"] {
                    let (env, host, control) = fixture();
                    let worker = tokio::spawn({
                        let (host, control) = (host.clone(), control.clone());
                        async move {
                            host.key_for_retry(
                                &control,
                                &json!({"apiKey": "synthetic-ofox-original-key"}),
                            )
                            .await
                        }
                    });
                    env.requested.notified().await;
                    match boundary {
                        "cancel" => {
                            control.cancel.send_replace(true);
                        }
                        "identity" => env.identity.lock().unwrap().owner = "cd".repeat(32),
                        "region" => env.identity.lock().unwrap().apex = "ofox.io".into(),
                        "generation" => {
                            host.generation.fetch_add(1, Ordering::SeqCst);
                        }
                        _ => unreachable!(),
                    }
                    env.release.notify_one();
                    assert!(
                        worker.await.unwrap().is_err(),
                        "a stale key result must be rejected after {boundary}"
                    );
                    assert!(
                        !control
                            .secrets()
                            .iter()
                            .any(|key| key == "synthetic-ofox-replacement-key"),
                        "a rejected asynchronous key must not be accepted or added to run secrets"
                    );
                }
            });
    }
}

#[cfg(test)]
mod ofox_key_slot_value_regressions {
    use super::*;

    fn run(key: &str) -> RunControl {
        let request: SendRequest = serde_json::from_value(json!({
            "sessionId": id(), "runId": id(), "operationId": id(), "text": "fixture"
        }))
        .unwrap();
        RunControl::new(
            Identity {
                owner: "ab".repeat(32),
                apex: "ofox.io".into(),
            },
            &request,
            key.into(),
        )
    }

    #[test]
    fn ofox_key_slot_scrub_order_and_rotation_do_not_change_authentication() {
        let control = run("synthetic-ofox-original-key");
        control.add_secret("synthetic-mcp-initial-secret");
        assert_eq!(control.ofox_key().unwrap(), "synthetic-ofox-original-key");
        control
            .set_ofox_key("synthetic-ofox-replacement-key")
            .unwrap();
        control.add_secret("synthetic-mcp-later-secret");
        assert_eq!(
            control.ofox_key().unwrap(),
            "synthetic-ofox-replacement-key"
        );
        let secrets = control.secrets();
        for secret in [
            "synthetic-ofox-original-key",
            "synthetic-ofox-replacement-key",
            "synthetic-mcp-initial-secret",
            "synthetic-mcp-later-secret",
        ] {
            assert!(secrets.iter().any(|saved| saved == secret));
        }
        let shown = scrub_secrets("Visible result synthetic-ofox-original-key synthetic-ofox-replacement-key synthetic-mcp-initial-secret synthetic-mcp-later-secret", &secrets);
        assert!(shown.contains("Visible result"));
        assert!(
            !shown.contains("synthetic-"),
            "every authentication and scrub-only secret remains redacted"
        );
    }

    #[test]
    fn ofox_key_slot_empty_fails_closed_without_scrub_list_fallback() {
        let control = run("");
        control.add_secret("synthetic-mcp-only-secret");
        assert_eq!(control.ofox_key().unwrap_err(), "assistant_key_rejected");
        assert_eq!(
            control.set_ofox_key("  ").unwrap_err(),
            "assistant_key_rejected"
        );
        assert_eq!(control.ofox_key().unwrap_err(), "assistant_key_rejected");
        control.set_ofox_key("synthetic-ofox-valid-key").unwrap();
        assert!(control.set_ofox_key("").is_err());
        assert_eq!(control.ofox_key().unwrap(), "synthetic-ofox-valid-key");
    }
}

#[cfg(test)]
mod private_host_scrub_frame_tests {
    use super::*;

    #[test]
    fn private_host_scrub_keys_are_top_level_only_and_count_toward_the_frame_bound() {
        let key = "synthetic-private-ofox-frame-key".to_owned();
        let content = json!({"status": "completed", "details": {"ordinary": true}});
        let bytes = tool_reply(
            &json!("private-call"),
            Ok(content.clone()),
            &[],
            std::slice::from_ref(&key),
        )
        .unwrap();
        let frame: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(frame["knownSecrets"], json!([key]));
        assert_eq!(frame["result"], content);
        assert!(frame["result"].get("knownSecrets").is_none());
        let error = tool_reply(
            &json!("private-call"),
            Err("assistant_fixture_error".into()),
            &[],
            &[key],
        )
        .unwrap();
        let error: Value = serde_json::from_slice(&error).unwrap();
        assert!(error["knownSecrets"].is_array());
        assert!(error["error"].get("knownSecrets").is_none());
        assert_eq!(
            tool_reply(
                &json!("private-call"),
                Ok(json!("small")),
                &[],
                &["x".repeat(RUNTIME_LINE_LIMIT)]
            )
            .unwrap_err(),
            "assistant_result_too_large"
        );
    }
}
