use super::*;
use crate::services::assistant::{
    catalog,
    host::{Admit, BoxFuture, Environment, Identity},
    media_protocol::SaveMediaRequest,
    types::{DeleteRequest, Event},
};
const CLIP: &[u8] = include_bytes!("../../../../tests/fixtures/assistant-download/square.mp4");

struct Offline {
    root: PathBuf,
    identity: Identity,
}
impl Environment for Offline {
    fn identity(&self) -> BoxFuture<'_, Result<Identity, String>> {
        Box::pin(async { Ok(self.identity.clone()) })
    }
    fn api_key<'a>(
        &'a self,
        _: &'a Identity,
        _: Option<&'a str>,
        _: &'a Admit<'a>,
    ) -> BoxFuture<'a, Result<String, String>> {
        panic!("no key for a local export")
    }
    fn key_ready<'a>(&'a self, _: &'a Identity) -> BoxFuture<'a, bool> {
        panic!("no key check for a local export")
    }
    fn models<'a>(
        &'a self,
        _: &'a str,
        _: catalog::Source,
    ) -> BoxFuture<'a, Result<Vec<catalog::Model>, String>> {
        panic!("no catalog for a local export")
    }
    fn gateway_base(&self, _: &str) -> Result<String, String> {
        panic!("no gateway for a local export")
    }
    fn config_dir(&self) -> PathBuf {
        self.root.clone()
    }
    fn runtime_dir(&self) -> Result<PathBuf, String> {
        Err("assistant_runtime_unavailable".into())
    }
    fn emit(&self, _: Event) {}
}

struct Fixture {
    _dir: tempfile::TempDir,
    env: Arc<Offline>,
    host: Arc<AssistantHost>,
    project: Project,
}
fn setup(apex: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let owner = "ac".repeat(32);
    let env = Arc::new(Offline {
        root: dir.path().into(),
        identity: Identity {
            owner: owner.clone(),
            apex: apex.into(),
        },
    });
    let host = AssistantHost::new(env.clone());
    let store = host.store(&owner).unwrap();
    let sid = store.create("test/chat", false).unwrap().session.id;
    let mid = id();
    let shot = |duration| json!({"id":id(),"duration":duration,"camera":"pan","composition":"front","sellingPoint":"Glass"});
    store.mutate(&sid, |record|{
        record.messages.push(serde_json::from_value(json!({
            "id":mid,"role":"assistant","status":"completed","createdAt":1,"content":"Your sequence",
            "videoProject":{"apex":apex,"title":"Glass","shots":[shot(1),shot(2)]}
        })).unwrap());
        Ok(())
    }).unwrap();
    let scope = Scope {
        expected_owner: owner,
        expected_generation: host.generation(),
        session_id: sid,
        message_id: mid,
    };
    let project = Project {
        store,
        scope,
        apex: apex.into(),
    };
    Fixture {
        _dir: dir,
        env,
        host,
        project,
    }
}

fn no_picker() -> Result<Option<PathBuf>, String> {
    panic!("only import can open a picker")
}
impl Fixture {
    fn request(&self, action: Action) -> Request {
        Request {
            scope: self.project.scope.clone(),
            action,
        }
    }
    async fn import(&self) -> String {
        let path = self.env.root.join("素材 1.mp4");
        fs::write(&path, CLIP).unwrap();
        self.host
            .video_cut(self.request(Action::Import), move || Ok(Some(path)))
            .await
            .unwrap()
            .unwrap()
            .sources
            .remove(0)
            .id
    }
}

