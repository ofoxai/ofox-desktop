//! Signed, data-only updates for the official director. No runtime path,
//! model field, tool permission, budget or executable is accepted here.
use super::*;
use crate::services::assistant::host::{blocking, AssistantHost, Identity};
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use std::time::{Duration, Instant};
use url::Url;

const NAME: &str = "ofox-video-director";
const FILE: &str = "director-updates-v1.json";
const INVALID: &str = "assistant_skill_unavailable";
const BYTES: usize = 96 * 1024;
const CHAPTERS: [&str; 10] = [
    "Brief",
    "Concepts",
    "Storyboard",
    "Continuity",
    "Camera",
    "Reference",
    "Spatial",
    "Edit",
    "Sound",
    "Review",
];
const ORIGINAL: &str =
    include_str!("../../../../../assistant-runtime/skills/ofox-video-director/SKILL.md");
const PRODUCT_V1: &str = include_str!("director_update/product-v1.md");
const CONTINUITY_V1: &str = include_str!("director_update/continuity-v1.md");
const MIXED_V1: &str = include_str!("director_update/mixed-v1.md");
const VISUAL: [&str; 15] = [
    "Visual design",
    "Style anime",
    "Style donghua",
    "Style liveAction",
    "Style animation3d",
    "Style cinematic",
    "Style watercolor",
    "Skill characterDesign",
    "Skill portrait",
    "Skill acting",
    "Skill identity",
    "Skill lighting",
    "Skill lipSync",
    "Skill camera",
    "Skill productFidelity",
];
const SCENES: [&str; 8] = [
    "Scene Product",
    "Scene Brand",
    "Scene Recommendation",
    "Scene Knowledge",
    "Scene Event",
    "Scene Drama",
    "Scene Lifestyle",
    "Scene Lead",
];

