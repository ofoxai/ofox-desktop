//! Replay authored plans through the bundled assistant, host and local encoder.
//! The single PNG and synthetic cloud clip test routing and file ownership only.
use super::super::video_frames::dispatch;
use super::*;

struct Case {
    scene: &'static str,
    prompt: &'static str,
    shots: [(&'static str, &'static str); 3],
}

#[test]
#[ignore = "requires FFmpeg, FFprobe and the bundled assistant, loopback gateway only"]
fn video_director_six_scenes_produce_only_the_approved_shots() {
    let bundle = runtime_dir().expect("prepare the bundled assistant for scene replay");
    let cases = [
        Case {
            scene: "Event",
            prompt: "用这张海报做一条15秒活动宣传片，保留日期和地点。",
            shots: [
                ("push", "聚焦海报标题"),
                ("pull", "拉回海报全貌"),
                ("still", "保留原始日期和地点"),
            ],
        },
        Case {
            scene: "Lead",
            prompt: "做个报名视频，15 秒，保留原图上的报名入口。",
            shots: [
                ("still", "展示课程名称"),
                ("push", "看清适用人群后回到全景"),
                ("still", "定格原图报名入口"),
            ],
        },
        Case {
            scene: "Recommendation",
            prompt: "做一条15秒选购视频，按同一张照片比较两种笔尖。",
            shots: [
                ("still", "同尺度展示两种笔尖"),
                ("cloud", "模拟书写场景，不作为性能依据"),
                ("still", "回到两种笔尖并列的原图"),
            ],
        },
        Case {
            scene: "Knowledge",
            prompt: "做一条15秒教学视频，教新手检查折痕位置。",
            shots: [
                ("push", "靠近折痕交点"),
                ("pull", "拉远对照纸角"),
                ("still", "停在原图供自测"),
            ],
        },
        Case {
            scene: "Drama",
            prompt: "拍一条15秒剧情视频，主人公把手里的车票让给别人。",
            shots: [
                ("cloud", "右手递出车票"),
                ("push", "推近票根上的日期"),
                ("still", "定格留下的半张票根"),
            ],
        },
        Case {
            scene: "Lifestyle",
            prompt: "做一条15秒生活方式视频，清晨在窗边泡茶。",
            shots: [
                ("ambient", "窗边微光渐亮后回落"),
                ("still", "停在茶杯边缘"),
                ("cloud", "热气从杯口升起"),
            ],
        },
    ];
    runtime().block_on(async {
        for (index, case) in cases.iter().enumerate() {
            replay(&bundle, ["ofox.ai", "ofox.io"][index % 2], case).await;
        }
    });
}

fn proposal(case: &Case) -> Value {
    let mut shots = vec![];
    let mut beats = vec![];
    let mut rows = vec![];
    for (i, (method, cue)) in case.shots.iter().enumerate() {
        let purpose = ["开场", "推进", "收尾"][i];
        shots.push(json!({
            "duration":5, "photo":1, "productionHint":method,
            "purpose":purpose, "composition":cue, "camera":"正面取景"
        }));
        beats.push(json!({"startMs":i*5000,"endMs":(i+1)*5000,"purpose":purpose,"change":cue}));
        rows.push(json!({"startMs":i*5000,"endMs":(i+1)*5000,"visual":cue,"silence":true}));
    }
    json!({
        "title":case.scene, "shots":shots, "script":{"beats":beats,"rows":rows},
        "creativeBrief":{"audience":"初次观看的人","change":case.shots[2].1,
            "claim":case.shots[0].1,"mechanism":case.shots[1].1,
            "support":[{"kind":"user","text":case.prompt}]}
    })
}

