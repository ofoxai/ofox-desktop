//! Authored tool responses and loopback media verify the instructions sent
//! per shot. The fixture pixels cannot establish visual consistency.
use super::super::video_frames::dispatch;
use super::*;

struct Case {
    prompt: &'static str,
    style: &'static str,
    skills: &'static [&'static str],
    look: &'static str,
    name: &'static str,
    appearance: &'static str,
    shots: &'static [usize],
}

const ANIME: Case = Case {
    prompt: "做一条日系动漫风格的香水品牌宣传片，女主角贯穿三个镜头，时长15秒",
    style: "anime",
    skills: &["identity", "camera", "productFidelity"],
    look: "青灰水彩背景与琥珀色轮廓光",
    name: "澄夏",
    appearance: "靛蓝齐耳短发和月牙形银发夹",
    shots: &[1, 2, 3],
};

#[test]
fn video_director_visual_legacy_project_does_not_gain_a_cast_on_restore() {
    let shot = json!({"id":"bottle","duration":5,"sellingPoint":"Glass",
        "composition":"Front","camera":"Still"});
    let saved: Message = serde_json::from_value(json!({
        "id":types::id(),"role":"assistant","status":"completed","createdAt":101,
        "content":"分镜","videoProject":{"apex":"ofox.ai","title":"香水","shots":[shot]}
    }))
    .unwrap();
    let restored = serde_json::to_value(saved.video_project).unwrap();
    assert_eq!(restored["shots"][0], shot);
    assert!(restored.get("visualDirection").is_none());
}

#[test]
fn video_director_visual_anime_brand_keeps_identity_across_all_keyframes() {
    runtime().block_on(replay("ofox.ai", &ANIME, false));
}

#[test]
fn video_director_visual_portrait_excludes_the_character_from_the_insert() {
    let portrait = Case {
        prompt:
            "做一条15秒真人实拍风格的香水品牌宣传片，女主角只在第一和第三镜头出场，中间只拍瓶身。",
        style: "liveAction",
        skills: &["portrait"],
        look: "暖白胶片质感与自然窗光",
        name: "禾音",
        appearance: "深棕色卷发和墨绿丝巾",
        shots: &[1, 3],
    };
    runtime().block_on(replay("ofox.io", &portrait, false));
}

#[test]
#[ignore = "requires FFmpeg and FFprobe for the synthetic local cut"]
fn video_director_visual_anime_brand_carries_the_reviewed_cast_into_video_requests() {
    runtime().block_on(replay("ofox.ai", &ANIME, true));
}

fn check_prompts(gateway: &Gateway, path: &str, case: &Case) {
    let requests = gateway.requests();
    let posts: Vec<_> = requests.iter().filter(|r| r.path == path).collect();
    assert_eq!(posts.len(), 3, "{path}");
    for (index, post) in posts.iter().enumerate() {
        let shot = index + 1;
        let prompt = post.body["prompt"].as_str().unwrap();
        assert!(prompt.contains(case.look), "{path} shot {shot}: {prompt}");
        for anchor in [case.name, case.appearance] {
            assert_eq!(
                prompt.contains(anchor),
                case.shots.contains(&shot),
                "{path} shot {shot}: {prompt}"
            );
        }
    }
}

async fn replay(apex: &str, case: &Case, produce: bool) {
    let bundle = runtime_dir().expect("prepare the bundled assistant for visual direction");
    let config = tempfile::tempdir().unwrap();
    let gateway = Gateway::start();
    let env = TestEnv::new(config.path(), &bundle, &[(apex, &gateway)]);
    let mut video = video_model();
    video.video.as_mut().unwrap().aspect_ratios = vec!["9:16".into()];
    *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video];
    let host = AssistantHost::new(env.clone());
    let sid = create(&host).await;
    // Only the character sheet contains the name and appearance. A prompt
    // built solely from the shot text cannot accidentally satisfy the test.
    let shots: Vec<_> = ["窗前举瓶", "瓶身光影", "放下香水瓶"]
        .iter()
        .map(
            |cue| json!({"duration":5,"sellingPoint":"瓶身轮廓","composition":cue,"camera":"固定"}),
        )
        .collect();
    let design = json!({"look":case.look,"characters":[{
        "name":case.name,"appearance":case.appearance,"shots":case.shots
    }]});
    let draft = with_creative_brief(json!({
        "title":"窗边的香水", "shots":shots, "visualDesign":design
    }));
    gateway.reply(Reply::ToolCalls(vec![("plan_product_video", draft)]));
    gateway.reply(Reply::Stream("已保存分镜".into()));
    let (_, end) = turn(&host, &env, request(&sid, case.prompt, json!({}))).await;
    assert_eq!(end.data["status"], "completed", "{:?}", end.data);
    let first = &gateway.requests()[0];
    assert!(first.text().contains("### Scene Brand"));
    assert!(!tool_names(first).iter().any(|n| n.starts_with("generate_")));
    host.shutdown().await;

    let host = AssistantHost::new(env.clone());
    let session = host.get_session(&sid).await.unwrap();
    let msg = session.messages.last().unwrap();
    let plan = serde_json::to_value(&msg.video_project).unwrap();
    let direction = &plan["visualDirection"];
    assert_eq!(direction["look"], design["look"]);
    assert_eq!(direction["characters"], design["characters"]);
    assert_eq!(direction["styles"], json!([case.style]));
    for skill in case.skills {
        assert!(
            direction["skills"]
                .as_array()
                .unwrap()
                .contains(&json!(skill)),
            "{skill}"
        );
    }
    assert!(plan["production"].is_null());
    let scope = json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),
        "sessionId":sid,"messageId":msg.id});
    let quote = json!({"action":"quote"});
    let budget = dispatch(&host, &scope, &Value::Null, quote.clone())
        .await
        .unwrap();
    assert_eq!(budget["previewUsd"], "0.06");
    let start = json!({"action":"produce"});
    assert!(dispatch(&host, &scope, &budget, start.clone())
        .await
        .is_err());
    assert!(gateway
        .requests()
        .iter()
        .all(|r| r.path == "/v1/chat/completions"));
    for _ in 0..3 {
        gateway.reply(Reply::Json(200, json!({"data":[{"b64_json":PNG_1X1}]})));
    }
    let ready = dispatch(&host, &scope, &budget, json!({"action":"preview"}))
        .await
        .unwrap();
    assert_eq!(ready["review"]["state"], "ready");
    check_prompts(&gateway, "/v1/images/generations", case);
    assert!(dispatch(&host, &scope, &budget, start.clone())
        .await
        .is_err());
    assert!(!gateway.requests().iter().any(|r| r.path == "/v1/videos"));
    if produce {
        for _ in 0..3 {
            let job = types::id();
            gateway.reply(Reply::Json(202, json!({"id":job,"status":"pending"})));
            gateway.reply(Reply::Json(
                200,
                json!({"id":job,"status":"completed",
                "usage":{"video_cost":"0.15"},"mirror_urls":[VIDEO_FIXTURE_URL]}),
            ));
            gateway.reply(Reply::Bytes("video/mp4", VIDEO_FIXTURE.to_vec()));
        }
        dispatch(&host, &scope, &ready, start).await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let saved = dispatch(&host, &scope, &Value::Null, quote.clone())
                .await
                .unwrap();
            let film = &saved["filming"];
            if film["state"] == "completed" {
                break;
            }
            assert!(
                film["state"] != "paused" && Instant::now() < deadline,
                "{film}"
            );
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        check_prompts(&gateway, "/v1/videos", case);
    }
    host.shutdown().await;
}
