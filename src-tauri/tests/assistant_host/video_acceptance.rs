//! One offline rehearsal with a sandboxed account, local HTTP gateway and
//! previously authorized perfume fixtures. No external endpoint or API key.
use super::video_frames::dispatch;
use super::video_production::budget;
use super::video_retake::{cut, retake, wait};
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use cc_switch_lib::assistant::store::AssistantStore;
use sha2::{Digest, Sha256};
use std::fs;

fn digest(path: &Path) -> String {
    format!("{:x}", Sha256::digest(fs::read(path).unwrap()))
}
fn queue(gateway: &Gateway, clip: &Path) {
    let job = types::id();
    gateway.reply(Reply::Json(202, json!({"id":job,"status":"pending"})));
    gateway.reply(Reply::Json(200,json!({"id":job,"status":"completed","usage":{"video_cost":"0.15"},"mirror_urls":[VIDEO_FIXTURE_URL]})));
    gateway.reply(Reply::Bytes("video/mp4", fs::read(clip).unwrap()));
}
async fn import(host: &Arc<AssistantHost>, scope: &Value, action: &str, path: PathBuf) -> Value {
    let mut req = scope.clone();
    req["action"] = json!(action);
    let lib = host
        .video_cut(serde_json::from_value(req).unwrap(), move || Ok(Some(path)))
        .await
        .unwrap()
        .unwrap();
    serde_json::to_value(lib).unwrap()
}
async fn save(host: &Arc<AssistantHost>, scope: &Value, id: &Value, target: PathBuf) {
    assert!(!target.exists());
    let req = json!({"sessionId":scope["sessionId"],"attachmentId":id,"expectedOwner":scope["expectedOwner"],"expectedGeneration":scope["expectedGeneration"]});
    let destination = target.clone();
    assert_eq!(
        host.save_media(serde_json::from_value(req).unwrap(), move |_| Ok(Some(
            destination
        )))
        .await
        .unwrap(),
        Some(target)
    );
}
async fn reopen(env: &Arc<TestEnv>, scope: &mut Value, apex: &str) -> Arc<AssistantHost> {
    let host = AssistantHost::new(env.clone());
    host.recover_all().await;
    let index = host.list_video_projects().await.unwrap();
    assert_eq!(index["apex"], apex);
    assert_eq!(index["owner"], owner());
    assert_eq!(index["projects"].as_array().unwrap().len(), 1);
    let row = &index["projects"][0];
    assert_eq!(row["messageId"], scope["messageId"]);
    assert_eq!(row["sessionId"], scope["sessionId"]);
    assert_eq!(row["duration"], 30);
    assert_eq!(row["shotCount"], 6);
    let loaded = host
        .get_session(row["sessionId"].as_str().unwrap())
        .await
        .unwrap();
    assert!(loaded
        .messages
        .iter()
        .any(|m| m.id == row["messageId"] && m.video_project.is_some()));
    *scope = json!({"expectedOwner":index["owner"],"expectedGeneration":index["generation"],"messageId":row["messageId"],"sessionId":row["sessionId"]});
    host
}

