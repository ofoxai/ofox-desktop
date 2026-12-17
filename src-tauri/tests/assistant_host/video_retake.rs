use super::video_frames::dispatch;
use super::*;
use sha2::{Digest, Sha256};

pub(super) async fn cut(host: &Arc<AssistantHost>, scope: &Value, action: Value) -> Value {
    let mut request = scope.clone();
    request
        .as_object_mut()
        .unwrap()
        .extend(action.as_object().unwrap().clone());
    let result = host
        .video_cut(serde_json::from_value(request).unwrap(), || Ok(None))
        .await
        .unwrap()
        .unwrap();
    serde_json::to_value(result).unwrap()
}
pub(super) async fn retake(
    host: &Arc<AssistantHost>,
    scope: &Value,
    action: Value,
) -> Result<Value, String> {
    let mut request = scope.clone();
    request
        .as_object_mut()
        .unwrap()
        .extend(action.as_object().unwrap().clone());
    host.video_retake(serde_json::from_value(request).unwrap())
        .await
}
fn queue(gateway: &Gateway) {
    let job = types::id();
    gateway.reply(Reply::Json(202, json!({"id":job,"status":"pending"})));
    gateway.reply(Reply::Json(200,json!({"id":job,"status":"completed","usage":{"video_cost":"0.15"},"mirror_urls":[VIDEO_FIXTURE_URL]})));
    gateway.reply(Reply::Bytes("video/mp4", VIDEO_FIXTURE.to_vec()));
}
pub(super) async fn wait(host: &Arc<AssistantHost>, scope: &Value, redo: bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let q = dispatch(host, scope, &Value::Null, json!({"action":"quote"}))
            .await
            .unwrap();
        let state = if redo {
            &q["retakes"][0]["status"]
        } else {
            &q["filming"]["state"]
        };
        if state == "completed" {
            return q;
        }
        assert!(state != "paused" && Instant::now() < deadline, "{q}");
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

#[test]
#[ignore = "local FFmpeg, isolated video fixture and two mock regions"]
fn video_retake_follows_edited_order_and_preserves_the_other_files() {
    let bundle = runtime_dir().unwrap();
    runtime().block_on(run_fixture(&bundle, false));
}

#[test]
#[ignore = "local FFmpeg, no paid service, isolated gateway in both regions"]
fn video_repair_limits_retries_preserves_ties_and_honors_stop() {
    runtime().block_on(run_fixture(&runtime_dir().unwrap(), true));
}
async fn run_fixture(bundle: &Path, repair: bool) {
    for apex in ["ofox.ai", "ofox.io"] {
        let config = tempfile::tempdir().unwrap();
        let gateway = Gateway::start();
        let env = TestEnv::new(config.path(), bundle, &[(apex, &gateway)]);
        *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video_model()];
        let host = AssistantHost::new(env.clone());
        let sid = create(&host).await;
        let image = host
            .pick_attachments(&sid, {
                let path = picked(config.path(), "front.png", &png_bytes());
                move || Ok(vec![path])
            })
            .await
            .unwrap()
            .remove(0);
        let shots=(1..=3).map(|i|json!({"duration":5,"sellingPoint":format!("Bottle {i}"),"composition":format!("View {i}"),"camera":if repair {"Push in 30%"} else {"hold"}})).collect::<Vec<_>>();
        let mut plan = with_creative_brief(json!({"title":"Bottle","shots":shots}));
        // Distinct purposes let the quote prove which clip was selected after
        // reordering. Product details remain independent of the shot title.
        for (i, purpose) in ["Reveal the cap", "Follow the glass", "Hold the label"]
            .into_iter()
            .enumerate()
        {
            plan["shots"][i]["purpose"] = json!(purpose);
        }
        gateway.reply(Reply::ToolCalls(vec![("plan_product_video", plan)]));
        gateway.reply(Reply::Stream("Storyboard ready".into()));
        let (_, end) = turn(
            &host,
            &env,
            request(
                &sid,
                "Create a 15-second commercial",
                json!({"attachmentIds":[image.id]}),
            ),
        )
        .await;
        assert_eq!(end.data["status"], "completed");
        let detail = host.get_session(&sid).await.unwrap();
        let mid = &detail.messages.last().unwrap().id;
        let mut scope = json!({"sessionId":sid,"messageId":mid,"expectedOwner":owner(),"expectedGeneration":host.generation()});
        let quote = dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
            .await
            .unwrap();
        let ready = dispatch(&host, &scope, &quote, json!({"action":"preview"}))
            .await
            .unwrap();
        for _ in 0..3 {
            queue(&gateway);
        }
        dispatch(&host, &scope, &ready, json!({"action":"produce"}))
            .await
            .unwrap();
        let original = wait(&host, &scope, false).await;
        if repair {
            Box::pin(exercise_repair(
                host,
                &gateway,
                env,
                config.path(),
                scope,
                apex,
            ))
            .await;
            continue;
        }
        let mut audio = scope.clone();
        audio["action"] = json!("importAudio");
        let path = picked(config.path(), "music.wav", &wav(1));
        let library = host
            .video_cut(serde_json::from_value(audio).unwrap(), move || {
                Ok(Some(path))
            })
            .await
            .unwrap()
            .unwrap();
        let music = &library.audio[0].id;
        let level = json!({"volume":100,"muted":false,"fadeInMs":0,"fadeOutMs":0});
        let mix = json!({"original":level,"master":level,"tracks":[{"sourceId":music,"bus":"music","offsetMs":0,"level":level}]});
        let timeline = serde_json::to_value(library.timeline).unwrap();
        let mut clips = timeline["clips"].as_array().unwrap().clone();
        clips.swap(0, 2);
        clips[2]["startFrame"] = json!(12);
        clips[2]["frames"] = json!(100);
        let edited = cut(
            &host,
            &scope,
            json!({"action":"edit","version":timeline["version"],"clips":clips,"mix":mix}),
        )
        .await;
        let saved=cut(&host,&scope,json!({"action":"assemble","version":edited["timeline"]["version"],"jobId":types::id()})).await;
        let prior = &saved["timeline"];
        let store =
            cc_switch_lib::assistant::store::AssistantStore::for_owner(config.path(), &owner())
                .unwrap();
        let dir = store.attachment_dir(&sid).unwrap();
        let digest = |id: &str| Sha256::digest(std::fs::read(dir.join(id)).unwrap());
        let ids = clips
            .iter()
            .map(|c| c["sourceId"].as_str().unwrap())
            .chain([music.as_str(), prior["outputId"].as_str().unwrap()])
            .collect::<Vec<_>>();
        let hashes = ids.iter().map(|id| digest(id)).collect::<Vec<_>>();
        host.shutdown().await;
        let host = AssistantHost::new(env.clone());
        scope["expectedGeneration"] = json!(host.generation());
        let ask = json!({"action":"quote","timelineVersion":prior["version"],"number":3,"instruction":"slow water droplets","change":{"bus":"music","action":"softer"}});
        let offer = retake(&host, &scope, ask.clone()).await.unwrap();
        assert_eq!(offer["shotId"], original["rows"][0]["shotId"]);
        assert_eq!(offer["title"], "Reveal the cap");
        assert_eq!(
            detail
                .messages
                .last()
                .unwrap()
                .video_project
                .as_ref()
                .unwrap()
                .shots[0]
                .selling_point
                .as_deref(),
            Some("Bottle 1")
        );
        assert_eq!(offer["costUsd"], "0.15");
        assert_eq!(offer["raise"], true);
        let submit =
            |offer: &Value, raise: bool| json!({"action":"submit","offer":offer,"raise":raise});
        let mut bad = offer.clone();
        bad["shotId"] = clips[0]["shotId"].clone();
        assert!(retake(&host, &scope, submit(&bad, true)).await.is_err());
        assert!(retake(&host, &scope, submit(&offer, false)).await.is_err());
        *env.video_price.lock().unwrap() = "0.04".into();
        assert!(retake(&host, &scope, submit(&offer, true)).await.is_err());
        *env.video_price.lock().unwrap() = "0.03".into();
        let retry = types::id();
        if apex == "ofox.io" {
            gateway.reply(Reply::Json(202, json!({"id":retry,"status":"pending"})));
            gateway.reply(Reply::Json(200,json!({"id":retry,"status":"completed","usage":{"video_cost":"0.15"},"mirror_urls":["http://localhost/private"]})));
        } else {
            queue(&gateway);
        }
        let (a, b) = tokio::join!(
            retake(&host, &scope, submit(&offer, true)),
            retake(&host, &scope, submit(&offer, true))
        );
        assert_ne!(a.is_ok(), b.is_ok(), "{a:?} {b:?}");
        if apex == "ofox.io" {
            let deadline = Instant::now() + Duration::from_secs(15);
            let pending = loop {
                let q = dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
                    .await
                    .unwrap();
                let item = &q["retakes"][0];
                if item["status"] != "queued" {
                    break item.clone();
                }
                assert!(Instant::now() < deadline, "{q}");
                tokio::time::sleep(Duration::from_millis(75)).await;
            };
            assert_eq!(pending["status"], "downloadFailed");
            assert_eq!(pending["costUsd"], "0.15");
            assert!(retake(&host, &scope, ask.clone()).await.is_err());
            gateway.reply(Reply::Json(200,json!({"id":retry,"status":"completed","usage":{"video_cost":"0.15"},"mirror_urls":[VIDEO_FIXTURE_URL]})));
            gateway.reply(Reply::Bytes("video/mp4", VIDEO_FIXTURE.to_vec()));
            let mut recovery = scope.clone();
            recovery["toolCallId"] = pending["callId"].clone();
            host.resume_video(serde_json::from_value(recovery).unwrap())
                .await
                .unwrap();
        }
        let q = wait(&host, &scope, true).await;
        assert_eq!(q["retakes"][0]["costUsd"], "0.15");
        let calls = gateway.requests();
        let posts = calls
            .iter()
            .filter(|r| r.path == "/v1/videos")
            .collect::<Vec<_>>();
        assert_eq!(posts.len(), 4);
        let prompt = posts[3].body["prompt"].as_str().unwrap();
        assert!(prompt.contains("slow water droplets") && prompt.contains("View 1"));
        assert!(prompt.contains("Reveal the cap") && prompt.contains("Bottle 1"));
        assert!(!prompt.contains("softer"));
        let result = cut(&host, &scope, json!({"action":"inspect"})).await;
        let current = &result["timeline"];
        assert_eq!(current["clips"][0], clips[0]);
        assert_eq!(current["clips"][1], clips[1]);
        assert_ne!(current["clips"][2]["sourceId"], clips[2]["sourceId"]);
        assert_eq!(current["clips"][2]["frames"], 100);
        assert_eq!(current["clips"][2]["startFrame"], 12);
        assert_eq!(current["mix"]["tracks"][0]["level"]["volume"], 75);
        assert_ne!(current["outputId"], prior["outputId"]);
        let mut check = scope.clone();
        check["version"] = prior["version"].clone();
        assert!(host
            .video_quality(serde_json::from_value(check.clone()).unwrap())
            .await
            .is_err());
        check["version"] = current["version"].clone();
        let mut mismatch = check.clone();
        mismatch["expectedGeneration"] = json!(99_999);
        assert!(host
            .video_quality(serde_json::from_value(mismatch).unwrap())
            .await
            .is_err());
        let review = host
            .video_quality(serde_json::from_value(check).unwrap())
            .await
            .unwrap();
        let review = serde_json::to_value(review).unwrap();
        assert_eq!(review["outputId"], current["outputId"]);
        assert_eq!(review["reports"].as_array().unwrap().len(), 3);
        for (i, row) in review["reports"].as_array().unwrap().iter().enumerate() {
            assert_eq!(row["sourceId"], current["clips"][i]["sourceId"]);
            assert_eq!(row["shotId"], current["clips"][i]["shotId"]);
            assert!(row["frames"].as_u64().unwrap() > 0, "{row}");
            assert_eq!(row["references"][0]["id"], image.id);
            assert!(!row["manual"].as_array().unwrap().is_empty());
        }
        assert_eq!(gateway.requests().len(), calls.len());
        assert_eq!(hashes, ids.iter().map(|id| digest(id)).collect::<Vec<_>>());
        assert!(retake(&host, &scope, ask).await.is_err());
        let restored=cut(&host,&scope,json!({"action":"restore","version":current["version"],"attachmentId":prior["outputId"]})).await;
        assert_eq!(restored["timeline"]["clips"], prior["clips"]);
        assert_eq!(restored["timeline"]["mix"], prior["mix"]);
        // A durable media receipt can outlive the process that was meant
        // to update the project's retake ledger. Never replace a newer cut.
        host.shutdown().await;
        store
            .mutate(&sid, |record| {
                let m = record.messages.iter_mut().find(|m| m.id == *mid).unwrap();
                let project = m.video_project.as_mut().unwrap();
                let item = &mut project.production.as_mut().unwrap().retakes[0];
                item.status = "queued".into();
                item.cost_usd = None;
                item.output_id = None;
                item.cut_id = None;
                Ok(())
            })
            .unwrap();
        let host = AssistantHost::new(env.clone());
        scope["expectedGeneration"] = json!(host.generation());
        host.recover_all().await;
        let recovered = dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
            .await
            .unwrap();
        let recovered = &recovered["retakes"][0];
        assert_eq!(recovered["status"], "paused");
        assert_eq!(recovered["costUsd"], "0.15");
        assert_eq!(recovered["outputId"], current["clips"][2]["sourceId"]);
        assert!(recovered["cutId"].is_null());
        assert_eq!(
            cut(&host, &scope, json!({"action":"inspect"})).await["timeline"],
            restored["timeline"]
        );
        assert_eq!(gateway.requests().len(), calls.len());
        let mut request = json!({"action":"quote","timelineVersion":restored["timeline"]["version"],"number":3,"instruction":"reveal the back label"});
        assert!(retake(&host, &scope, request.clone()).await.is_err());
        request["instruction"] = json!("slow motion");
        let next = retake(&host, &scope, request.clone()).await.unwrap();
        let expected = (offer["totalUsd"]
            .as_str()
            .unwrap()
            .parse::<rust_decimal::Decimal>()
            .unwrap()
            + rust_decimal::Decimal::new(15, 2))
        .normalize()
        .to_string();
        assert_eq!(next["totalUsd"], expected);
        gateway.reply(Reply::Json(
            400,
            json!({"error":{"message":"not available"},"usage":{"video_cost":"0.000000"}}),
        ));
        let rejected = retake(&host, &scope, submit(&next, true)).await.unwrap();
        assert_eq!(rejected["status"], "paused");
        assert_eq!(rejected["costUsd"], "0");
        let next = retake(&host, &scope, request.clone()).await.unwrap();
        assert_eq!(next["totalUsd"], expected);
        // A bare 400 is just as unresolved as a 502. Exercise both
        // terminal reservations without resetting the ledger.
        gateway.reply(Reply::Json(
            if apex == "ofox.ai" { 400 } else { 502 },
            json!({"error":{"message":"unknown status"}}),
        ));
        let unknown = retake(&host, &scope, submit(&next, false)).await.unwrap();
        assert_eq!(unknown["status"], "paused");
        assert!(unknown["costUsd"].is_null());
        assert!(retake(&host, &scope, request).await.is_err());
        assert_eq!(
            gateway
                .requests()
                .iter()
                .filter(|r| r.path == "/v1/videos")
                .count(),
            6
        );
        assert_no_secret_on_disk(config.path(), &[KEY, NEW_KEY]);
        host.shutdown().await;
    }
}