#[derive(Clone)]
pub struct Source {
    url: Url,
    key: String,
}
impl Source {
    pub fn configured() -> Option<Self> {
        Self::new(
            option_env!("OFOX_DIRECTOR_UPDATE_URL")?,
            option_env!("OFOX_DIRECTOR_UPDATE_PUBKEY")?,
        )
    }
    fn new(url: &str, key: &str) -> Option<Self> {
        let url = Url::parse(url).ok()?;
        // Fixed desktop publishing infrastructure only. Never derive a
        // service address from an assistant-run argument or skill metadata.
        if url.scheme() != "https"
            || url.host_str() != Some("desktop.ofox.ai")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.path().ends_with(".json")
        {
            return None;
        }
        let key = decode(key.trim()).ok()?;
        PublicKey::decode(&key).ok()?;
        Some(Self { url, key })
    }
    async fn fetch(&self) -> Result<Envelope, String> {
        let mut response = crate::proxy::http_client::assistant_media_client()?
            .get(self.url.clone())
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(|_| INVALID)?;
        if response.status() != reqwest::StatusCode::OK
            || response.url() != &self.url
            || response.content_length().is_some_and(|n| n > BYTES as u64)
        {
            return Err(INVALID.into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| INVALID)? {
            if bytes.len().saturating_add(chunk.len()) > BYTES {
                return Err(INVALID.into());
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|_| INVALID.into())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    schema: u8,
    name: String,
    revision: u64,
    body: String,
}

fn decode(data: &str) -> Result<String, String> {
    if data.len() > 2048 {
        return Err(INVALID.into());
    }
    String::from_utf8(STANDARD.decode(data).map_err(|_| INVALID)?).map_err(|_| INVALID.into())
}
fn digest(body: &str) -> String {
    format!("{:x}", Sha256::digest(body.as_bytes()))
}

// Keep the release script, signed cache and runtime on the same layout.
// Older documents have no scenes. Do not let a partial update displace
// working guidance and then get rejected by the runtime.
fn valid_layout(body: &str) -> bool {
    // JS and Rust differ on which Unicode characters are line separators
    // or whitespace. Reject ambiguous documents before inspecting headings.
    if body.contains(['\u{85}', '\u{2028}', '\u{2029}', '\u{feff}']) {
        return false;
    }
    let mut chapter = 0;
    let mut scene = 0;
    let mut visual = 0;
    let mut populated = true;
    for line in body.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            if !populated || CHAPTERS.get(chapter) != Some(&title) {
                return false;
            }
            chapter += 1;
            populated = false;
        } else if let Some(title) = line.strip_prefix("### ") {
            if !populated || chapter != 1 || SCENES.get(scene) != Some(&title) {
                return false;
            }
            scene += 1;
            populated = false;
        } else if let Some(title) = line.strip_prefix("#### ") {
            if !populated
                || chapter != 4
                || scene != SCENES.len()
                || VISUAL.get(visual) != Some(&title)
            {
                return false;
            }
            visual += 1;
            populated = false;
        } else if !line.trim().is_empty() {
            populated = true;
        }
    }
    populated
        && chapter == CHAPTERS.len()
        && (scene == 0 || scene == SCENES.len())
        && (visual == 0 || visual == VISUAL.len())
}

impl Envelope {
    fn verify(&self, source: &Source) -> Result<Release, String> {
        if self.payload.len() > BYTES {
            return Err(INVALID.into());
        }
        let payload = STANDARD.decode(&self.payload).map_err(|_| INVALID)?;
        let key = PublicKey::decode(&source.key).map_err(|_| INVALID)?;
        let signature = Signature::decode(&decode(&self.signature)?).map_err(|_| INVALID)?;
        key.verify(&payload, &signature, false)
            .map_err(|_| INVALID)?;
        let release: Release = serde_json::from_slice(&payload).map_err(|_| INVALID)?;
        let body = &release.body;
        let valid = body
            .strip_prefix("---\nname: ofox-video-director\ndescription: ")
            .and_then(|rest| rest.split_once('\n'))
            .is_some_and(|(description, rest)| {
                !description.trim().is_empty() && rest.starts_with("---\n")
            });
        if release.schema != 1
            || release.name != NAME
            || !(1..=9_007_199_254_740_991).contains(&release.revision)
            || !valid
            || body.len() > 60000
            || body.contains(['\r', '\0'])
            || !valid_layout(body)
        {
            return Err(INVALID.into());
        }
        Ok(release)
    }
}

/// The signed copy stays with the plan even after later cache rotation.
/// Untrusted history is never accepted as its own proof.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pin {
    revision: u64,
    digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signed: Option<Envelope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    notice: Option<Notice>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Notice {
    Fallback,
    Conflict,
    Unavailable,
}

impl Pin {
    pub(in crate::services::assistant) fn hide_proof(&mut self) {
        self.signed = None;
    }
    pub(in crate::services::assistant) fn conflict() -> Self {
        Self {
            revision: 0,
            digest: String::new(),
            signed: None,
            notice: Some(Notice::Conflict),
        }
    }
    pub(in crate::services::assistant) fn blocked(previous: Option<Self>) -> Self {
        let mut pin = previous.unwrap_or_else(Self::conflict);
        pin.notice = Some(Notice::Conflict);
        pin
    }
    fn builtin(body: &str, notice: Option<Notice>) -> Self {
        Self {
            revision: 0,
            digest: digest(body),
            signed: None,
            notice,
        }
    }
    fn release(envelope: Envelope, release: &Release, notice: Option<Notice>) -> Self {
        Self {
            revision: release.revision,
            digest: digest(&release.body),
            signed: Some(envelope),
            notice,
        }
    }
    fn resolve(&self, source: Option<&Source>, builtin: &str, modified: bool) -> Option<String> {
        if self.revision == 0 {
            if self.signed.is_some() {
                return None;
            }
            if digest(builtin) == self.digest {
                return Some(builtin.to_owned());
            }
            if modified {
                return None;
            }
            // A project stores only the digest of its bundled director.
            // Recover the exact bytes from known builds, never from history.
            for known in [ORIGINAL, PRODUCT_V1, MIXED_V1, CONTINUITY_V1] {
                if digest(known) == self.digest {
                    return Some(known.to_owned());
                }
                let crlf = known.replace('\n', "\r\n");
                if digest(&crlf) == self.digest {
                    return Some(crlf);
                }
            }
            return None;
        }
        let verified = self.signed.as_ref()?.verify(source?).ok()?;
        (self.revision == verified.revision && self.digest == digest(&verified.body))
            .then_some(verified.body)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cache {
    current: Envelope,
    previous: Option<Envelope>,
}
impl AssistantStore {
    fn read_cache(&self) -> Result<Option<Cache>, String> {
        if !real_dir(&self.root)? {
            return Ok(None);
        }
        let path = self.root.join(FILE);
        ensure_regular_or_absent(&path)?;
        if fs::symlink_metadata(&path).is_ok_and(|m| m.len() > (3 * BYTES) as u64) {
            return Err(INVALID.into());
        }
        read_regular(&path)?
            .map(|bytes| serde_json::from_slice(&bytes).map_err(|_| INVALID.into()))
            .transpose()
    }

    fn install_director(
        &self,
        source: &Source,
        candidate: Envelope,
        admit: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let release = candidate.verify(source)?;
        let path = self.root.join(FILE);
        let lock = file_lock(&path);
        let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let previous = if let Some(active) = self.read_cache()? {
            let prior = active.current.verify(source)?;
            if release.revision <= prior.revision {
                return Err(INVALID.into());
            }
            Some(active.current)
        } else {
            None
        };
        let next = Cache {
            current: candidate,
            previous,
        };
        let bytes = serde_json::to_vec(&next).map_err(|_| INVALID)?;
        admit()?;
        self.ensure_root()?;
        ensure_regular_or_absent(&path)?;
        write_bytes(&path, &bytes)
    }

    pub(in crate::services::assistant) fn director_document(
        &self,
        source: Option<&Source>,
        builtin: String,
        pin: Option<Pin>,
    ) -> (Pin, Option<String>) {
        let modified = builtin.replace("\r\n", "\n") != ORIGINAL.replace("\r\n", "\n");
        if let Some(mut old) = pin {
            let content = old.resolve(source, &builtin, modified);
            if content.is_none() && !old.digest.is_empty() {
                old.notice = Some(Notice::Unavailable);
            } else if content.is_some()
                && !modified
                && matches!(old.notice, Some(Notice::Unavailable | Notice::Conflict))
            {
                old.notice = None;
            }
            return (old, content);
        }
        let Some(source) = source.filter(|_| !modified) else {
            return (
                Pin::builtin(&builtin, modified.then_some(Notice::Conflict)),
                Some(builtin),
            );
        };
        match self.read_cache() {
            Ok(None) => return (Pin::builtin(&builtin, None), Some(builtin)),
            Ok(Some(cache)) => {
                for (candidate, notice) in [
                    (Some(cache.current), None),
                    (cache.previous, Some(Notice::Fallback)),
                ] {
                    if let Some(envelope) = candidate {
                        if let Ok(release) = envelope.verify(source) {
                            return (Pin::release(envelope, &release, notice), Some(release.body));
                        }
                    }
                }
            }
            Err(_) => {}
        }
        (
            Pin::builtin(&builtin, Some(Notice::Fallback)),
            Some(builtin),
        )
    }
}

impl AssistantHost {
    pub(in crate::services::assistant) fn refresh_director(
        self: &Arc<Self>,
        identity: &Identity,
        generation: u64,
    ) {
        let Some(source) = self.env.director_source() else {
            return;
        };
        // Refresh outside startup and planning. No request, model key,
        // bearer header, conversation metadata or user skill is sent.
        static CHECKS: LazyLock<Mutex<HashMap<PathBuf, Instant>>> = LazyLock::new(Default::default);
        let Ok(store) = self.store(&identity.owner) else {
            return;
        };
        {
            let mut checks = CHECKS.lock().unwrap_or_else(PoisonError::into_inner);
            if checks
                .get(&store.root)
                .is_some_and(|last| last.elapsed() < Duration::from_secs(6 * 3600))
            {
                return;
            }
            checks.insert(store.root.clone(), Instant::now());
        }
        let host = self.clone();
        let identity = identity.clone();
        tauri::async_runtime::spawn(async move {
            let Ok(data) = source.fetch().await else {
                return;
            };
            if host.ensure_current(&identity, generation).await.is_err() {
                return;
            }
            let _ =
                blocking(move || store.install_director(&source, data, || host.admit(generation)))
                    .await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FIXTURE: &str =
        include_str!("../../../../tests/fixtures/assistant-director-signatures.json");
    const URL: &str = "https://desktop.ofox.ai/test-only.json";
    fn source() -> Source {
        let data: Value = serde_json::from_str(FIXTURE).unwrap();
        Source::new(URL, data["testKey"].as_str().unwrap()).unwrap()
    }
    fn release(n: u64) -> Envelope {
        let data: Value = serde_json::from_str(FIXTURE).unwrap();
        serde_json::from_value(data["packages"][n.to_string()].clone()).unwrap()
    }

    #[test]
    fn director_update_validates_the_complete_scene_set_before_replacing_a_cached_release() {
        assert!(valid_layout(PRODUCT_V1));
        assert!(valid_layout(ORIGINAL));
        assert!(valid_layout(CONTINUITY_V1));
        assert!(ORIGINAL.contains("#### Skill identity"));
        assert!(!valid_layout(
            &ORIGINAL.replace("#### Skill identity", "#### Skill unknown")
        ));
        assert!(!valid_layout(&ORIGINAL.replace("#### Style anime", "")));
        assert!(!valid_layout(&format!(
            "{CONTINUITY_V1}\n#### Style anime\ntext"
        )));
        let (prefix, rest) = ORIGINAL.split_once("### Scene Product").unwrap();
        let (_, tail) = rest.split_once("## Concepts").unwrap();
        let (lead, event) = ORIGINAL.split_once("### Scene Event").unwrap();
        let (_, drama) = event.split_once("### Scene Drama").unwrap();
        for broken in [
            ORIGINAL.replace("### Scene Brand", "### Scene Event"),
            ORIGINAL.replace("### Scene Drama", "### Scene Unknown"),
            ORIGINAL.replace("## Camera", "## Camera\n### Scene Drama"),
            ORIGINAL.replace("## Edit", "## Camera"),
            ORIGINAL.replace("## Edit", "## Edit\ntext\u{2028}## Hidden"),
            ORIGINAL.replace("## Edit", "## Edit\ntext\u{2029}### Scene Product"),
            ORIGINAL.replace("## Edit", "## Edit\n\u{feff}"),
            ORIGINAL.replace("## Edit", "## Edit\n\u{85}"),
            format!("{prefix}### Scene Product\nOnly one scene\n## Concepts{tail}"),
            format!("## Brief\n### Scene Product{rest}"),
            format!("{lead}### Scene Event\n  \n### Scene Drama{drama}"),
            format!("{}## Review\n", ORIGINAL.split_once("## Review").unwrap().0),
        ] {
            assert!(!valid_layout(&broken));
        }
    }

    #[test]
    fn director_update_reopens_the_exact_pinned_product_skill_after_a_bundle_upgrade() {
        let temp = tempfile::tempdir().unwrap();
        let store = AssistantStore::for_owner(temp.path(), &"a".repeat(64)).unwrap();
        let signing = source();
        store
            .install_director(&signing, release(1), || Ok(()))
            .unwrap();
        let product = PRODUCT_V1;
        assert_eq!(
            digest(product),
            "fc5accd577f9f6eb5316213174717873c87e5bab3ae41d8496ed7d704998edb5"
        );
        assert_eq!(
            digest(MIXED_V1),
            "6f88e0828090cf312657bcd9447ebd5f04eca4e47148fe40f93e40610ab036e9"
        );
        assert_eq!(
            digest(CONTINUITY_V1),
            "33b36754b9dfeee856fec7a14987e7d04469bb06bc85f3d7d74fb30d6b8e7e95"
        );
        for previous in [product, MIXED_V1, CONTINUITY_V1]
            .into_iter()
            .flat_map(|body| [body.to_owned(), body.replace('\n', "\r\n")])
        {
            let pin = Pin::builtin(&previous, None);
            let (restored, body) =
                store.director_document(Some(&signing), ORIGINAL.into(), Some(pin.clone()));
            assert_eq!(restored.digest, pin.digest);
            assert_eq!(body.as_deref().map(digest), Some(pin.digest.clone()));
            assert!(restored.notice.is_none());
            let (_, body) = store.director_document(Some(&signing), "local edit".into(), Some(pin));
            assert!(body.is_none());
        }
        let mut forged = Pin::builtin(product, None);
        forged.signed = Some(release(1));
        for missing in [forged, Pin::builtin("unknown older version", None)] {
            let (unavailable, body) =
                store.director_document(Some(&signing), ORIGINAL.into(), Some(missing));
            assert!(body.is_none());
            assert!(matches!(unavailable.notice, Some(Notice::Unavailable)));
        }
        let (fresh, _) = store.director_document(Some(&signing), ORIGINAL.into(), None);
        assert_eq!(fresh.revision, 1);
    }

    #[test]
    fn director_update_verifies_identity_signature_and_forbids_new_permissions() {
        let data: Value = serde_json::from_str(FIXTURE).unwrap();
        let key = data["testKey"].as_str().unwrap();
        for url in [
            "",
            "http://desktop.ofox.ai/file.json",
            "https://desktop.ofox.ai.example/file.json",
            "https://desktop.ofox.ai/file.json?user=bad",
            "https://token@desktop.ofox.ai/file.json",
        ] {
            assert!(Source::new(url, key).is_none());
        }
        assert!(Source::new(URL, "invalid").is_none());
        let signing = source();
        assert_eq!(release(1).verify(&signing).unwrap().revision, 1);
        let mut wrong = release(2);
        wrong.signature = release(1).signature;
        assert!(wrong.verify(&signing).is_err());
        // Valid signatures, but extra authority, incompatible sections, or
        // frontmatter declaring executable tools must remain unusable.
        for n in [3, 4, 5] {
            assert!(release(n).verify(&signing).is_err());
        }
    }

    #[test]
    fn director_update_rejects_replay_and_falls_back_without_touching_custom_work() {
        let temp = tempfile::tempdir().unwrap();
        let store = AssistantStore::for_owner(temp.path(), &"a".repeat(64)).unwrap();
        let signing = source();
        let choose =
            |content: &str| store.director_document(Some(&signing), content.to_string(), None);
        assert_eq!(choose(ORIGINAL).0.revision, 0);
        store
            .install_director(&signing, release(1), || Ok(()))
            .unwrap();
        assert!(store
            .install_director(&signing, release(2), || Err("revoked".into()))
            .is_err());
        assert_eq!(choose(ORIGINAL).0.revision, 1);
        store
            .install_director(&signing, release(2), || Ok(()))
            .unwrap();
        let path = store.root.join(FILE);
        let before = fs::read(&path).unwrap();
        for n in [1, 2, 3, 4, 5] {
            assert!(store
                .install_director(&signing, release(n), || Ok(()))
                .is_err());
        }
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(choose(ORIGINAL).0.revision, 2);
        let custom = "my own local instructions";
        let (pin, content) = choose(custom);
        assert!(matches!(pin.notice, Some(Notice::Conflict)));
        assert_eq!(content.as_deref(), Some(custom));
        let mut cache = store.read_cache().unwrap().unwrap();
        cache.current.signature = release(1).signature;
        fs::write(&path, serde_json::to_vec(&cache).unwrap()).unwrap();
        let (pin, content) = choose(ORIGINAL);
        assert!(matches!(pin.notice, Some(Notice::Fallback)));
        assert_eq!(pin.revision, 1);
        assert!(content.unwrap().contains("Offline version 1"));
        fs::write(&path, b"broken").unwrap();
        assert_eq!(choose(ORIGINAL).1.as_deref(), Some(ORIGINAL));
        assert!(store
            .install_director(&signing, release(2), || Ok(()))
            .is_err());
        assert_eq!(fs::read(&path).unwrap(), b"broken");
    }

    #[test]
    fn director_update_preserves_approved_model_and_costs_and_pins_the_old_signed_brief() {
        let temp = tempfile::tempdir().unwrap();
        let owner = "b".repeat(64);
        let store = AssistantStore::for_owner(temp.path(), &owner).unwrap();
        let signing = source();
        store
            .install_director(&signing, release(1), || Ok(()))
            .unwrap();
        let sid = store.create("current/chat", false).unwrap().session.id;
        let (pin, _) = store.director_document(Some(&signing), ORIGINAL.into(), None);
        let shot = json!({"id":id(),"duration":5,"sellingPoint":"glass","composition":"front","camera":"hold","model":"approved/video"});
        let mut second = shot.clone();
        second["id"] = json!(id());
        store.mutate(&sid,|record|{
            record.messages.push(serde_json::from_value(json!({
                "id":id(),"role":"assistant","status":"completed","content":"Approved","createdAt":0,
                "videoProject":{"directorVersion":pin,"apex":"ofox.io","title":"Sunrise","shots":[shot,second],
                "production":{"version":id(),"quotedAt":1234,"inputIds":[],"rows":[],"videoUsd":"0.80",
                    "firstUsd":"0.15","reserveUsd":"0.2","limitUsd":"1.15","customLimit":true,"belowEstimate":false,
                    "complete":true,"review":{"state":"ready","spentUsd":"0.15","frames":[]},
                    "filming":{"state":"making","jobs":[{"shotId":shot["id"],"callId":id(),"status":"pending","heldUsd":"0.4"}]}
                }}
            })).unwrap());
            Ok(())
        }).unwrap();
        let path = store.root.join(&sid).join(SESSION_FILE);
        let before = fs::read(&path).unwrap();
        store
            .install_director(&signing, release(2), || Ok(()))
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), before);
        let reopened = AssistantStore::for_owner(temp.path(), &owner).unwrap();
        let mut detail = reopened.load_detail(&sid).unwrap();
        detail.scope_video_projects("ofox.io");
        let visible = serde_json::to_value(&detail.messages).unwrap();
        assert_eq!(visible[0]["videoProject"]["directorVersion"]["revision"], 1);
        assert!(visible[0]["videoProject"]["directorVersion"]
            .get("signed")
            .is_none());
        let mut plan = reopened
            .load_record(&sid)
            .unwrap()
            .messages
            .remove(0)
            .video_project
            .unwrap();
        let mut fixed = plan.director_version.take().unwrap();
        let (chosen, text) =
            reopened.director_document(Some(&signing), ORIGINAL.into(), Some(fixed.clone()));
        assert_eq!(chosen.revision, 1);
        assert!(text.unwrap().contains("Offline version 1"));
        let (missing, text) =
            reopened.director_document(None, ORIGINAL.into(), Some(fixed.clone()));
        assert!(text.is_none());
        assert_eq!(missing.revision, 1);
        assert!(matches!(missing.notice, Some(Notice::Unavailable)));
        let (recovered, text) =
            reopened.director_document(Some(&signing), ORIGINAL.into(), Some(missing));
        assert!(recovered.notice.is_none());
        assert!(text.unwrap().contains("Offline version 1"));
        assert_eq!(
            reopened
                .director_document(Some(&signing), ORIGINAL.into(), None)
                .0
                .revision,
            2
        );
        fixed.revision = 2;
        assert!(fixed.resolve(Some(&signing), ORIGINAL, false).is_none());
        let (unavailable, body) =
            reopened.director_document(Some(&signing), ORIGINAL.into(), Some(fixed));
        assert!(body.is_none());
        assert!(matches!(unavailable.notice, Some(Notice::Unavailable)));
        assert_eq!(plan.shots[0].model.as_deref(), Some("approved/video"));
        let budget = plan.production.unwrap();
        assert_eq!(budget.limit_usd, "1.15");
        assert_eq!(budget.review.unwrap().spent_usd, "0.15");
        assert_eq!(budget.filming.unwrap().jobs[0].held_usd, "0.4");
    }
}