#[test]
#[ignore = "offline 30-second acceptance replay with separately prepared, authorized local inputs"]
fn video_acceptance() {
    let Some(input) = std::env::var_os("OFOX_VIDEO_ACCEPTANCE_DIR") else {
        eprintln!("video_acceptance skipped, see docs/assistant-video-acceptance.md");
        return;
    };
    let root = PathBuf::from(input);
    assert!(root.is_absolute() && root.join("fixture.json").is_file());
    let bundle = runtime_dir().unwrap();
    let evidence = tempfile::Builder::new()
        .prefix("replay-")
        .tempdir_in(&root)
        .unwrap();
    runtime().block_on(async {
        for apex in ["ofox.ai", "ofox.io"] {
            let dest = evidence.path().join(apex);
            fs::create_dir(&dest).unwrap();
            Box::pin(run(&root, &dest, &bundle, apex)).await;
        }
    });
    let saved = evidence.keep();
    println!(
        "Saved offline video acceptance evidence in {}",
        saved.file_name().unwrap().to_string_lossy()
    );
}
async fn run(root: &Path, dest: &Path, bundle: &Path, apex: &str) {
    let sandbox = tempfile::tempdir().unwrap();
    let gateway = Gateway::start();
    let env = TestEnv::new(sandbox.path(), bundle, &[(apex, &gateway)]);
    let mut model = video_model();
    model.video.as_mut().unwrap().aspect_ratios = vec!["9:16".into()];
    *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), model];
    let host = AssistantHost::new(env.clone());
    let sid = create(&host).await;
    let photo = root.join("photo.png");
    let image = host
        .pick_attachments(&sid, move || Ok(vec![photo]))
        .await
        .unwrap()
        .remove(0);
    let shots = ["玻璃轮廓", "瓶盖掠光", "瓶身水滴", "镜面倒影", "水滴细节", "正面定格"]
        .iter()
        .enumerate()
        .map(|(i,label)|json!({"duration":5,"sellingPoint":label,"composition":format!("ONDE 正面第{}镜",i+1),"camera":"慢速推近"}))
        .collect::<Vec<_>>();
    gateway.reply(Reply::ToolCalls(vec![(
        "plan_product_video",
        with_creative_brief(json!({"title":"ONDE","shots":shots})),
    )]));
    gateway.reply(Reply::Stream("分镜已保存".into()));
    let (_, end) = turn(
        &host,
        &env,
        request(
            &sid,
            "帮我制作一条 30 秒的高端香水广告，具有电影质感，适合小红书和抖音发布",
            json!({"attachmentIds":[image.id]}),
        ),
    )
    .await;
    assert_eq!(end.data["status"], "completed");
    let detail = host.get_session(&sid).await.unwrap();
    let mid = &detail.messages.last().unwrap().id;
    let mut scope = json!({"sessionId":sid,"messageId":mid,"expectedOwner":owner(),"expectedGeneration":host.generation()});
    let quote = budget(&host, &scope, "quote", &Value::Null).await.unwrap();
    let declined = budget(&host, &scope, "declinePreview", &quote)
        .await
        .unwrap();
    assert!(budget(&host, &scope, "preview", &quote).await.is_err());
    let preview = budget(&host, &scope, "preview", &declined).await.unwrap();
    assert_eq!(preview["review"]["state"], "ready");
    assert_eq!(preview["review"]["frames"].as_array().unwrap().len(), 6);
    let files = import(&host, &scope, "importImage", root.join("frame.png")).await;
    let changed=dispatch(&host,&scope,&preview,json!({"action":"frame","edit":{"shotId":preview["rows"][2]["shotId"],"edge":"start","source":{"action":"replace","attachmentId":files["images"][0]["id"]}}})).await.unwrap();
    for i in 0..6 {
        assert_eq!(
            changed["review"]["frames"][i] != preview["review"]["frames"][i],
            i == 2
        );
    }
    host.shutdown().await;
    let host = reopen(&env, &mut scope, apex).await;
    let open = budget(&host, &scope, "quote", &Value::Null).await.unwrap();
    assert_eq!(open["review"], changed["review"]);
    let ready = budget(&host, &scope, "declineVideo", &open).await.unwrap();
    assert!(budget(&host, &scope, "produce", &open).await.is_err());
    assert!(gateway
        .requests()
        .iter()
        .all(|r| r.path == "/v1/chat/completions"));
    for i in 1..=6 {
        queue(&gateway, &root.join(format!("shot{i}.mp4")));
    }
    budget(&host, &scope, "produce", &ready).await.unwrap();
    let approved = wait(&host, &scope, false).await;
    let audio = import(&host, &scope, "importAudio", root.join("music.wav")).await;
    let music = &audio["audio"][0]["id"];
    let logos = import(&host, &scope, "importImage", root.join("logo.png")).await;
    let logo = logos["logos"].as_array().unwrap().last().unwrap()["id"].clone();
    let t = &logos["timeline"];
    let level = json!({"volume":100,"muted":false,"fadeInMs":0,"fadeOutMs":0});
    let mut silent = level.clone();
    silent["muted"] = json!(true);
    let mix = json!({"original":silent,"master":level,"tracks":[{"sourceId":music,"bus":"music","offsetMs":0,"level":level}]});
    let draft = cut(
        &host,
        &scope,
        json!({"action":"edit","version":t["version"],"clips":t["clips"],"mix":mix}),
    )
    .await;
    // The first replay exposed an overlap between the bottle cap and the
    // logo. Use the same reserved foreground bounds as the layout editor.
    let framing = json!({"shape":"portrait","anchor":"center","fit":"safe"});
    let safe = cut(
        &host,
        &scope,
        json!({"action":"reframe","jobId":types::id(),"version":draft["timeline"]["version"],"framing":framing}),
    ).await;
    let captions = ["IN LIGHT", "ON GLASS", "ONDE"]
        .iter()
        .enumerate()
        .map(|(i, line)| json!({"text":line,"startFrame":i*240+24,"endFrame":i*240+192}))
        .collect::<Vec<_>>();
    let brand = json!({
        "logo":{"sourceId":logo,"startFrame":0,"endFrame":720,"corner":"topRight"},
        "captions":captions
    });
    let atlas = STANDARD.encode(fs::read(root.join("labels.png")).unwrap());
    let original=cut(&host,&scope,json!({"action":"package","jobId":types::id(),"version":safe["timeline"]["version"],"brand":brand,"atlas":atlas})).await;
    let before = &original["timeline"];
    assert_eq!(before["framing"], framing);
    assert_eq!(before["layer"]["brand"]["logo"], brand["logo"]);
    assert_eq!(before["layer"]["brand"]["captions"], brand["captions"]);
    let store = AssistantStore::for_owner(sandbox.path(), &owner()).unwrap();
    let dir = store.attachment_dir(&sid).unwrap();
    let hash = |id: &Value| digest(&dir.join(id.as_str().unwrap()));
    let originals = before["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| hash(&c["sourceId"]))
        .collect::<Vec<_>>();
    assert_eq!(
        originals,
        (1..=6)
            .map(|i| digest(&root.join(format!("shot{i}.mp4"))))
            .collect::<Vec<_>>()
    );
    let music_hash = hash(music);
    assert_eq!(music_hash, digest(&root.join("music.wav")));
    let original_hash = hash(&before["outputId"]);
    save(
        &host,
        &scope,
        &before["outputId"],
        dest.join("original.mp4"),
    )
    .await;
    save(
        &host,
        &scope,
        &original["variants"][before["outputId"].as_str().unwrap()]["srtId"],
        dest.join("original.srt"),
    )
    .await;
    assert_eq!(
        gateway
            .requests()
            .iter()
            .filter(|r| r.path == "/v1/videos")
            .count(),
        6
    );
    host.shutdown().await;
    let host = reopen(&env, &mut scope, apex).await;
    assert_eq!(
        cut(&host, &scope, json!({"action":"inspect"})).await["timeline"],
        *before
    );
    let count = gateway.requests().len();
    // Exact IPC produced by the natural-language interaction in VideoRetake.test.tsx.
    let offer=retake(&host,&scope,json!({"action":"quote","timelineVersion":before["version"],"number":3,"instruction":"水滴慢动作","change":{"bus":"music","action":"softer"}})).await.unwrap();
    assert_eq!(offer["shotId"], approved["rows"][2]["shotId"]);
    assert_eq!(gateway.requests().len(), count);
    queue(&gateway, &root.join("take3.mp4"));
    retake(
        &host,
        &scope,
        json!({"action":"submit","offer":offer,"raise":offer["raise"]}),
    )
    .await
    .unwrap();
    let updated = wait(&host, &scope, true).await;
    assert_eq!(updated["retakes"][0]["costUsd"], "0.15");
    let edited = cut(&host, &scope, json!({"action":"inspect"})).await;
    let after = &edited["timeline"];
    assert_eq!(after["framing"], framing);
    assert_eq!(after["layer"]["brand"], before["layer"]["brand"]);
    let mut sources = Vec::new();
    for (i, expected) in originals.iter().enumerate() {
        let a = &before["clips"][i];
        let b = &after["clips"][i];
        assert_eq!(a["shotId"], b["shotId"]);
        assert_eq!(a["frames"], 120);
        assert_eq!(b["frames"], 120);
        assert_eq!(hash(&a["sourceId"]), *expected);
        let sha = hash(&b["sourceId"]);
        if i == 2 {
            assert_ne!(a["sourceId"], b["sourceId"]);
            assert_eq!(sha, digest(&root.join("take3.mp4")));
            assert_ne!(sha, *expected);
        } else {
            assert_eq!(a, b);
            assert_eq!(sha, *expected);
        }
        sources.push(sha);
    }
    assert_eq!(after["mix"]["tracks"][0]["level"]["volume"], 75);
    assert_eq!(hash(music), music_hash);
    let calls = gateway.requests();
    let extra = &calls[count..];
    let posts = extra
        .iter()
        .filter(|r| r.path == "/v1/videos")
        .collect::<Vec<_>>();
    assert_eq!(posts.len(), 1);
    let prompt = posts[0].body["prompt"].as_str().unwrap();
    assert!(prompt.contains("水滴慢动作") && prompt.contains("第3镜") && !prompt.contains("音乐"));
    assert!(!extra.iter().any(|r| r.path.starts_with("/v1/images")
        || r.path.starts_with("/v1/audio")
        || r.path == "/v1/chat/completions"));
    let restored = cut(
        &host,
        &scope,
        json!({"action":"restore","version":after["version"],"attachmentId":before["outputId"]}),
    )
    .await;
    assert_eq!(restored["timeline"]["clips"], before["clips"]);
    assert_eq!(restored["timeline"]["mix"], before["mix"]);
    assert_eq!(restored["timeline"]["framing"], framing);
    assert_eq!(hash(&before["outputId"]), original_hash);
    save(&host, &scope, &after["outputId"], dest.join("revised.mp4")).await;
    save(
        &host,
        &scope,
        &edited["variants"][after["outputId"].as_str().unwrap()]["srtId"],
        dest.join("revised.srt"),
    )
    .await;
    assert_eq!(
        digest(&dest.join("original.srt")),
        digest(&dest.join("revised.srt"))
    );
    let local=cut(&host,&scope,json!({"action":"remix","jobId":types::id(),"version":restored["timeline"]["version"],"change":{"bus":"music","action":"softer"}})).await;
    assert_eq!(local["timeline"]["clips"], before["clips"]);
    assert_eq!(local["timeline"]["mix"], after["mix"]);
    assert_eq!(gateway.requests().len(), calls.len());
    let evidence = json!({"mode":"local-gateway-replay","apex":apex,"platform":std::env::consts::OS,"initialVideoPosts":6,"additionalVideoPosts":posts.len(),"remixPosts":0,"mockVideoCostsUsd":approved["filming"]["jobs"].as_array().unwrap().iter().map(|j|j["costUsd"].clone()).collect::<Vec<_>>(),"mockRetakeUsd":updated["retakes"][0]["costUsd"],"originalSources":originals,"revisedSources":sources,"musicSha256":music_hash,"originalMp4":original_hash,"revisedMp4":hash(&after["outputId"]),"restoredMp4":hash(&before["outputId"]),"musicGain":[100,75]});
    fs::write(
        dest.join("replay.json"),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .unwrap();
    assert_no_secret_on_disk(sandbox.path(), &[KEY, NEW_KEY]);
    host.shutdown().await;
}
