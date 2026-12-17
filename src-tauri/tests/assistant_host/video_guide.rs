//! Always local. Use an isolated gateway and a previously decoded MP4 as
//! stand-in for the separately tested Blender render.
use super::video_production::budget;
use super::*;
use sha2::{Digest, Sha256};

#[test]
fn video_guide_requires_private_shot_approval_checks_actual_mode_and_never_reposts() {
    let Some(bundle) = runtime_dir() else {
        return;
    };
    runtime().block_on(guide_cases(&bundle, None));
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn video_guide_seedance_sends_enough_pixels_without_changing_the_reviewed_file() {
    let bundle = runtime_dir().unwrap();
    for (size, expected) in [
        ("324x576", "486x864"),
        ("324x432", "576x768"),
        ("540x720", "576x768"),
        ("576x768", "576x768"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("preview.mp4");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                &format!("color=s={size}:r=24:d=5"),
                "-c:v",
                "libx264",
                "-threads",
                "2"
            ])
            .arg(&path)
            .status()
            .unwrap()
            .success());
        let source = std::fs::read(path).unwrap();
        runtime().block_on(guide_cases(
            &bundle,
            Some((&source, expected, size == expected)),
        ));
    }
}

async fn guide_cases(bundle: &Path, seedance: Option<(&[u8], &str, bool)>) {
    let cases = [
        ("ofox.ai", "refuse"),
        ("ofox.io", "accept"),
        ("ofox.ai", "drop"),
        ("ofox.ai", "pixelRejection"),
        ("ofox.io", "zeroCostRejection"),
        ("ofox.io", "unsupported"),
        ("ofox.io", "refusedAfterQueue"),
    ];
    let seedance_cases = [("ofox.ai", "accept"), ("ofox.io", "accept")];
    for &(apex, result) in if seedance.is_some() {
        &seedance_cases[..]
    } else {
        &cases[..]
    } {
        let config = tempfile::tempdir().unwrap();
        let gateway = Gateway::start();
        let env = TestEnv::new(config.path(), bundle, &[(apex, &gateway)]);
        let mut video = video_model();
        if seedance.is_some() {
            video.id = "bytedance/seedance-2.0-mini".into();
        }
        let model = video.id.clone();
        let input = seedance.map_or(VIDEO_FIXTURE, |s| s.0);
        if result != "unsupported" {
            video.video.as_mut().unwrap().modes.push("v2v".into());
        }
        *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video];
        let host = AssistantHost::new(env.clone());
        let sid = create(&host).await;
        let image = host
            .pick_attachments(&sid, {
                let path = picked(config.path(), "product.png", &png_bytes());
                move || Ok(vec![path])
            })
            .await
            .unwrap()
            .remove(0);
        let shot =
            json!({"duration":5,"sellingPoint":"Light","composition":"front","camera":"Push"});
        gateway.reply(Reply::ToolCalls(vec![(
            "plan_product_video",
            with_creative_brief(json!({"title":"Perfume","shots":[shot,shot]})),
        )]));
        gateway.reply(Reply::Stream("See the storyboard.".into()));
        let (_, end) = turn(
            &host,
            &env,
            request(
                &sid,
                "Make a 10-second cinematic perfume commercial",
                json!({"attachmentIds":[image.id]}),
            ),
        )
        .await;
        assert_eq!(end.data["status"], "completed");
        let saved = host.get_session(&sid).await.unwrap();
        let mid = &saved.messages.last().unwrap().id;
        let mut req = json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
        let quote = budget(&host, &req, "quote", &Value::Null).await.unwrap();
        assert_eq!(
            quote["rows"][0]["selected"]["supportsGuide"],
            result != "unsupported"
        );
        let preview = types::id();
        let digest = format!("{:x}", Sha256::digest(input));
        let shot = &quote["rows"][0]["shotId"];
        let guide = json!({"shotId":shot,"previewId":preview,"model":model,"apex":apex,"digest":digest,"acceptUnknownCost":true});
        req["guide"] = guide;
        let store =
            cc_switch_lib::assistant::store::AssistantStore::for_owner(config.path(), &owner())
                .unwrap();
        let path = store.attachment_dir(&sid).unwrap().join(&preview);
        std::fs::write(&path, input).unwrap();
        let file:types::Attachment=serde_json::from_value(json!({
                "id":preview,"name":"take.mp4","mimeType":"video/mp4","origin":"video-input","sizeBytes":input.len(),
                "status":"ready","sourceMessageId":mid,"details":{"videoPrevis":{
                    "id":preview,"name":"take.mp4","shotId":shot,"seconds":5,"scene":{"shape":"bottle","camera":if result=="accept"{"orbit"}else{"push"}},"digest":digest
                }}
            })).unwrap();
        store
            .mutate(&sid, |record| {
                record.attachments.push(file.clone());
                record.messages.last_mut().unwrap().attachments.push(file);
                Ok(())
            })
            .unwrap();
        assert!(budget(&host, &req, "produceGuided", &quote).await.is_err());
        let ready = budget(&host, &req, "preview", &quote).await.unwrap();
        if result == "accept" {
            assert!(budget(&host, &req, "produceGuided", &ready).await.is_err());
            req["guide"]["confirmViews"] = json!(true);
        }
        if result == "unsupported" {
            assert!(budget(&host, &req, "produceGuided", &ready).await.is_err());
            assert!(!gateway.requests().iter().any(|r| r.path == "/v1/videos"));
            host.shutdown().await;
            continue;
        }
        for (param, value) in [
            ("shotId", quote["rows"][1]["shotId"].clone()),
            ("previewId", json!(image.id)),
            ("model", json!("wrong")),
            ("apex", json!("other")),
            ("digest", json!("e".repeat(64))),
            ("acceptUnknownCost", json!(false)),
        ] {
            let mut bad = req.clone();
            bad["guide"][param] = value;
            assert!(
                budget(&host, &bad, "produceGuided", &ready).await.is_err(),
                "{param}"
            );
        }
        std::fs::write(&path, vec![1; input.len()]).unwrap();
        assert!(budget(&host, &req, "produceGuided", &ready).await.is_err());
        std::fs::write(&path, input).unwrap();
        assert!(!gateway.requests().iter().any(|r| r.path == "/v1/videos"));
        let job = types::id();
        match result {
            "refusedAfterQueue" => {
                gateway.reply(Reply::Json(202, json!({"id":job,"status":"pending"})));
                gateway.reply(Reply::Json(
                    200,
                    json!({"id":job,"status":"failed","usage":{"video_cost":"0"}}),
                ));
            }
            "accept" => {
                gateway.reply(Reply::Json(202, json!({"id":job,"status":"pending"})));
                gateway.reply(Reply::Json(200,json!({"id":job,"status":"completed","usage":{"video_cost":"0.25"},"mirror_urls":[VIDEO_FIXTURE_URL]})));
                gateway.reply(Reply::Bytes("video/mp4", VIDEO_FIXTURE.to_vec()));
            }
            "refuse" => gateway.reply(Reply::Json(401, json!({"error":{"message":"refused"}}))),
            "pixelRejection" => gateway.reply(Reply::Json(
                400,
                json!({"error":{"code":"invalid_request","message":"video pixel count too low"}}),
            )),
            "zeroCostRejection" => gateway.reply(Reply::Json(
                400,
                json!({"error":{"code":"invalid_request"},"usage":{"video_cost":"0.000000"}}),
            )),
            _ => gateway.reply(Reply::Drop),
        }
        let data = budget(&host, &req, "produceGuided", &ready).await.unwrap();
        assert!(budget(&host, &req, "produceGuided", &ready).await.is_err());
        match result {
            "refusedAfterQueue" => {
                let deadline = Instant::now() + Duration::from_secs(15);
                loop {
                    let current = budget(&host, &req, "quote", &Value::Null).await.unwrap();
                    if current["filming"]["state"] != "queued" {
                        assert_eq!(current["guideRefused"], true);
                        assert!(current["filming"].is_null());
                        break;
                    }
                    assert!(Instant::now() < deadline);
                    tokio::time::sleep(Duration::from_millis(70)).await;
                }
            }
            "accept" => {
                assert_eq!(data["filming"]["jobs"][0]["guide"]["previewId"], preview);
                assert_eq!(data["filming"]["jobs"][0]["heldUsd"], "");
                let deadline = Instant::now() + Duration::from_secs(15);
                loop {
                    let current = budget(&host, &req, "quote", &Value::Null).await.unwrap();
                    if current["filming"]["state"] == "paused" {
                        assert_eq!(current["filming"]["jobs"][0]["status"], "completed");
                        assert_eq!(current["filming"]["jobs"][0]["costUsd"], "0.25");
                        break;
                    }
                    assert!(Instant::now() < deadline);
                    tokio::time::sleep(Duration::from_millis(70)).await;
                }
            }
            "refuse" | "zeroCostRejection" => {
                assert_eq!(data["guideRefused"], true);
                assert!(data["filming"].is_null());
            }
            _ => {
                assert_eq!(data["filming"]["state"], "paused");
                assert_ne!(data["guideRefused"], true);
                assert!(data["filming"]["jobs"][0]["costUsd"].is_null());
                assert!(budget(&host, &req, "produceGuided", &data).await.is_err());
            }
        }
        let calls = gateway.requests();
        let posts = calls
            .iter()
            .filter(|r| r.path == "/v1/videos")
            .collect::<Vec<_>>();
        assert_eq!(posts.len(), 1);
        let body = &posts[0].body;
        assert!(body.get("frame_images").is_none());
        let items = body["input_references"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert!(items[0]["image_url"]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert!(items[1]["video_url"]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:video/mp4;base64,"));
        assert!(!body.to_string().contains("take.mp4"));
        if result == "refuse" {
            req.as_object_mut().unwrap().remove("guide");
            // The user separately approves the image route after the refusal.
            gateway.reply(Reply::Drop);
            let direct = budget(&host, &req, "produce", &data).await.unwrap();
            assert_eq!(direct["guideRefused"], false);
            let calls = gateway.requests();
            let posts = calls
                .iter()
                .filter(|r| r.path == "/v1/videos")
                .collect::<Vec<_>>();
            assert_eq!(posts.len(), 2);
            assert!(posts[1].body.get("input_references").is_none());
            assert_eq!(
                posts[1].body["frame_images"][0]["frame_type"],
                "first_frame"
            );
        }
        assert_eq!(std::fs::read(&path).unwrap(), input);
        use base64::Engine;
        let sent = base64::engine::general_purpose::STANDARD
            .decode(
                items[1]["video_url"]["url"]
                    .as_str()
                    .unwrap()
                    .split_once(',')
                    .unwrap()
                    .1,
            )
            .unwrap();
        if let Some((_, expected, same)) = seedance {
            let submitted = config.path().join("sent.mp4");
            std::fs::write(&submitted, &sent).unwrap();
            let probe = std::process::Command::new("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-select_streams",
                    "v:0",
                    "-count_frames",
                    "-show_entries",
                    "stream=width,height,nb_read_frames,r_frame_rate",
                    "-of",
                    "csv=p=0:s=x",
                ])
                .arg(submitted)
                .output()
                .unwrap();
            assert!(probe.status.success());
            assert_eq!(
                String::from_utf8(probe.stdout).unwrap().trim(),
                format!("{expected}x24/1x120")
            );
            assert_eq!(sent == input, same);
        } else {
            assert_eq!(sent, input);
        }
        host.shutdown().await;
    }
}