async fn exercise_repair(
    host: Arc<AssistantHost>,
    gateway: &Gateway,
    env: Arc<TestEnv>,
    config: &Path,
    mut scope: Value,
    apex: &str,
) {
    let store =
        cc_switch_lib::assistant::store::AssistantStore::for_owner(config, &owner()).unwrap();
    let sid = scope["sessionId"].as_str().unwrap();
    let initial = cut(&host, &scope, json!({"action":"inspect"})).await;
    let mut timeline = initial["timeline"].clone();
    if timeline["outputId"].is_null() {
        timeline = cut(
            &host,
            &scope,
            json!({"action":"assemble","version":timeline["version"],"jobId":types::id()}),
        )
        .await["timeline"]
            .clone();
    }
    let number = 1;
    let assess = json!({"action":"assess","number":number,"timelineVersion":timeline["version"]});
    let modify = |planning: Option<String>| {
        store
            .mutate(sid, |record| {
                let message = record
                    .messages
                    .iter_mut()
                    .find(|m| m.id == scope["messageId"])
                    .unwrap();
                let budget = message
                    .video_project
                    .as_mut()
                    .unwrap()
                    .production
                    .as_mut()
                    .unwrap();
                budget.limit_usd = "1".into();
                budget.planning_usd = planning;
                Ok(())
            })
            .unwrap()
    };
    modify(None);
    assert!(retake(&host, &scope, assess.clone()).await.is_err());
    modify(Some("0.01".into()));
    let offer = retake(&host, &scope, assess.clone()).await.unwrap();
    assert_eq!(offer["repair"]["kind"], "camera", "{offer}");
    assert_eq!(offer["repair"]["through"], 2);
    assert_eq!(offer["repair"]["extraUsd"], "0.3");
    let approved = json!({"action":"repair","offer":offer});
    let mut fake = approved.clone();
    fake["offer"]["repair"]["through"] = json!(3);
    assert!(retake(&host, &scope, fake).await.is_err());
    assert!(retake(
        &host,
        &scope,
        json!({"action":"submit","offer":offer,"raise":false})
    )
    .await
    .is_err());
    *env.video_price.lock().unwrap() = "0.04".into();
    assert!(retake(&host, &scope, approved.clone()).await.is_err());
    *env.video_price.lock().unwrap() = "0.03".into();
    let count = || {
        gateway
            .requests()
            .iter()
            .filter(|r| r.path == "/v1/videos")
            .count()
    };
    assert_eq!(count(), 3);
    let gate = Arc::new(AtomicBool::new(false));
    let stop = apex == "ofox.io";
    if stop {
        let job = types::id();
        gateway.reply(Reply::Json(202, json!({"id":job,"status":"pending"})));
        gateway.reply(Reply::Wait(gate.clone(),Box::new(Reply::Json(200,json!({"id":job,"status":"completed","usage":{"video_cost":"0.15"},"mirror_urls":[VIDEO_FIXTURE_URL]})))));
        gateway.reply(Reply::Bytes("video/mp4", VIDEO_FIXTURE.to_vec()));
    } else {
        queue(gateway);
        queue(gateway);
    }
    let submitted = retake(&host, &scope, approved.clone()).await.unwrap();
    assert_eq!(submitted["status"], "queued", "{submitted}");
    if stop {
        let stopped = retake(
            &host,
            &scope,
            json!({"action":"stopRepair","callId":submitted["callId"]}),
        )
        .await;
        gate.store(true, Ordering::SeqCst);
        assert_eq!(stopped.unwrap()["stopped"], true);
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    let ledger = loop {
        let q = dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
            .await
            .unwrap();
        let records = q["retakes"].as_array().unwrap();
        let last = records.last().unwrap();
        if last["status"] == "paused" && last["comparison"]["next"] != true {
            break records.clone();
        }
        assert!(Instant::now() < deadline, "{q}");
        tokio::time::sleep(Duration::from_millis(120)).await;
    };
    let expected = if stop { 1 } else { 2 };
    assert_eq!(ledger.len(), expected, "{ledger:?}");
    for (i, item) in ledger.iter().enumerate() {
        assert_eq!(item["costUsd"], "0.15");
        assert_eq!(item["offer"]["repair"]["attempt"], i + 1);
        assert_eq!(item["stopped"], stop);
        if !stop {
            assert_eq!(item["comparison"]["selected"], false);
            assert_eq!(
                item["comparison"]["score"],
                item["offer"]["repair"]["before"]
            );
        }
    }
    if !stop {
        let posts = gateway
            .requests()
            .into_iter()
            .filter(|r| r.path == "/v1/videos")
            .collect::<Vec<_>>();
        assert_ne!(posts[3].body["prompt"], posts[4].body["prompt"]);
        assert_eq!(posts[3].body["model"], posts[4].body["model"]);
    }
    assert_eq!(count(), 3 + expected);
    assert_eq!(
        cut(&host, &scope, json!({"action":"inspect"})).await["timeline"],
        timeline
    );
    host.shutdown().await;
    let host = AssistantHost::new(env);
    scope["expectedGeneration"] = json!(host.generation());
    host.recover_all().await;
    assert!(retake(&host, &scope, approved).await.is_err());
    let next = retake(&host, &scope, assess).await;
    if stop {
        assert_eq!(next.unwrap()["repair"]["attempt"], 2);
    } else {
        assert!(next.is_err());
    }
    assert_eq!(count(), 3 + expected);
    host.shutdown().await;
}