#[tokio::test]
async fn video_cut_stale_authority_and_failed_publication_leave_no_output() {
    for apex in ["ofox.ai", "ofox.io"] {
        let fixture = setup(apex);
        let p = &fixture.project;
        let host = &fixture.host;
        let mut request = fixture.request(Action::Import);
        request.scope.expected_owner = "other".into();
        assert_eq!(
            host.video_cut(request, no_picker).await.unwrap_err(),
            IDENTITY_CHANGED
        );
        let mut request = fixture.request(Action::Import);
        request.scope.expected_generation += 1;
        assert_eq!(
            host.video_cut(request, no_picker).await.unwrap_err(),
            IDENTITY_CHANGED
        );
        assert!(host
            .video_cut(fixture.request(Action::Import), || Ok(None))
            .await
            .unwrap()
            .is_none());
        let aid = fixture.import().await;
        let sid = &p.scope.session_id;
        let folder = p.store.attachment_root(sid).unwrap();
        let before = p.store.load_record(sid).unwrap();
        assert!(!before.attachments[0].selectable());
        assert!(p
            .prepare(&Action::Render {
                job_id: id(),
                source_ids: vec![aid.clone(), "../source".into()]
            })
            .is_err());
        let mut stale = timeline(p.plan(&before).unwrap());
        stale[0].1 += 1;
        let cut = Cut {
            production: None,
            revision: None,
            design: Default::default(),
            mix: Default::default(),
            version: None,
            sequence: vec![],
            sources: vec![aid.clone(), aid.clone()],
            timeline: stale,
        };
        assert!(p.publish(&folder.join(&aid), Some(cut), || Ok(())).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert_eq!(fs::read(folder.join(&aid)).unwrap(), CLIP);
        assert!(p.inspect().unwrap().outputs.is_empty());
        for region in [Some("other"), None] {
            p.store
                .mutate(sid, |r| {
                    r.messages[0].video_project.as_mut().unwrap().apex = region.map(str::to_owned);
                    Ok(())
                })
                .unwrap();
            assert_eq!(p.inspect().unwrap_err(), IDENTITY_CHANGED);
        }
        p.store
            .mutate(sid, |r| {
                r.messages[0].video_project.as_mut().unwrap().apex = Some(apex.into());
                r.session.deleted_at = Some(42);
                Ok(())
            })
            .unwrap();
        assert_eq!(p.inspect().unwrap_err(), "assistant_session_deleted");
    }
}

#[tokio::test]
async fn video_cut_cancellation_targets_only_the_matching_active_job() {
    let fixture = setup("ofox.ai");
    let aid = fixture.import().await;
    let job_id = id();
    let request = fixture.request(Action::Render {
        job_id: job_id.clone(),
        source_ids: vec![aid.clone(), aid],
    });
    let render = fixture.host.video_cut(request, no_picker);
    tokio::pin!(render);
    tokio::select! {
        biased;
        result=&mut render=>panic!("render should await private copies: {result:?}"),
        _=std::future::ready(())=>{}
    }
    let other = fixture.request(Action::Cancel { job_id: id() });
    assert!(fixture.host.video_cut(other, no_picker).await.is_err());
    let cancel = fixture.request(Action::Cancel { job_id });
    fixture.host.video_cut(cancel, no_picker).await.unwrap();
    assert_eq!(render.await.unwrap_err(), CANCELLED);
    assert!(fixture.project.inspect().unwrap().outputs.is_empty());
}

#[tokio::test]
#[ignore = "requires locally installed ffmpeg with libx264 and ffprobe"]
async fn video_cut_round_trip_decodes_saves_and_preserves_the_old_version() {
    for apex in ["ofox.ai", "ofox.io"] {
        let fixture = setup(apex);
        let aid = fixture.import().await;
        let scope = &fixture.project.scope;
        let sid = &scope.session_id;
        let store = &fixture.project.store;
        let body = json!({
            "sessionId":sid,"expectedOwner":scope.expected_owner,"expectedGeneration":scope.expected_generation,
            "messageId":scope.message_id,"action":"render","jobId":id(),"sourceIds":[aid,aid]
        });
        let request = serde_json::from_value(body.clone()).unwrap();
        let result = fixture
            .host
            .video_cut(request, no_picker)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.outputs.len(), 1);
        let output = &result.outputs[0].id;
        let folder = store.attachment_root(sid).unwrap();
        let bytes = fs::read(folder.join(output)).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
        let saved = tempfile::tempdir().unwrap();
        let target = saved.path().join("preview.mp4");
        let chosen = target.clone();
        let save = || SaveMediaRequest {
            authority: DeleteRequest {
                session_id: sid.clone(),
                expected_owner: scope.expected_owner.clone(),
                expected_generation: scope.expected_generation,
            },
            attachment_id: output.clone(),
            open: false,
        };
        fixture
            .host
            .save_media(save(), move |_| Ok(Some(chosen)))
            .await
            .unwrap();
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert!(fixture
            .host
            .save_media(save(), |_| Ok(None))
            .await
            .unwrap()
            .is_none());
        let read = tauri::http::Request::builder()
            .uri(format!(
                "assistant-media://localhost/{sid}/{output}?owner={}&generation={}",
                scope.expected_owner, scope.expected_generation
            ))
            .header("range", "bytes=0-11")
            .body(vec![])
            .unwrap();
        let preview = fixture.host.media_response(read).await;
        assert_eq!(preview.status(), 206);
        assert_eq!(preview.body(), &bytes[..12]);
        // Keep the first successful file while the next imported clip fails decode.
        let bad = fixture.env.root.join("corrupt.mp4");
        fs::write(&bad, &CLIP[..16]).unwrap();
        let sources = fixture
            .host
            .video_cut(fixture.request(Action::Import), move || Ok(Some(bad)))
            .await
            .unwrap()
            .unwrap()
            .sources;
        let first = result.timeline.unwrap();
        let mut clips = first.clips;
        clips[1].source_id = Some(sources[1].id.clone());
        let edited = fixture
            .host
            .video_cut(
                fixture.request(Action::Edit {
                    version: Some(first.version),
                    clips,
                    mix: None,
                }),
                no_picker,
            )
            .await
            .unwrap()
            .unwrap()
            .timeline
            .unwrap();
        let request = fixture.request(Action::Assemble {
            job_id: id(),
            version: edited.version,
        });
        assert_eq!(
            fixture
                .host
                .video_cut(request, no_picker)
                .await
                .unwrap_err(),
            FAILED
        );
        store.cleanup_orphan_attachments(sid).unwrap();
        let reopened = AssistantHost::new(fixture.env.clone());
        let versions = reopened
            .video_cut(fixture.request(Action::Inspect), no_picker)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(versions.outputs.len(), 1);
        assert_eq!(versions.outputs[0].id, *output);
        assert_eq!(fs::read(folder.join(output)).unwrap(), bytes);
        assert_eq!(fs::read(folder.join(aid)).unwrap(), CLIP);
        assert_eq!(fs::read(target).unwrap(), bytes);
        assert!(store.load_record(sid).unwrap().operations.is_empty());
    }
}

#[tokio::test]
async fn video_cut_timeline_rejects_stale_reordered_or_untrusted_inputs() {
    let f = setup("ofox.io");
    let aid = f.import().await;
    let source = vec![aid.clone(), aid.clone()];
    let prepared = f
        .project
        .prepare(&Action::Render {
            job_id: id(),
            source_ids: source,
        })
        .unwrap();
    let mut clips = prepared.cut.sequence.clone();
    clips.reverse();
    clips[0].start_frame = 6;
    clips[0].frames = 42;
    let edit = |clips| {
        f.request(Action::Edit {
            mix: None,
            version: None,
            clips,
        })
    };
    for invalid in [
        TimelineClip {
            shot_id: clips[1].shot_id.clone(),
            ..clips[0].clone()
        },
        TimelineClip {
            source_id: Some(id()),
            ..clips[0].clone()
        },
        TimelineClip {
            start_frame: u64::MAX,
            ..clips[0].clone()
        },
        TimelineClip {
            frames: 43,
            ..clips[0].clone()
        },
        TimelineClip {
            frames: 0,
            ..clips[0].clone()
        },
    ] {
        assert!(f
            .host
            .video_cut(edit(vec![invalid, clips[1].clone()]), no_picker)
            .await
            .is_err());
    }
    let result = f
        .host
        .video_cut(edit(clips.clone()), no_picker)
        .await
        .unwrap()
        .unwrap();
    let saved = result.timeline.unwrap();
    assert_eq!(saved.clips, clips);
    assert!(saved.output_id.is_none());
    // A second panel may still be showing the pristine storyboard.
    assert_eq!(
        f.project
            .prepare(&Action::Render {
                job_id: id(),
                source_ids: vec![aid.clone(), aid.clone()],
            })
            .err()
            .as_deref(),
        Some(timeline::STALE)
    );
    assert_eq!(
        f.host.video_cut(edit(clips), no_picker).await.unwrap_err(),
        timeline::STALE
    );
    let folder = f
        .project
        .store
        .attachment_root(&f.project.scope.session_id)
        .unwrap();
    assert_eq!(
        f.project
            .publish(&folder.join(&aid), Some(prepared.cut), || Ok(()))
            .unwrap_err(),
        timeline::STALE
    );
    assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
    let reloaded = AssistantHost::new(f.env.clone())
        .video_cut(f.request(Action::Inspect), no_picker)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reloaded.timeline.unwrap(), saved);
}

