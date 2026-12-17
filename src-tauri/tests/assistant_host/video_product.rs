use super::video_frames::dispatch;
use super::*;

#[test]
fn video_product_matches_photos_per_shot_and_pins_confirmed_evidence() {
    let Some(bundle) = runtime_dir() else {
        return;
    };
    runtime().block_on(replay(&bundle));
}

async fn replay(bundle: &Path) {
    for apex in ["ofox.ai", "ofox.io"] {
        let config = tempfile::tempdir().unwrap();
        let gateway = Gateway::start();
        let env = TestEnv::new(config.path(), bundle, &[(apex, &gateway)]);
        let mut second = video_model();
        second.id = "test/video-b".into();
        *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video_model(), second];
        let host = AssistantHost::new(env.clone());
        let sid = create(&host).await;
        let photos = host
            .pick_attachments(&sid, {
                let p1 = picked(config.path(), "front.png", &png_bytes());
                let p2 = picked(config.path(), "pack.png", &png_bytes());
                move || Ok(vec![p1, p2])
            })
            .await
            .unwrap();
        let ids = json!([photos[0].id, photos[1].id]);
        let draft = json!({"title":"Perfume","product":{"material":"glass","logo":"ONDE"},"shots":[
            {"duration":5,"photo":2,"sellingPoint":"Box","composition":"front","camera":"hold"},
            {"duration":5,"photo":1,"sellingPoint":"Bottle","composition":"reveal the back label","camera":"rotate 360 degrees"}
        ]});
        gateway.reply(Reply::ToolCalls(vec![(
            "plan_product_video",
            with_creative_brief(draft),
        )]));
        gateway.reply(Reply::Stream("Storyboard saved".into()));
        let (_, end) = turn(
            &host,
            &env,
            request(
                &sid,
                "Create a 10-second perfume ad",
                json!({"attachmentIds":ids}),
            ),
        )
        .await;
        assert_eq!(end.data["status"], "completed", "{:?}", end.data);
        let detail = host.get_session(&sid).await.unwrap();
        let mid = &detail.messages.last().unwrap().id;
        let mut scope = json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
        let quoted = dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
            .await
            .unwrap();
        let p = &quoted["product"];
        assert_eq!(p["photos"], ids);
        assert_eq!(p["views"][0]["imageId"], photos[1].id);
        assert_eq!(p["views"][1]["frontOnly"], true);
        assert_eq!(p["verified"], false);
        let read = |version: &str| {
            tauri::http::Request::builder().uri(format!("assistant-media://localhost/{sid}/{}/product/{mid}/{version}?owner={}&generation={}",photos[0].id,owner(),host.generation())).body(vec![]).unwrap()
        };
        assert_eq!(
            host.media_response(read(quoted["version"].as_str().unwrap()))
                .await
                .status(),
            200
        );
        assert_eq!(host.media_response(read("other")).await.status(), 404);
        let preview = json!({"action":"preview"});
        assert!(dispatch(&host, &scope, &quoted, preview.clone())
            .await
            .is_err());
        let checked = json!({"action":"product","facts":{"material":"frosted glass","color":"blue","logo":"ONDE"},"views":p["views"]});
        let mut forged = checked.clone();
        forged["views"][0]["imageId"] = json!(types::id());
        assert!(dispatch(&host, &scope, &quoted, forged).await.is_err());
        let mut hidden = checked.clone();
        hidden["views"][1]["frontOnly"] = json!(false);
        assert!(dispatch(&host, &scope, &quoted, hidden).await.is_err());
        let verified = dispatch(&host, &scope, &quoted, checked.clone())
            .await
            .unwrap();
        assert_eq!(verified["product"]["verified"], true);
        assert_ne!(verified["version"], quoted["version"]);
        assert!(dispatch(&host, &scope, &quoted, preview.clone())
            .await
            .is_err());
        let model = if verified["rows"][0]["selected"]["model"] == "test/video" {
            "test/video-b"
        } else {
            "test/video"
        };
        let switched = dispatch(
            &host,
            &scope,
            &verified,
            json!({"action":"switch","model":model,"shotId":verified["rows"][0]["shotId"]}),
        )
        .await
        .unwrap();
        assert_eq!(switched["product"], verified["product"]);
        assert_eq!(switched["rows"][0]["selected"]["model"], model);
        *env.video_price.lock().unwrap() = "0.031".into();
        let changed = dispatch(&host, &scope, &switched, preview.clone())
            .await
            .unwrap();
        assert_eq!(changed["product"], verified["product"]);
        assert!(changed["review"].is_null());
        assert_eq!(changed["priceChange"]["deltaUsd"], "0.01");
        let refreshed = dispatch(&host, &scope, &changed, json!({"action":"refresh"}))
            .await
            .unwrap();
        assert_eq!(refreshed["product"], verified["product"]);
        let generated = dispatch(
            &host,
            &scope,
            &refreshed,
            json!({"action":"frameMode","generate":true}),
        )
        .await
        .unwrap();
        assert_eq!(generated["product"], verified["product"]);
        let local = dispatch(
            &host,
            &scope,
            &generated,
            json!({"action":"frameMode","generate":false}),
        )
        .await
        .unwrap();
        let ready = dispatch(&host, &scope, &local, preview).await.unwrap();
        assert_eq!(ready["review"]["frames"][0]["attachmentId"], photos[1].id);
        assert_eq!(ready["review"]["frames"][1]["attachmentId"], photos[0].id);
        assert!(dispatch(&host, &scope, &ready, checked).await.is_err());
        assert!(gateway
            .requests()
            .iter()
            .all(|r| r.path == "/v1/chat/completions"));
        host.shutdown().await;
        let host = AssistantHost::new(env.clone());
        scope["expectedGeneration"] = json!(host.generation());
        let restored = dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
            .await
            .unwrap();
        assert_eq!(restored["product"], verified["product"]);
        assert_eq!(restored["review"], ready["review"]);
        let mut ask = scope.clone();
        ask["version"] = restored["version"].clone();
        ask["shotId"] = restored["rows"][1]["shotId"].clone();
        ask["edge"] = json!("end");
        let offer = host
            .video_frame_quote(serde_json::from_value(ask).unwrap())
            .await
            .unwrap();
        gateway.reply(Reply::Json(200, json!({"data":[{"b64_json":PNG_1X1}]})));
        let regenerated=dispatch(&host,&scope,&restored,json!({"action":"frame","edit":{"shotId":restored["rows"][1]["shotId"],"edge":"end","source":{"action":"generate","offer":offer}}})).await.unwrap();
        assert_eq!(regenerated["product"], verified["product"]);
        assert_eq!(
            gateway
                .requests()
                .iter()
                .filter(|r| r.path == "/v1/images/edits")
                .count(),
            1
        );
        let detail = host.get_session(&sid).await.unwrap();
        let generated = detail.messages.last().unwrap().generations.last().unwrap();
        assert_eq!(generated.input_ids, vec![photos[0].id.clone()]);
        let sent = generated.prompt.as_deref().unwrap();
        assert!(sent.contains("frosted glass") && sent.contains("ONDE"));
        assert!(!sent.contains("reveal the back label"));
        assert_no_secret_on_disk(config.path(), &[KEY, NEW_KEY]);
        host.shutdown().await;
    }
}

