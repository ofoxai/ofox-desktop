// The first quote has no eligible video model for a two-second shot.
// Users must still be able to bring their own pictures and make a free cut.
use super::*;

#[test]
fn video_early_stills_are_private_and_reprice_without_paid_keyframes() {
    replay(false, false);
}

#[test]
fn video_early_stills_allow_free_preview_when_video_is_unavailable() {
    replay(true, false);
}

#[test]
#[ignore = "local FFmpeg and FFprobe, sandboxed imported images and loopback planning"]
fn video_early_stills_complete_a_local_cut_after_reopening() {
    replay(false, true);
}

fn replay(with_photo: bool, render: bool) {
    let Some(bundle) = runtime_dir() else { return };
    runtime().block_on(async {
        for apex in ["ofox.ai", "ofox.io"] {
            check(&bundle, apex, with_photo, render).await;
        }
    });
}

async fn check(bundle: &Path, apex: &str, with_photo: bool, render: bool) {
    let config = tempfile::tempdir().unwrap();
    let gateway = Gateway::start();
    let env = TestEnv::new(config.path(), bundle, &[(apex, &gateway)]);
    *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video_model()];
    let host = AssistantHost::new(env.clone());
    let sid = create(&host).await;
    let mut extra = json!({});
    if with_photo {
        let path = picked(config.path(), "source.png", &png_bytes());
        let files = host
            .pick_attachments(&sid, move || Ok(vec![path]))
            .await
            .unwrap();
        extra["attachmentIds"] = json!([files[0].id]);
    }
    let shot = |seconds| json!({"duration":seconds,"camera":"Fixed camera","composition":"Keep the outline visible","productionHint":"still"});
    let draft = with_creative_brief(json!({"title":"Outline","shots":[shot(2),shot(5)]}));
    gateway.reply(Reply::ToolCalls(vec![("plan_product_video", draft)]));
    gateway.reply(Reply::Stream("Storyboard saved.".into()));
    let (_, end) = turn(
        &host,
        &env,
        request(&sid, "制作一条 7 秒的生活方式短视频，先给我分镜。", extra),
    )
    .await;
    assert_eq!(end.data["status"], "completed");
    let session = host.get_session(&sid).await.unwrap();
    let mid = &session.messages.last().unwrap().id;
    let mut scope = json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
    let q = dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
        .await
        .unwrap();
    assert_eq!(q["rows"].as_array().unwrap().len(), 2);
    assert!(q["rows"][0]["selected"].is_null());
    let q = dispatch(&host, &scope, &q, json!({"action":"limit","limitUsd":"0"}))
        .await
        .unwrap();
    assert_eq!(q["belowEstimate"], true);
    let count = gateway.requests().len();
    let ready = if with_photo {
        dispatch(&host, &scope, &q, json!({"action":"preview"}))
            .await
            .expect("Free original preview should not require a motion model")
    } else {
        assert!(dispatch(&host, &scope, &q, json!({"action":"preview"}))
            .await
            .is_err());
        let mut pick = scope.clone();
        pick["action"] = json!("importImage");
        let path = picked(config.path(), "input.png", &png_bytes());
        let lib = host
            .video_cut(serde_json::from_value(pick).unwrap(), move || {
                Ok(Some(path))
            })
            .await
            .unwrap()
            .unwrap();
        let image = &lib.images[0].id;
        let version = q["version"].as_str().unwrap();
        let read = |suffix: &str| {
            tauri::http::Request::builder()
                .uri(format!(
                    "assistant-media://localhost/{sid}/{image}{suffix}?owner={}&generation={}",
                    owner(),
                    host.generation()
                ))
                .body(vec![])
                .unwrap()
        };
        let link = format!("/product/{mid}/{version}");
        assert_eq!(host.media_response(read("")).await.status(), 404);
        assert_eq!(
            host.media_response(read(&link)).await.status(),
            200,
            "the current quote must be able to preview its own import"
        );
        assert_eq!(
            host.media_response(read(&format!("/product/{}/{}", types::id(), version)))
                .await
                .status(),
            404
        );
        let frames: Vec<_> = q["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| json!({"shotId":r["shotId"],"attachmentId":image}))
            .collect();
        let request = json!({"action":"bindFrames","frames":frames});
        for bad in [
            json!([frames[0]]),
            json!([frames[1], frames[0]]),
            json!([frames[0], frames[0]]),
            json!([frames[0],{"shotId":frames[1]["shotId"],"attachmentId":types::id()}]),
            json!([frames[0],{"shotId":frames[1]["shotId"],"attachmentId":image,"endId":types::id()}]),
        ] {
            assert!(dispatch(
                &host,
                &scope,
                &q,
                json!({"action":"bindFrames","frames":bad})
            )
            .await
            .is_err());
        }
        let ready = dispatch(&host, &scope, &q, request.clone()).await.unwrap();
        assert!(dispatch(&host, &scope, &q, request.clone()).await.is_err());
        assert!(dispatch(&host, &scope, &ready, request).await.is_err());
        assert_eq!(host.media_response(read(&link)).await.status(), 404);
        assert_eq!(host.media_response(read("")).await.status(), 200);
        assert_eq!(ready["review"]["frames"][1]["attachmentId"], *image);
        ready
    };
    assert_eq!(ready["review"]["state"], "ready");
    assert_eq!(ready["previewUsd"], "0");
    assert!(ready["previewModel"].is_null());
    assert_eq!(ready["limitUsd"], "0");
    assert!(dispatch(&host, &scope, &ready, json!({"action":"produce"}))
        .await
        .is_err());
    let mut current = ready;
    for row in q["rows"].as_array().unwrap() {
        current=dispatch(&host,&scope,&current,json!({"action":"route","shotId":row["shotId"],"motion":{"kind":"still","zoom":100,"x":50,"y":50}})).await.unwrap();
    }
    assert_eq!(current["complete"], true);
    assert_eq!(current["videoUsd"], "0");
    assert_eq!(gateway.requests().len(), count);
    host.shutdown().await;
    let reopened = AssistantHost::new(env);
    scope["expectedGeneration"] = json!(reopened.generation());
    let persisted = dispatch(&reopened, &scope, &Value::Null, json!({"action":"quote"}))
        .await
        .unwrap();
    assert_eq!(current, persisted);
    if render {
        let approved = dispatch(
            &reopened,
            &scope,
            &persisted,
            json!({"action":"limit","limitUsd":persisted["firstUsd"]}),
        )
        .await
        .unwrap();
        dispatch(&reopened, &scope, &approved, json!({"action":"produce"}))
            .await
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            let q = dispatch(&reopened, &scope, &Value::Null, json!({"action":"quote"}))
                .await
                .unwrap();
            let state = &q["filming"]["state"];
            if state == "completed" {
                break;
            }
            assert!(state != "paused" && Instant::now() < deadline, "{state}");
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        let session = reopened.get_session(&sid).await.unwrap();
        let plan = session
            .messages
            .last()
            .unwrap()
            .video_project
            .as_ref()
            .unwrap();
        let cut = &serde_json::to_value(plan).unwrap()["timeline"];
        assert!(cut["outputId"].is_string());
        assert_eq!(cut["clips"][0]["frames"], 48);
        assert_eq!(cut["clips"][1]["frames"], 120);
        let downloads = tempfile::tempdir().unwrap();
        let output = downloads
            .path()
            .canonicalize()
            .unwrap()
            .join("reviewed.mp4");
        let dest = output.clone();
        let save = json!({"sessionId":sid, "expectedOwner":owner(), "expectedGeneration":reopened.generation(), "attachmentId":cut["outputId"]});
        assert_eq!(
            reopened
                .save_media(serde_json::from_value(save).unwrap(), move |_| Ok(Some(
                    dest
                )))
                .await
                .unwrap(),
            Some(output.clone())
        );
        assert_eq!(&std::fs::read(output).unwrap()[4..8], b"ftyp");
        assert_eq!(gateway.requests().len(), count);
    }
    reopened.shutdown().await;
}