#[tokio::test]
#[ignore = "requires locally installed ffmpeg with libx264 and ffprobe"]
async fn video_cut_timeline_trim_and_rollback_keep_both_versions_without_charging() {
    for apex in ["ofox.ai", "ofox.io"] {
        let f = setup(apex);
        let one = f.import().await;
        let two = f.import().await;
        let p = &f.project;
        let folder = p.store.attachment_root(&p.scope.session_id).unwrap();
        let first = f
            .host
            .video_cut(
                f.request(Action::Render {
                    job_id: id(),
                    source_ids: vec![one.clone(), two.clone()],
                }),
                no_picker,
            )
            .await
            .unwrap()
            .unwrap()
            .timeline
            .unwrap();
        let old = first.output_id.clone().unwrap();
        let original = fs::read(folder.join(&old)).unwrap();
        let mut clips = first.clips.clone();
        clips.reverse();
        clips[0].start_frame = 12;
        clips[0].frames = 36;
        clips[1].source_id = Some(two.clone());
        let draft = f
            .host
            .video_cut(
                f.request(Action::Edit {
                    mix: None,
                    version: Some(first.version.clone()),
                    clips: clips.clone(),
                }),
                no_picker,
            )
            .await
            .unwrap()
            .unwrap()
            .timeline
            .unwrap();
        let second = f
            .host
            .video_cut(
                f.request(Action::Assemble {
                    version: draft.version,
                    job_id: id(),
                }),
                no_picker,
            )
            .await
            .unwrap()
            .unwrap();
        let current = second.timeline.unwrap();
        assert_eq!(current.clips, clips);
        assert_eq!(second.outputs.len(), 2);
        let new = current.output_id.unwrap();
        assert_ne!(new, old);
        let updated = fs::read(folder.join(&new)).unwrap();
        assert_ne!(original, updated);
        let back = f
            .host
            .video_cut(
                f.request(Action::Restore {
                    version: Some(current.version),
                    attachment_id: old.clone(),
                }),
                no_picker,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(back.outputs.len(), 2);
        let restored = back.timeline.unwrap();
        assert_eq!(restored.output_id, first.output_id);
        assert_eq!(restored.clips, first.clips);
        assert_ne!(restored.version, first.version);
        assert_eq!(fs::read(folder.join(old)).unwrap(), original);
        assert_eq!(fs::read(folder.join(new)).unwrap(), updated);
        assert_eq!(fs::read(folder.join(one)).unwrap(), CLIP);
        assert_eq!(fs::read(folder.join(two)).unwrap(), CLIP);
        assert!(p
            .store
            .load_record(&p.scope.session_id)
            .unwrap()
            .operations
            .is_empty());
    }
}

mod local_mix {
    use super::*;
    fn tone(seconds: u32) -> Vec<u8> {
        let size = seconds * 16000;
        let mut wav = b"RIFF".to_vec();
        wav.extend((size + 36).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16_u32.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(1_u16.to_le_bytes());
        wav.extend(8000_u32.to_le_bytes());
        wav.extend(16000_u32.to_le_bytes());
        wav.extend(2_u16.to_le_bytes());
        wav.extend(16_u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(size.to_le_bytes());
        for i in 0..size / 2 {
            let v = (f64::from(i) * std::f64::consts::PI / 8.).sin();
            wav.extend(((v * 16000.) as i16).to_le_bytes());
        }
        wav
    }

    fn level(volume: u8) -> serde_json::Value {
        json!({"volume":volume,"muted":false,"fadeInMs":0,"fadeOutMs":0})
    }

    async fn setup_audio(f: &Fixture) -> (String, Vec<TimelineClip>, serde_json::Value) {
        let aid = f.import().await;
        let path = f.env.root.join("music.wav");
        fs::write(&path, tone(1)).unwrap();
        let saved = f
            .host
            .video_cut(
                f.request(serde_json::from_value(json!({"action":"importAudio"})).unwrap()),
                move || Ok(Some(path)),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.sources.len(), 1);
        let audio = &saved.audio[0].id;
        let clips = f
            .project
            .prepare(&Action::Render {
                job_id: id(),
                source_ids: vec![aid.clone(), aid],
            })
            .unwrap()
            .cut
            .sequence;
        let mut music = level(60);
        music["fadeInMs"] = json!(500);
        music["fadeOutMs"] = json!(500);
        let mix = json!({"master":level(100),"original":level(0),"tracks":[
            {"bus":"music","sourceId":audio,"level":music,"offsetMs":0},
            {"bus":"effects","sourceId":audio,"level":level(40),"offsetMs":1000}
        ]});
        (audio.clone(), clips, mix)
    }

    #[tokio::test]
    #[ignore = "requires local ffmpeg and ffprobe"]
    async fn video_delivery_separate_stems_follow_music_loop_and_effect_offset() {
        let f = setup("ofox.io");
        let (audio, clips, mix) = setup_audio(&f).await;
        let saved = f
            .host
            .video_cut(
                f.request(Action::Edit {
                    version: None,
                    clips,
                    mix: Some(serde_json::from_value(mix).unwrap()),
                }),
                no_picker,
            )
            .await
            .unwrap()
            .unwrap()
            .timeline
            .unwrap();
        let t = f
            .host
            .video_cut(
                f.request(Action::Assemble {
                    version: saved.version,
                    job_id: id(),
                }),
                no_picker,
            )
            .await
            .unwrap()
            .unwrap()
            .timeline
            .unwrap();
        let picker = f.env.root.clone();
        let result = f
            .host
            .video_cut(
                f.request(Action::Deliver {
                    version: t.version,
                    job_id: id(),
                }),
                move || Ok(Some(picker)),
            )
            .await
            .unwrap()
            .unwrap()
            .delivery
            .unwrap();
        let dir = f.env.root.join(result.folder);
        let source = f
            .project
            .store
            .attachment_root(&f.project.scope.session_id)
            .unwrap()
            .join(audio);
        assert_eq!(
            fs::read(dir.join("music-01.wav")).unwrap(),
            fs::read(source).unwrap()
        );
        let pcm = |name: &str| {
            let bytes = fs::read(dir.join(name)).unwrap();
            let start = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
            let samples = &bytes[start..];
            assert_eq!(samples.len(), 3 * 48000 * 4);
            samples
                .chunks_exact(48000 * 4)
                .map(|s| s.iter().any(|b| *b != 0))
                .collect::<Vec<_>>()
        };
        assert_eq!(pcm("music-01-aligned.wav"), [true, true, true]);
        assert_eq!(pcm("effects-02-aligned.wav"), [false, true, false]);
    }
    #[tokio::test]
    async fn video_narration_generated_wav_keeps_its_own_duration_limit() {
        let f = setup("ofox.io");
        let (audio, mut clips, _) = setup_audio(&f).await;
        let mut library = f.project.inspect().unwrap();
        library.narration = library.audio.pop();
        let folder = f
            .project
            .store
            .attachment_root(&f.project.scope.session_id)
            .unwrap();
        fs::write(folder.join(&audio), tone(301)).unwrap();
        let stage = tempfile::tempdir().unwrap();
        let mut mix = mix::Mix::default();
        mix.include_narration(&audio, 0);
        clips[0].frames = 301 * 24;
        assert!(mix.prepare(stage.path(), &folder, &library, &clips).is_ok());
        clips[0].frames = 24;
        assert_eq!(
            mix.prepare(stage.path(), &folder, &library, &clips)
                .err()
                .as_deref(),
            Some("assistant_video_voice_too_long")
        );
    }

    #[tokio::test]
    async fn video_cut_mix_checks_audio_provenance_and_track_controls() {
        let f = setup("ofox.io");
        let (audio, clips, mix) = setup_audio(&f).await;
        let sid = &f.project.scope.session_id;
        let record = f.project.store.load_record(sid).unwrap();
        assert!(!record
            .attachments
            .iter()
            .find(|a| a.id == audio)
            .unwrap()
            .selectable());
        let edit = |mix| {
            f.request(Action::Edit {
                clips: clips.clone(),
                version: None,
                mix: Some(serde_json::from_value(mix).unwrap()),
            })
        };
        for (key, value) in [
            ("bus", json!("master")),
            ("bus", json!("narration")),
            ("sourceId", json!("../../x")),
            ("sourceId", json!(clips[0].source_id)),
            ("offsetMs", json!(3000)),
            ("level", level(130)),
        ] {
            let mut bad = mix.clone();
            bad["tracks"][0][key] = value;
            assert!(f.host.video_cut(edit(bad), no_picker).await.is_err());
        }
        let mut invalid = mix.clone();
        invalid["tracks"][0]["level"]["fadeInMs"] = json!(60_001);
        assert!(f.host.video_cut(edit(invalid), no_picker).await.is_err());
        let mut saved = f
            .host
            .video_cut(edit(mix), no_picker)
            .await
            .unwrap()
            .unwrap()
            .timeline
            .unwrap()
            .mix;
        let old = saved.clone();
        let change = |value| serde_json::from_value(value).unwrap();
        assert!(saved
            .apply(change(json!({"bus":"music","action":"set","value":101})))
            .is_err());
        saved
            .apply(change(json!({"bus":"music","action":"mute"})))
            .unwrap();
        assert!(saved
            .apply(change(json!({"bus":"music","action":"softer"})))
            .is_err());
        saved
            .apply(change(json!({"bus":"music","action":"unmute"})))
            .unwrap();
        assert_eq!(saved, old);
        assert!(mix::Mix::default()
            .apply(change(json!({"bus":"music","action":"mute"})))
            .is_err());
        let mut wrong = record;
        wrong
            .attachments
            .iter_mut()
            .find(|a| a.id == audio)
            .unwrap()
            .source_message_id = Some(id());
        assert!(f.project.collect(&wrong).unwrap().audio.is_empty());
        let fake = f.env.root.join("not-a-sound.wav");
        fs::write(&fake, b"not music").unwrap();
        assert!(f
            .host
            .video_cut(f.request(Action::ImportAudio), move || Ok(Some(fake)))
            .await
            .is_err());
        assert_eq!(f.project.inspect().unwrap().audio.len(), 1);
    }

    async fn samples(path: &Path, output: &str) -> Vec<f64> {
        let (ffmpeg, _) = render::binaries().unwrap();
        let args = [
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-i",
            output,
            "-map",
            "0:a:0",
            "-ar",
            "48000",
            "-ac",
            "1",
            "-f",
            "s16le",
            "samples.raw",
        ]
        .map(String::from);
        render::run(&ffmpeg, path, &args).await.unwrap();
        fs::read(path.join("samples.raw"))
            .unwrap()
            .chunks_exact(2)
            .map(|v| f64::from(i16::from_le_bytes([v[0], v[1]])))
            .collect()
    }
    fn rms(signal: &[f64], start: usize) -> f64 {
        let samples = &signal[start * 48..(start + 80) * 48];
        (samples.iter().map(|x| x * x).sum::<f64>() / samples.len() as f64).sqrt()
    }
    #[tokio::test]
    #[ignore = "requires local FFmpeg, libx264 and ffprobe"]
    async fn video_narration_auto_mix_lowers_music_only_while_the_voice_is_present() {
        let f = setup("ofox.ai");
        let (audio, clips, _) = setup_audio(&f).await;
        let folder = f
            .project
            .store
            .attachment_root(&f.project.scope.session_id)
            .unwrap();
        let voice = id();
        let mut wav = tone(1);
        for (i, pair) in wav[44..].chunks_exact_mut(2).enumerate() {
            let sample = ((i as f64 * std::f64::consts::PI / 4.0).sin() * 11000.) as i16;
            pair.copy_from_slice(&sample.to_le_bytes());
        }
        fs::write(folder.join(&voice), wav).unwrap();
        let mut library = f.project.inspect().unwrap();
        library.narration = Some(Entry {
            id: voice.clone(),
            name: "voice.wav".into(),
            source_ids: None,
        });
        for muted in [false, true] {
            let p = f
                .project
                .prepare(&Action::Render {
                    job_id: id(),
                    source_ids: clips.iter().map(|c| c.source_id.clone().unwrap()).collect(),
                })
                .unwrap();
            let mut gain = level(100);
            gain["muted"] = json!(muted);
            let mix: mix::Mix =
                serde_json::from_value(json!({"original":level(0),"master":level(100),"tracks":[
                  {"sourceId":audio,"bus":"music","offsetMs":0,"level":level(50)},
                  {"sourceId":voice,"bus":"narration","offsetMs":750,"level":gain}
                ]}))
                .unwrap();
            let audio = mix
                .prepare(p.stage.path(), &folder, &library, &clips)
                .unwrap();
            render::render(p.stage.path(), p.clips, &mix, &audio, &p.cut.design)
                .await
                .unwrap();
            let pcm = samples(p.stage.path(), "cut.mp4").await;
            let amplitude = |ms: usize, hz: f64| {
                let window = &pcm[ms * 48..(ms + 80) * 48];
                let projection = |phase: f64| {
                    window
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            v * (i as f64 * std::f64::consts::TAU * hz / 48000. + phase).sin()
                        })
                        .sum::<f64>()
                };
                projection(0.).hypot(projection(std::f64::consts::FRAC_PI_2)) / window.len() as f64
            };
            let bed = amplitude(300, 500.);
            assert!(bed > 2000.);
            assert!(amplitude(2650, 500.) > bed * 0.85);
            if muted {
                assert!(amplitude(1200, 500.) > bed * 0.85);
                assert!(amplitude(1200, 1000.) < 100.);
            } else {
                assert!(amplitude(1200, 500.) < bed * 0.55);
                assert!(amplitude(1200, 1000.) > 2500.);
            }
        }
    }
    #[tokio::test]
    #[ignore = "requires local FFmpeg, libx264 and ffprobe"]
    async fn video_cut_mix_decodes_fades_effects_mute_and_lower_music_after_restart() {
        for apex in ["ofox.ai", "ofox.io"] {
            let f = setup(apex);
            let (audio, clips, mix) = setup_audio(&f).await;
            let sid = &f.project.scope.session_id;
            let folder = f.project.store.attachment_root(sid).unwrap();
            let edit = f.request(Action::Edit {
                version: None,
                clips: clips.clone(),
                mix: Some(serde_json::from_value(mix).unwrap()),
            });
            let version = f
                .host
                .video_cut(edit, no_picker)
                .await
                .unwrap()
                .unwrap()
                .timeline
                .unwrap()
                .version;
            let first = f
                .host
                .video_cut(
                    f.request(Action::Assemble {
                        version,
                        job_id: id(),
                    }),
                    no_picker,
                )
                .await
                .unwrap()
                .unwrap()
                .timeline
                .unwrap();
            let old = first.output_id.as_ref().unwrap();
            let a = samples(&folder, old).await;
            assert!(a.len().abs_diff(144_000) <= 1024);
            assert!(rms(&a, 0) < rms(&a, 650) * 0.25);
            assert!(rms(&a, 2900) < rms(&a, 650) * 0.25);
            assert!(rms(&a, 1400) > rms(&a, 650) * 1.3);
            assert!((rms(&a, 2150) / rms(&a, 650) - 1.).abs() < 0.08);
            let host = AssistantHost::new(f.env.clone());
            let remix = |version: &str, bus: &str, action: &str| {
                f.request(serde_json::from_value(json!({"action":"remix","version":version,"jobId":id(),"change":{"bus":bus,"action":action}})).unwrap())
            };
            let second = host
                .video_cut(remix(&first.version, "music", "softer"), no_picker)
                .await
                .unwrap()
                .unwrap()
                .timeline
                .unwrap();
            let b = samples(&folder, second.output_id.as_ref().unwrap()).await;
            assert!((rms(&b, 650) / rms(&a, 650) - 0.75).abs() < 0.06);
            assert_eq!(second.clips, clips);
            assert!(host
                .video_cut(remix(&first.version, "master", "mute"), no_picker)
                .await
                .is_err());
            let third = host
                .video_cut(remix(&second.version, "master", "mute"), no_picker)
                .await
                .unwrap()
                .unwrap()
                .timeline
                .unwrap();
            let c = samples(&folder, third.output_id.as_ref().unwrap()).await;
            assert_eq!(rms(&c, 1400), 0.);
            let restored = host
                .video_cut(
                    f.request(Action::Restore {
                        version: Some(third.version),
                        attachment_id: old.clone(),
                    }),
                    no_picker,
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(restored.timeline.unwrap().mix, first.mix);
            assert_eq!(restored.outputs.len(), 3);
            assert_eq!(fs::read(folder.join(audio)).unwrap(), tone(1));
            assert_eq!(
                fs::read(folder.join(clips[0].source_id.as_ref().unwrap())).unwrap(),
                CLIP
            );
            assert!(f
                .project
                .store
                .load_record(sid)
                .unwrap()
                .operations
                .is_empty());
        }
    }
}

#[path = "brand_tests.rs"]
mod brand_tests;

#[tokio::test]
async fn video_cut_does_not_enable_provider_audio_on_a_silent_shot() {
    let f = setup("ofox.ai");
    let aid = f.import().await;
    let project = &f.project;
    let render = Action::Render {
        job_id: id(),
        source_ids: vec![aid.clone(), aid.clone()],
    };
    assert!(project
        .prepare(&render)
        .unwrap()
        .clips
        .iter()
        .all(|c| c.audio));
    project
        .store
        .mutate(&project.scope.session_id, |record| {
            record.messages[0]
                .generations
                .push(crate::services::assistant::types::MediaRecord {
                    kind: "video".into(),
                    model: "test/silent".into(),
                    params: json!({"generateAudio":false}),
                    status: "completed".into(),
                    apex: Some("ofox.ai".into()),
                    tool_call_id: Some(id()),
                    outputs: vec![aid],
                    ..Default::default()
                });
            Ok(())
        })
        .unwrap();
    assert!(project
        .prepare(&render)
        .unwrap()
        .clips
        .iter()
        .all(|c| !c.audio));
}

#[path = "blender_tests.rs"]
mod blender_tests;

#[test]
fn video_cut_photo_motion_is_editable_and_legacy_clips_stay_unchanged() {
    let old = json!({"shotId":"one","sourceId":"photo","startFrame":0,"frames":120});
    let clip: TimelineClip = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(serde_json::to_value(&clip).unwrap(), old);
    let mut moved = old;
    moved["photoMove"] = json!({"startZoom":100,"endZoom":225,"x":47,"y":45});
    moved["holdFrames"] = json!(48);
    let next: TimelineClip =
        serde_json::from_value(moved.clone()).expect("versioned source-preserving movement");
    assert_eq!(serde_json::to_value(&next).unwrap(), moved);
}

#[tokio::test]
async fn video_cut_film_honors_a_timed_closing_hold_without_truncating_the_audio() {
    let f = setup("ofox.ai");
    let aid = f.import().await;
    f.project
        .store
        .mutate(&f.project.scope.session_id, |record| {
            let s = &mut record.messages[0].video_project.as_mut().unwrap().shots[1];
            s.duration = 5;
            s.camera = "前3秒轻柔回拉，最后2秒完全锁定。".into();
            Ok(())
        })
        .unwrap();
    let prepared = f
        .project
        .prepare(&Action::FinishProduction {
            job_id: id(),
            source_ids: vec![aid.clone(), aid],
        })
        .unwrap();
    let clips = serde_json::to_value(&prepared.cut.sequence).unwrap();
    assert!(clips[0].get("holdFrames").is_none());
    assert_eq!(clips[1]["holdFrames"], 48);
    assert_eq!(clips[1]["frames"], 120);
    assert!(prepared.clips[1].audio);
}

async fn photo_fixture(f: &Fixture, bytes: &[u8]) -> String {
    let p = &f.project;
    let sid = &p.scope.session_id;
    let photo = id();
    let file:Attachment=serde_json::from_value(json!({"id":photo,"name":"front.png","mimeType":"image/png","status":"ready","sizeBytes":bytes.len()})).unwrap();
    fs::write(p.store.attachment_dir(sid).unwrap().join(&photo), bytes).unwrap();
    p.store
        .mutate(sid, |record| {
            let plan = record.messages[0].video_project.as_mut().unwrap();
            plan.input_ids = vec![photo.clone()];
            let mut shot = plan.shots[0].clone();
            shot.id = id();
            shot.camera = "前3秒轻柔回拉，最后2秒完全锁定。".into();
            plan.shots.push(shot);
            for s in &mut plan.shots {
                s.duration = 5;
                s.photo = Some(1);
            }
            record.messages[0].attachments.push(file.clone());
            record.attachments.push(file);
            Ok(())
        })
        .unwrap();
    photo
}

fn photo_action(source: &str, push: bool) -> Action {
    serde_json::from_value(json!({"action":"photoCut","sourceId":source,"jobId":id(),"version":null,"zoom":225,"pushIn":push,"x":50,"y":47})).unwrap()
}

#[tokio::test]
async fn video_cut_photo_motion_checks_origin_seams_holds_and_stale_versions() {
    for apex in ["ofox.ai", "ofox.io"] {
        let f = setup(apex);
        let other = f.import().await;
        let photo = photo_fixture(&f, b"private fixture").await;
        let p = &f.project;
        assert!(p.prepare(&photo_action(&other, false)).is_err());
        for push in [false, true] {
            let cut = p.prepare(&photo_action(&photo, push)).unwrap().cut;
            let seq = &cut.sequence;
            let z = |i: usize| seq[i].photo_move.unwrap();
            assert_eq!(z(0).start_zoom, if push { 100 } else { 225 });
            assert_eq!(z(0).end_zoom, z(1).start_zoom);
            assert_eq!(z(1).end_zoom, z(2).start_zoom);
            assert_eq!(z(2).end_zoom, 100);
            assert_eq!(seq[2].hold_frames, 48);
            assert_eq!(seq.iter().map(|c| c.frames).sum::<u64>(), 360);
        }
        let mut clips = p
            .prepare(&photo_action(&photo, false))
            .unwrap()
            .cut
            .sequence;
        let edit = |clips| Action::Edit {
            version: None,
            clips,
            mix: None,
        };
        clips[0].photo_move.as_mut().unwrap().end_zoom = 500;
        assert!(p.edit(edit(clips.clone()), || Ok(())).is_err());
        clips[0].photo_move.as_mut().unwrap().end_zoom = 150;
        clips[0].source_id = Some(other);
        assert!(p.edit(edit(clips.clone()), || Ok(())).is_err());
        clips[0].source_id = Some(photo.clone());
        p.edit(edit(clips), || Ok(())).unwrap();
        assert!(matches!(p.prepare(&photo_action(&photo,true)),Err(e) if e==timeline::STALE));
    }
}

#[tokio::test]
#[ignore = "requires locally installed ffmpeg with libx264 and ffprobe"]
async fn video_cut_photo_motion_real_render_and_restore() {
    let f = setup("ofox.ai");
    let (ffmpeg, _) = render::binaries().unwrap();
    let dir = f.env.root.as_path();
    render::run(
        &ffmpeg,
        dir,
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=486x864:duration=0.1",
            "-frames:v",
            "1",
            "front.png",
        ]
        .map(String::from),
    )
    .await
    .unwrap();
    let photo = photo_fixture(&f, &fs::read(dir.join("front.png")).unwrap()).await;
    let first = f
        .host
        .video_cut(f.request(photo_action(&photo, true)), no_picker)
        .await
        .unwrap()
        .unwrap()
        .timeline
        .unwrap();
    let mp4 = first.output_id.clone().unwrap();
    let sources = f
        .project
        .store
        .attachment_root(&f.project.scope.session_id)
        .unwrap();
    let stats = render::run(
        &ffmpeg,
        &sources,
        &[
            "-v",
            "error",
            "-i",
            &mp4,
            "-vf",
            "scale=64:64:flags=area,format=gray",
            "-an",
            "-f",
            "rawvideo",
            "sample.gray",
        ]
        .map(String::from),
    )
    .await
    .unwrap();
    assert!(stats.is_empty());
    let raw = fs::read(sources.join("sample.gray")).unwrap();
    assert_eq!(raw.len(), 360 * 4096);
    let difference = |a: usize, b: usize| {
        raw[a * 4096..(a + 1) * 4096]
            .iter()
            .zip(&raw[b * 4096..(b + 1) * 4096])
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum::<u32>()
            / 4096
    };
    assert!(difference(0, 119) > 10);
    for (a, b) in [(119, 120), (239, 240), (312, 359), (0, 359)] {
        assert!(difference(a, b) < 2, "{a} {b}");
    }
    let second = f
        .host
        .video_cut(
            f.request(Action::Assemble {
                job_id: id(),
                version: first.version,
            }),
            no_picker,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second.outputs.len(), 2);
    let restore = Action::Restore {
        attachment_id: mp4,
        version: second.timeline.map(|t| t.version),
    };
    let restored = f
        .host
        .video_cut(f.request(restore), no_picker)
        .await
        .unwrap()
        .unwrap()
        .timeline
        .unwrap();
    assert_eq!(restored.clips, first.clips);
}

#[tokio::test]
async fn video_cut_photo_motion_protects_unfinished_local_edits_before_spending() {
    let f = setup("ofox.io");
    let p = &f.project;
    let photo = photo_fixture(&f, b"fixture").await;
    let clips = p
        .prepare(&photo_action(&photo, false))
        .unwrap()
        .cut
        .sequence;
    let mut plan = p
        .plan(&p.store.load_record(&p.scope.session_id).unwrap())
        .unwrap()
        .clone();
    assert!(can_finish_production(&plan));
    plan.timeline = Some(Timeline {
        clips,
        output_id: None,
        version: id(),
        mix: Default::default(),
        layer: None,
        framing: Default::default(),
    });
    assert!(!can_finish_production(&plan));
    plan.timeline.as_mut().unwrap().output_id = Some(id());
    assert!(can_finish_production(&plan));
    let t = plan.timeline.as_mut().unwrap();
    t.clips.swap(0, 1);
    assert!(!can_finish_production(&plan));
    let t = plan.timeline.as_mut().unwrap();
    t.clips.swap(0, 1);
    t.clips[0].frames -= 1;
    assert!(!can_finish_production(&plan));
}

#[tokio::test]
async fn video_cut_photo_motion_replans_full_holds_without_a_jump_or_stale_lock() {
    let f = setup("ofox.ai");
    let photo = photo_fixture(&f, b"fixture").await;
    let p = &f.project;
    let record = p.store.load_record(&p.scope.session_id).unwrap();
    let mut plan = p.plan(&record).unwrap().clone();
    let library = p.collect(&record).unwrap();
    plan.shots[0].camera = "最后5秒完全锁定。".into();
    let mut action = photo_action(&photo, true);
    let clips = timeline::for_render(&plan, &library, &action).unwrap();
    let first = clips[0].photo_move.unwrap();
    assert_eq!(clips[0].hold_frames, 120);
    assert_eq!(first.start_zoom, first.end_zoom);
    assert_eq!(first.end_zoom, clips[1].photo_move.unwrap().start_zoom);
    let version = id();
    plan.timeline = Some(Timeline {
        clips,
        output_id: Some(id()),
        version: version.clone(),
        mix: Default::default(),
        layer: None,
        framing: Default::default(),
    });
    plan.shots[0].camera = "推近".into();
    plan.shots[2].camera = "回拉".into();
    if let Action::PhotoCut { version: base, .. } = &mut action {
        *base = Some(version);
    }
    let clips = timeline::for_render(&plan, &library, &action).unwrap();
    assert!(clips.iter().all(|c| c.hold_frames == 0));
    for s in &mut plan.shots {
        s.camera = "最后5秒完全锁定。".into();
    }
    let clips = timeline::for_render(&plan, &library, &action).unwrap();
    assert!(clips
        .iter()
        .all(|c| c.photo_move.unwrap().start_zoom == 100 && c.photo_move.unwrap().end_zoom == 100));
}

#[tokio::test]
async fn video_cut_photo_motion_blocks_withdrawn_layer_before_production() {
    let f = setup("ofox.io");
    let photo = photo_fixture(&f, b"fixture").await;
    let p = &f.project;
    let record = p.store.load_record(&p.scope.session_id).unwrap();
    let mut plan = p.plan(&record).unwrap().clone();
    let clips = p
        .prepare(&photo_action(&photo, false))
        .unwrap()
        .cut
        .sequence;
    plan.timeline = Some(Timeline {
        clips,
        output_id: Some(id()),
        version: id(),
        mix: Default::default(),
        layer: Some(
            serde_json::from_value(
                json!({"brand":{"captions":[{"startFrame":0,"endFrame":50,"text":"new logo"}]}}),
            )
            .unwrap(),
        ),
        framing: Default::default(),
    });
    assert!(can_finish_production(&plan));
    plan.withdrawn.push("new logo".into());
    assert!(!can_finish_production(&plan));
}

#[tokio::test]
async fn video_mixed_production_repair_only_one_shot_uses_bound_photo_and_checks_revision() {
    let f = setup("ofox.ai");
    let other = f.import().await;
    let original = photo_fixture(&f, b"original").await;
    assert_ne!(original, other);
    let p = &f.project;
    let first = p.prepare(&photo_action(&original, false)).unwrap().cut;
    let mut seq = first.sequence;
    for clip in &mut seq {
        clip.source_id = Some(other.clone());
        clip.photo_move = None;
    }
    let goal = seq[1].shot_id.clone();
    let repair = |v: &str, s: &str| {
        serde_json::from_value::<Action>(json!({"action":"replacePhoto","sourceId":original,"jobId":id(),"version":v,"shotId":s,"motion":{"kind":"still","zoom":100,"x":50,"y":50}})).unwrap()
    };
    let version = id();
    p.store
        .mutate(&p.scope.session_id, |record| {
            record.messages[0].video_project.as_mut().unwrap().timeline = Some(Timeline {
                clips: seq.clone(),
                version: version.clone(),
                output_id: Some(id()),
                mix: Default::default(),
                layer: None,
                framing: Default::default(),
            });
            Ok(())
        })
        .unwrap();
    assert!(p.prepare(&repair("old", &goal)).is_err());
    assert!(p.prepare(&repair(&version, "foreign")).is_err());
    let repaired = p.prepare(&repair(&version, &goal)).unwrap().cut.sequence;
    assert_eq!(repaired[0], seq[0]);
    assert_eq!(repaired[2], seq[2]);
    assert_eq!(repaired[1].source_id.as_deref(), Some(original.as_str()));
    assert_eq!(repaired[1].photo_move.unwrap().end_zoom, 100);
    assert_eq!(repaired[1].frames, seq[1].frames);
    let mut forged = repaired;
    forged[1].source_id = Some(other);
    assert!(p
        .edit(
            Action::Edit {
                version: Some(version),
                clips: forged,
                mix: None
            },
            || Ok(())
        )
        .is_err());
}

#[tokio::test]
#[ignore = "requires local FFmpeg and FFprobe"]
async fn video_mixed_production_never_stretches_later_photos_to_the_first_source() {
    let (ffmpeg, _) = render::binaries().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let mut clips = Vec::new();
    for (index, shape) in ["90x160", "160x90"].iter().enumerate() {
        let input = format!("input{index}");
        render::run(
            &ffmpeg,
            dir,
            &[
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                &format!("color=white:s={shape}"),
                "-frames:v",
                "1",
                "-c:v",
                "png",
                "-f",
                "image2",
                &input,
            ]
            .map(String::from),
        )
        .await
        .unwrap();
        clips.push(engine::Clip {
            input: index,
            join: None,
            source_size: None,
            photo_move: Some(timeline::PhotoMove {
                ambient: false,
                start_zoom: 100,
                end_zoom: 100,
                peak_zoom: None,
                x: 50,
                y: 50,
            }),
            hold_frames: 0,
            start_frame: 0,
            frames: 24,
            audio: false,
            demuxer: "png_pipe",
        });
    }
    let design = brand::Design::default();
    render::render(dir, clips, &Default::default(), &[], &design)
        .await
        .unwrap();
    render::run(
        &ffmpeg,
        dir,
        &[
            "-v",
            "error",
            "-i",
            "cut.mp4",
            "-vf",
            "scale=36:64:flags=area,format=gray",
            "-an",
            "-f",
            "rawvideo",
            "output.gray",
        ]
        .map(String::from),
    )
    .await
    .unwrap();
    let data = fs::read(dir.join("output.gray")).unwrap();
    let pixel = |frame, y| data[(frame * 64usize + y) * 36 + 18];
    assert!(pixel(10usize, 4usize) > 220);
    assert!(pixel(32, 32) > 220);
    assert!(
        pixel(32, 4) < 15,
        "landscape still was stretched to portrait"
    );
}

#[tokio::test]
#[ignore = "requires local FFmpeg and FFprobe"]
async fn video_mixed_production_renders_paired_moves_then_repairs_and_restores_only_the_movie() {
    let f = setup("ofox.ai");
    let (ffmpeg, _) = render::binaries().unwrap();
    let dir = f.env.root.as_path();
    render::run(
        &ffmpeg,
        dir,
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=486x864:duration=0.1",
            "-frames:v",
            "1",
            "front.png",
        ]
        .map(String::from),
    )
    .await
    .unwrap();
    let movie = f.import().await;
    let photo = photo_fixture(&f, &fs::read(dir.join("front.png")).unwrap()).await;
    let version = id();
    let p = &f.project;
    p.store
        .mutate(&p.scope.session_id, |r| {
            let plan = r.messages[0].video_project.as_mut().unwrap();
            let rows = plan
                .shots
                .iter()
                .zip(["push", "pull", "cloud"])
                .map(|(s, kind)| {
                    let mut row = json!({"shotId":s.id,"options":[]});
                    if kind != "cloud" {
                        row["localMotion"] = json!({"kind":kind,"zoom":235,"x":61,"y":47});
                    }
                    row
                })
                .collect::<Vec<_>>();
            let frames = plan
                .shots
                .iter()
                .map(|s| json!({"shotId":s.id,"attachmentId":photo}))
                .collect::<Vec<_>>();
            plan.production = Some(
                serde_json::from_value(json!({
                    "version":version,"quotedAt":0,"inputIds":[photo],"rows":rows,
                    "videoUsd":"0.1","firstUsd":"0.1","reserveUsd":"0.02","limitUsd":"0.12",
                    "customLimit":false,"belowEstimate":false,"complete":true,
                    "review":{"state":"ready","frames":frames,"spentUsd":"0"},
                    "filming":{"state":"assembling","jobs":[]}
                }))
                .unwrap(),
            );
            Ok(())
        })
        .unwrap();
    let create = |source: String| Action::FinishProduction {
        job_id: version.clone(),
        source_ids: vec![source, photo.clone(), movie.clone()],
    };
    assert!(p.prepare(&create(movie.clone())).is_err());
    let first = f
        .host
        .video_cut(f.request(create(photo.clone())), no_picker)
        .await
        .unwrap()
        .unwrap()
        .timeline
        .unwrap();
    let push = first.clips[0].photo_move.unwrap();
    let pull = first.clips[1].photo_move.unwrap();
    assert_eq!(
        (push.end_zoom, push.x, push.y),
        (pull.start_zoom, pull.x, pull.y)
    );
    assert_eq!(push.peak_zoom, None);
    assert_eq!(pull.end_zoom, 100);
    assert!(first.clips[2].photo_move.is_none());
    let repair=serde_json::from_value(json!({"action":"replacePhoto","sourceId":photo,"jobId":id(),"version":first.version,"shotId":first.clips[2].shot_id,"motion":{"kind":"still","zoom":100,"x":50,"y":50}})).unwrap();
    let fixed = f
        .host
        .video_cut(f.request(repair), no_picker)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fixed.outputs.len(), 2);
    let second = fixed.timeline.unwrap();
    assert_eq!(second.clips[..2], first.clips[..2]);
    assert_eq!(second.clips[2].hold_frames, 48);
    assert_eq!(second.clips[2].source_id.as_ref(), Some(&photo));
    let folder = p.store.attachment_root(&p.scope.session_id).unwrap();
    render::run(
        &ffmpeg,
        &folder,
        &[
            "-v",
            "error",
            "-i",
            second.output_id.as_deref().unwrap(),
            "-vf",
            "scale=64:64:flags=area,format=gray",
            "-an",
            "-f",
            "rawvideo",
            "sample.gray",
        ]
        .map(String::from),
    )
    .await
    .unwrap();
    let gray = fs::read(folder.join("sample.gray")).unwrap();
    assert_eq!(gray.len(), 360 * 4096);
    for (a, b) in [(119usize, 120usize), (239, 240), (312, 359), (0, 359)] {
        let diff = gray[a * 4096..(a + 1) * 4096]
            .iter()
            .zip(&gray[b * 4096..(b + 1) * 4096])
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum::<u32>();
        assert!(diff < 2 * 4096, "frames {a} and {b}");
    }
    let restore = Action::Restore {
        version: Some(second.version),
        attachment_id: first.output_id.unwrap(),
    };
    let old = f
        .host
        .video_cut(f.request(restore), no_picker)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(old.timeline.unwrap().clips, first.clips);
}

mod fidelity;