async fn replay(bundle: &Path, apex: &str, case: &Case) {
    let config = tempfile::tempdir().unwrap();
    let gateway = Gateway::start();
    let env = TestEnv::new(config.path(), bundle, &[(apex, &gateway)]);
    let mut video = video_model();
    video.video.as_mut().unwrap().aspect_ratios = vec!["9:16".into()];
    *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video];
    let host = AssistantHost::new(env.clone());
    let sid = create(&host).await;
    let path = picked(config.path(), "source.png", &png_bytes());
    let image = host
        .pick_attachments(&sid, move || Ok(vec![path]))
        .await
        .unwrap()
        .remove(0);
    let draft = proposal(case);
    gateway.reply(Reply::ToolCalls(vec![(
        "plan_product_video",
        draft.clone(),
    )]));
    gateway.reply(Reply::Stream("已保存分镜".into()));
    let (_, end) = turn(
        &host,
        &env,
        request(&sid, case.prompt, json!({"attachmentIds":[image.id]})),
    )
    .await;
    let scene = case.scene;
    let first = &gateway.requests()[0];
    let tools = tool_names(first);
    assert!(tools.iter().any(|n| n == "plan_product_video"), "{scene}");
    assert!(!tools.iter().any(|n| n.starts_with("generate_")), "{scene}");
    let prompt = first.text();
    assert!(prompt.contains(&format!("### Scene {scene}")), "{scene}");
    assert_eq!(prompt.matches("### Scene ").count(), 1, "{scene}");
    assert_eq!(end.data["status"], "completed", "{scene} {:?}", end.data);
    let session = host.get_session(&sid).await.unwrap();
    let msg = session.messages.last().unwrap();
    let plan = serde_json::to_value(&msg.video_project).unwrap();
    assert_eq!(plan["script"], draft["script"], "{scene}");
    assert!(plan["production"].is_null());
    let scope = json!({"expectedOwner":owner(), "expectedGeneration":host.generation(),
        "sessionId":sid, "messageId":msg.id});
    let quote = json!({"action":"quote"});
    let mut budget = dispatch(&host, &scope, &Value::Null, quote.clone())
        .await
        .unwrap();
    assert_eq!(budget["product"]["sourcesOnly"], true, "{scene}");
    assert_eq!(
        budget["videoUsd"], "0.45",
        "hints cannot switch {scene} routes"
    );
    let mut cloud = vec![];
    for (i, (method, cue)) in case.shots.into_iter().enumerate() {
        assert_eq!(plan["shots"][i]["productionHint"], method, "{scene}");
        if method == "cloud" {
            cloud.push(cue);
            continue;
        }
        let zoom = if matches!(method, "push" | "pull") {
            135
        } else {
            100
        };
        let route = json!({"action":"route", "shotId":plan["shots"][i]["id"],
            "motion":{"kind":method,"zoom":zoom,"x":50,"y":50}});
        budget = dispatch(&host, &scope, &budget, route).await.unwrap();
    }
    assert_eq!(
        budget["videoUsd"],
        if cloud.is_empty() { "0" } else { "0.15" },
        "{scene}"
    );
    let ready = dispatch(&host, &scope, &budget, json!({"action":"preview"}))
        .await
        .unwrap();
    assert_eq!(ready["review"]["state"], "ready", "{scene}");
    assert_eq!(ready["review"]["spentUsd"], "0");
    for i in 0..3 {
        assert_eq!(ready["review"]["frames"][i]["attachmentId"], image.id);
    }
    let produce = json!({"action":"produce"});
    assert!(dispatch(&host, &scope, &budget, produce.clone())
        .await
        .is_err());
    assert!(gateway
        .requests()
        .iter()
        .all(|r| r.path == "/v1/chat/completions"));
    for _ in &cloud {
        let job = types::id();
        gateway.reply(Reply::Json(202, json!({"id":job,"status":"pending"})));
        gateway.reply(Reply::Json(
            200,
            json!({"id":job,"status":"completed",
            "usage":{"video_cost":"0.15"},"mirror_urls":[VIDEO_FIXTURE_URL]}),
        ));
        gateway.reply(Reply::Bytes("video/mp4", VIDEO_FIXTURE.to_vec()));
    }
    dispatch(&host, &scope, &ready, produce).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(65);
    let film = loop {
        let saved = dispatch(&host, &scope, &Value::Null, quote.clone())
            .await
            .unwrap();
        let film = &saved["filming"];
        if film["state"] == "completed" {
            break film.clone();
        }
        assert!(
            film["state"] != "paused" && Instant::now() < deadline,
            "{scene} {film}"
        );
        tokio::time::sleep(Duration::from_millis(150)).await;
    };
    let saved = host.get_session(&sid).await.unwrap();
    let reply = saved.messages.last().unwrap();
    let cut = &serde_json::to_value(&reply.video_project).unwrap()["timeline"];
    assert_eq!(cut["outputId"], film["outputId"]);
    assert!(reply
        .attachments
        .iter()
        .any(|f| f.id == cut["outputId"] && f.mime_type == "video/mp4" && f.size_bytes > 0));
    assert_eq!(cut["clips"].as_array().unwrap().len(), 3);
    for (i, (method, _)) in case.shots.into_iter().enumerate() {
        let clip = &cut["clips"][i];
        let job = &film["jobs"][i];
        assert_eq!(clip["frames"], 120);
        assert_eq!(clip["shotId"], plan["shots"][i]["id"]);
        assert_eq!(clip["sourceId"], job["outputId"]);
        if method == "cloud" {
            assert!(clip["photoMove"].is_null());
            assert_eq!(job["costUsd"], "0.15");
        } else {
            assert_eq!(clip["sourceId"], image.id);
            assert!(clip["photoMove"].is_object());
            assert_eq!(job["costUsd"], "0");
        }
    }
    let requests = gateway.requests();
    let posts = requests
        .iter()
        .filter(|r| r.path == "/v1/videos")
        .collect::<Vec<_>>();
    assert_eq!(posts.len(), cloud.len(), "{scene}");
    for (post, cue) in posts.iter().zip(cloud) {
        assert!(
            post.body["prompt"].as_str().unwrap().contains(cue),
            "{scene}"
        );
    }
    host.shutdown().await;
}