// A pre-creative-brief project is read directly from a sandbox, never
// migrated through the current model tool or rebuilt from its prose.
#[test]
fn video_product_legacy_storyboard_keeps_its_sources_and_quote_without_backfill() {
    use cc_switch_lib::assistant::store::AssistantStore;
    let bundle = runtime_dir().expect("prepare the assistant runtime");
    runtime().block_on(async {
        for apex in ["ofox.ai", "ofox.io"] {
            let config = tempfile::tempdir().unwrap();
            let gateway = Gateway::start();
            let env = TestEnv::new(config.path(), &bundle, &[(apex,&gateway)]);
            *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video_model()];
            let host = AssistantHost::new(env.clone());
            let sid = create(&host).await;
            let photos = host.pick_attachments(&sid, {
                let front = picked(config.path(),"front.png",&png_bytes());
                let box_image = picked(config.path(),"pack.png",&png_bytes());
                move || Ok(vec![front,box_image])
            }).await.unwrap();
            let mid = types::id();
            let sources=json!([photos[0].id,photos[1].id]);
            let old_shots=json!([
                {"id":types::id(),"duration":5,"photo":2,"sellingPoint":"Box","composition":"Front","camera":"Hold"},
                {"id":types::id(),"duration":5,"photo":1,"sellingPoint":"Glass","composition":"Back label","camera":"Rotate 360 degrees"}
            ]);
            AssistantStore::for_owner(config.path(),&owner()).unwrap().mutate(&sid,|record|{
                let message: Message=serde_json::from_value(json!({
                    "id":mid,"role":"assistant","content":"Original","createdAt":100,
                    "status":"completed","attachments":photos,
                    "videoProject":{"title":"Old bottle","apex":apex,"inputIds":sources,
                    "shots":old_shots,"product":{"material":"glass","logo":"ONDE"}}
                })).unwrap();
                record.messages.push(message);
                Ok(())
            }).unwrap();
            host.shutdown().await;
            let host=AssistantHost::new(env.clone());
            let scope=json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
            let quote=dispatch(&host,&scope,&Value::Null,json!({"action":"quote"})).await.unwrap();
            let product=&quote["product"];
            assert_eq!(product["photos"],sources);
            assert_eq!(product["views"][0]["imageId"],photos[1].id);
            assert_eq!(product["views"][1]["imageId"],photos[0].id);
            assert_eq!(product["views"][1]["frontOnly"],true);
            assert_eq!(quote["rows"].as_array().unwrap().len(),2);
            assert_eq!(quote["complete"],true);
            assert_eq!(quote["previewUsd"],"0");
            assert_eq!(quote["videoUsd"],"0.3");
            for (i,row) in quote["rows"].as_array().unwrap().iter().enumerate() {
                assert_eq!(row["shotId"],old_shots[i]["id"]);
                assert_eq!(row["selected"]["model"],"test/video");
                assert_eq!(row["selected"]["costUsd"],"0.15");
            }
            let verified=dispatch(&host,&scope,&quote,json!({
                "action":"product","facts":{"material":"glass","logo":"ONDE"},"views":product["views"]
            })).await.unwrap();
            assert_eq!(verified["product"]["verified"],true);
            host.shutdown().await;
            let reopened=AssistantHost::new(env.clone());
            let detail=reopened.get_session(&sid).await.unwrap();
            let plan=serde_json::to_value(detail.messages.last().unwrap().video_project.as_ref().unwrap()).unwrap();
            assert_eq!(plan["inputIds"],sources);
            assert_eq!(plan["production"]["videoUsd"],quote["videoUsd"]);
            assert_eq!(plan["production"]["rows"],quote["rows"]);
            assert_eq!(plan["shots"],old_shots);
            assert!(plan.get("creativeBrief").is_none() && plan.get("script").is_none());
            assert_eq!(plan["production"]["product"]["verified"],true);
            assert!(gateway.requests().is_empty());
            reopened.shutdown().await;
        }
    });
}