#[test]
fn video_early_stills_remain_scoped_and_keep_constraints_after_one_ai_edit() {
    let Some(bundle) = runtime_dir() else { return };
    runtime().block_on(mixed_edit(&bundle));
}

async fn mixed_edit(bundle: &Path) {
    let config = tempfile::tempdir().unwrap();
    let gateway = Gateway::start();
    let env = TestEnv::new(config.path(), bundle, &[("ofox.ai", &gateway)]);
    let mut cheap = serde_json::to_value(image_model()).unwrap();
    cheap["id"] = json!("test/generation-only");
    cheap["image"]["edits"] = json!(false);
    cheap["image"]["perImagePrice"] = json!("0.001");
    cheap["supportedEndpoints"] = json!(["/v1/images/generations"]);
    *env.catalog.lock().unwrap() = vec![
        vision_model(),
        serde_json::from_value(cheap).unwrap(),
        image_model(),
        video_model(),
    ];
    let host = AssistantHost::new(env.clone());
    let sid = create(&host).await;
    let mut projects = vec![];
    for title in ["Morning", "Night"] {
        let shot =
            json!({"duration":5,"camera":"Fixed camera","composition":"Keep the outline visible"});
        let draft = with_creative_brief(json!({"title":title,"shots":[shot,shot,shot]}));
        gateway.reply(Reply::ToolCalls(vec![("plan_product_video", draft)]));
        gateway.reply(Reply::Stream("Storyboard saved.".into()));
        let (_, end) = turn(
            &host,
            &env,
            request(
                &sid,
                &format!("另外制作一条 15 秒的生活方式短视频，先给我分镜。{title}"),
                json!({}),
            ),
        )
        .await;
        assert_eq!(end.data["status"], "completed");
        let session = host.get_session(&sid).await.unwrap();
        let mid = &session.messages.last().unwrap().id;
        let scope = json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
        let q = dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
            .await
            .unwrap();
        projects.push((scope, q));
    }
    let [(scope, q), (other, b)] = projects.as_slice() else {
        unreachable!()
    };
    assert_ne!(scope["messageId"], other["messageId"]);
    let mut pick = scope.clone();
    pick["action"] = json!("importImage");
    let path = picked(config.path(), "poster.png", &png_bytes());
    let lib = host
        .video_cut(serde_json::from_value(pick).unwrap(), move || {
            Ok(Some(path))
        })
        .await
        .unwrap()
        .unwrap();
    let image = &lib.images[0].id;
    let start_gateway = gateway.requests().len();
    let bind = |q: &Value| {
        let frames: Vec<_> = q["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| json!({"shotId":r["shotId"],"attachmentId":image}))
            .collect();
        json!({"action":"bindFrames","frames":frames})
    };
    let url = format!(
        "assistant-media://localhost/{sid}/{image}/product/{}/{}?owner={}&generation={}",
        other["messageId"].as_str().unwrap(),
        b["version"].as_str().unwrap(),
        owner(),
        host.generation()
    );
    assert_eq!(
        host.media_response(
            tauri::http::Request::builder()
                .uri(url)
                .body(vec![])
                .unwrap()
        )
        .await
        .status(),
        404
    );
    assert!(dispatch(&host, other, b, bind(b)).await.is_err());
    let ready = dispatch(&host, scope, q, bind(q)).await.unwrap();
    let ready = dispatch(
        &host,
        scope,
        &ready,
        json!({"action":"limit","limitUsd":"1"}),
    )
    .await
    .unwrap();
    let mut price = scope.clone();
    price["version"] = ready["version"].clone();
    price["shotId"] = ready["rows"][2]["shotId"].clone();
    price["edge"] = json!("start");
    let offer = serde_json::to_value(
        host.video_frame_quote(serde_json::from_value(price.clone()).unwrap())
            .await
            .unwrap(),
    )
    .unwrap();
    let generate = |offer: &Value| json!({"action":"frame","edit":{"shotId":price["shotId"],"edge":"start","source":{"action":"generate","offer":offer}}});
    assert_eq!(q["previewModel"], "test/generation-only");
    assert_eq!(offer["model"], "test/image");
    assert_eq!(offer["costUsd"], "0.02");
    let mut forged = offer.clone();
    forged["openingId"] = json!(types::id());
    assert_eq!(offer["openingId"], *image);
    assert!(dispatch(&host, scope, &ready, generate(&forged))
        .await
        .is_err());
    forged.as_object_mut().unwrap().remove("openingId");
    assert!(dispatch(&host, scope, &ready, generate(&forged))
        .await
        .is_err());
    assert_eq!(gateway.requests().len(), start_gateway);
    gateway.reply(Reply::Json(200, json!({"data":[{"b64_json":PNG_1X1}]})));
    let edited = dispatch(&host, scope, &ready, generate(&offer))
        .await
        .unwrap();
    assert_eq!(edited["review"]["spentUsd"], "0.02");
    assert_eq!(edited["review"]["frames"][0]["attachmentId"], *image);
    assert_ne!(edited["review"]["frames"][2]["attachmentId"], *image);
    let route = |motion: Value| json!({"action":"route","shotId":ready["rows"][1]["shotId"],"motion":motion});
    let mixed = dispatch(
        &host,
        scope,
        &edited,
        route(json!({"kind":"still","zoom":100,"x":50,"y":50})),
    )
    .await
    .unwrap();
    gateway.reply(Reply::Json(
        400,
        json!({"error":{"message":"stop after first fake submission"}}),
    ));
    let produce = json!({"action":"produce"});
    let (result, local_next) = match dispatch(&host, scope, &mixed, produce.clone()).await {
        Ok(result) => (result, true),
        Err(reason) => {
            // Without FFmpeg + FFprobe the local insert must fail preflight
            // before even the first cloud request. Explicitly choose cloud
            // for the insert to exercise the edited frame on these hosts too.
            assert_eq!(reason, "assistant_video_cut_unavailable");
            assert_eq!(gateway.requests().len(), start_gateway + 1);
            let cloud = dispatch(&host, scope, &mixed, route(Value::Null))
                .await
                .unwrap();
            assert_eq!(cloud["review"]["frames"], edited["review"]["frames"]);
            (
                dispatch(&host, scope, &cloud, produce).await.unwrap(),
                false,
            )
        }
    };
    assert_eq!(result["filming"]["state"], "paused");
    let requests = gateway.requests();
    let first = requests
        .iter()
        .find(|r| r.path == "/v1/videos")
        .expect("first cloud shot");
    let prompt = first.body["prompt"].as_str().unwrap();
    assert!(prompt.contains("exact spelling"), "{prompt}");
    assert_eq!(prompt.contains("next shot"), local_next, "{prompt}");
    assert_eq!(requests[start_gateway].path, "/v1/images/edits");
    assert_eq!(requests.len(), start_gateway + 2);
    host.shutdown().await;
}

#[test]
#[ignore = "local FFmpeg and FFprobe, interrupted preview on loopback only"]
fn video_early_stills_finish_locally_after_interrupted_preview_without_retrying() {
    let bundle = runtime_dir().expect("prepared assistant");
    runtime().block_on(local_recovery(&bundle));
}

async fn local_recovery(bundle: &Path) {
    use super::super::video_retake::cut;
    let config = tempfile::tempdir().unwrap();
    let gateway = Gateway::start();
    let env = TestEnv::new(config.path(), bundle, &[("ofox.io", &gateway)]);
    *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video_model()];
    let host = AssistantHost::new(env.clone());
    let sid = create(&host).await;
    let shot = json!({"duration":5,"camera":"Static","composition":"Outline at the window"});
    let draft = with_creative_brief(json!({"title":"Recovery","shots":[shot,shot]}));
    gateway.reply(Reply::ToolCalls(vec![("plan_product_video", draft)]));
    gateway.reply(Reply::Stream("Storyboard saved.".into()));
    let (_, end) = turn(
        &host,
        &env,
        request(&sid, "制作一条10秒的生活方式视频，先给我分镜。", json!({})),
    )
    .await;
    assert_eq!(end.data["status"], "completed");
    let session = host.get_session(&sid).await.unwrap();
    let mid = &session.messages.last().unwrap().id;
    let scope = json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"messageId":mid,"sessionId":sid});
    let quote = json!({"action":"quote"});
    let q = dispatch(&host, &scope, &Value::Null, quote.clone())
        .await
        .unwrap();
    gateway.reply(Reply::Json(200, json!({"data":[{"b64_json":PNG_1X1}]})));
    gateway.reply(Reply::Json(
        400,
        json!({"error":{"message":"interrupt second image"}}),
    ));
    let paused = dispatch(&host, &scope, &q, json!({"action":"preview"}))
        .await
        .unwrap();
    assert_eq!(paused["review"]["state"], "paused");
    assert_eq!(paused["review"]["spentUsd"], "0.02");
    let calls = gateway.requests().len();
    let mut pick = scope.clone();
    pick["action"] = json!("importImage");
    let path = picked(config.path(), "local.png", &png_bytes());
    let lib = host
        .video_cut(serde_json::from_value(pick).unwrap(), move || {
            Ok(Some(path))
        })
        .await
        .unwrap()
        .unwrap();
    let image = &lib.images[0].id;
    assert!(
        lib.sources.iter().any(|s| &s.id == image),
        "the local cut needs a still after the preview paused"
    );
    let clips: Vec<_> = q["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| json!({"shotId":r["shotId"],"sourceId":image,"startFrame":0,"frames":120}))
        .collect();
    let draft = cut(
        &host,
        &scope,
        json!({"action":"edit","version":null,"clips":clips}),
    )
    .await;
    let saved = cut(
        &host,
        &scope,
        json!({"action":"assemble","version":draft["timeline"]["version"],"jobId":types::id()}),
    )
    .await;
    assert!(saved["timeline"]["outputId"].is_string());
    let after = dispatch(&host, &scope, &Value::Null, quote).await.unwrap();
    assert_eq!(paused["review"], after["review"]);
    for action in ["preview", "produce", "produceOnce"] {
        assert!(dispatch(&host, &scope, &after, json!({"action":action}))
            .await
            .is_err());
    }
    assert_eq!(calls, gateway.requests().len());
    host.shutdown().await;
}
