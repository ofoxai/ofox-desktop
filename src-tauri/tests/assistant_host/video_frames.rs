use super::*;

#[path = "video_frames/early.rs"]
mod early;

pub(super) async fn dispatch(
    host: &Arc<AssistantHost>,
    scope: &Value,
    previous: &Value,
    action: Value,
) -> Result<Value, String> {
    let mut body = scope.clone();
    body["version"] = previous["version"].clone();
    body.as_object_mut()
        .unwrap()
        .extend(action.as_object().unwrap().clone());
    host.video_budget(serde_json::from_value(body).unwrap())
        .await
        .map(|value| serde_json::to_value(value).unwrap())
}

#[test]
fn video_frames_replace_regenerate_and_remove_only_one_bound_frame_across_restart() {
    let Some(bundle) = runtime_dir() else { return };
    runtime().block_on(replay(&bundle));
}

async fn replay(bundle: &Path) {
    for (apex, other) in [("ofox.ai", "ofox.io"), ("ofox.io", "ofox.ai")] {
        let config = tempfile::tempdir().unwrap();
        let gateway = Gateway::start();
        let env = TestEnv::new(
            config.path(),
            bundle,
            &[(apex, &gateway), (other, &gateway)],
        );
        *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video_model()];
        let host = AssistantHost::new(env.clone());
        let sid = create(&host).await;
        let shot =
            json!({"duration":5,"sellingPoint":"glass","composition":"front","camera":"hold"});
        gateway.reply(Reply::ToolCalls(vec![(
            "plan_product_video",
            with_creative_brief(json!({"title":"Bottle","shots":[shot,shot]})),
        )]));
        gateway.reply(Reply::Stream("Storyboard saved.".into()));
        let (_, end) = turn(
            &host,
            &env,
            request(&sid, "Create a 10 second bottle ad", json!({})),
        )
        .await;
        assert_eq!(end.data["status"], "completed");
        let detail = host.get_session(&sid).await.unwrap();
        let mid = &detail.messages.last().unwrap().id;
        let mut scope = json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
        let quoted = dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
            .await
            .unwrap();
        let shot = &quoted["rows"][0]["shotId"];
        let edit = |edge: &str, source: Value| json!({"action":"frame","edit":{"shotId":shot,"edge":edge,"source":source}});
        let remove = edit("end", json!({"action":"remove"}));
        assert!(dispatch(&host, &scope, &quoted, remove.clone())
            .await
            .is_err());
        for _ in 0..2 {
            gateway.reply(Reply::Json(200, json!({"data":[{"b64_json":PNG_1X1}]})));
        }
        let ready = dispatch(&host, &scope, &quoted, json!({"action":"preview"}))
            .await
            .unwrap();
        let first = &ready["review"]["frames"][0];
        let untouched = &ready["review"]["frames"][1];
        let mut pick = scope.clone();
        pick["action"] = json!("importImage");
        let path = picked(config.path(), "replacement.png", &png_bytes());
        let library = host
            .video_cut(serde_json::from_value(pick).unwrap(), move || {
                Ok(Some(path))
            })
            .await
            .unwrap()
            .unwrap();
        let image = &library.images[0].id;
        let read = |generation: u64| {
            tauri::http::Request::builder()
                .uri(format!(
                    "assistant-media://localhost/{sid}/{image}?owner={}&generation={generation}",
                    owner()
                ))
                .body(vec![])
                .unwrap()
        };
        assert_eq!(
            host.media_response(read(host.generation())).await.status(),
            404
        );
        let replace = edit("end", json!({"action":"replace","attachmentId":image}));
        let invalid = edit(
            "start",
            json!({"action":"replace","attachmentId":types::id()}),
        );
        assert!(dispatch(&host, &scope, &ready, invalid).await.is_err());
        let replaced = dispatch(&host, &scope, &ready, replace.clone())
            .await
            .unwrap();
        let same_start = edit("start", json!({"action":"replace","attachmentId":image}));
        assert_eq!(
            dispatch(&host, &scope, &replaced, same_start.clone())
                .await
                .unwrap_err(),
            "assistant_video_frame_duplicate"
        );
        assert_ne!(replaced["version"], ready["version"]);
        assert_eq!(replaced["review"]["frames"][0]["endId"], *image);
        assert_eq!(
            &replaced["review"]["frames"][0]["attachmentId"],
            &first["attachmentId"]
        );
        assert_eq!(&replaced["review"]["frames"][1], untouched);
        assert_eq!(
            host.media_response(read(host.generation())).await.status(),
            200
        );
        assert!(dispatch(&host, &scope, &ready, replace.clone())
            .await
            .is_err());
        assert!(dispatch(&host, &scope, &ready, json!({"action":"produce"}))
            .await
            .is_err());
        host.shutdown().await;
        env.state.lock().unwrap().identity.as_mut().unwrap().apex = other.into();
        let wrong = AssistantHost::new(env.clone());
        assert_eq!(
            wrong
                .media_response(read(wrong.generation()))
                .await
                .status(),
            404
        );
        wrong.shutdown().await;
        env.state.lock().unwrap().identity.as_mut().unwrap().apex = apex.into();
        let host = AssistantHost::new(env.clone());
        scope["expectedGeneration"] = json!(host.generation());
        assert_eq!(
            dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
                .await
                .unwrap(),
            replaced
        );
        let quote = |version: &Value| {
            let mut q = scope.clone();
            q["version"] = version["version"].clone();
            q["edge"] = json!("start");
            q["shotId"] = shot.clone();
            host.video_frame_quote(serde_json::from_value(q).unwrap())
        };
        let offer = serde_json::to_value(quote(&replaced).await.unwrap()).unwrap();
        assert_eq!(offer["costUsd"], "0.02");
        assert_eq!(offer["overLimit"], false);
        let mut bad = offer.clone();
        bad["costUsd"] = json!("0");
        let generate = |offer: Value| edit("start", json!({"action":"generate","offer":offer}));
        assert!(dispatch(&host, &scope, &replaced, generate(bad))
            .await
            .is_err());
        let forged = edit("end", json!({"action":"generate","offer":offer}));
        assert!(dispatch(&host, &scope, &replaced, forged).await.is_err());
        gateway.reply(Reply::Json(200, json!({"data":[{"b64_json":PNG_1X1}]})));
        let paid = generate(offer);
        let (a, b) = tokio::join!(
            dispatch(&host, &scope, &replaced, paid.clone()),
            dispatch(&host, &scope, &replaced, paid)
        );
        assert_ne!(a.is_ok(), b.is_ok(), "{a:?} {b:?}");
        let result = a.or(b).unwrap();
        assert_eq!(result["review"]["state"], "ready");
        assert_eq!(result["review"]["spentUsd"], "0.06");
        assert_eq!(&result["review"]["frames"][1], untouched);
        assert_ne!(
            result["review"]["frames"][0]["attachmentId"],
            first["attachmentId"]
        );
        assert_eq!(result["review"]["frames"][0]["endId"], *image);
        let removed = dispatch(&host, &scope, &result, remove).await.unwrap();
        assert!(removed["review"]["frames"][0]["endId"].is_null());
        assert_eq!(
            host.media_response(read(host.generation())).await.status(),
            404
        );
        let local = dispatch(&host, &scope, &removed, same_start).await.unwrap();
        assert_eq!(
            dispatch(&host, &scope, &local, replace).await.unwrap_err(),
            "assistant_video_frame_duplicate"
        );
        let low = dispatch(
            &host,
            &scope,
            &local,
            json!({"action":"limit","limitUsd":"0.01"}),
        )
        .await
        .unwrap();
        let offer = serde_json::to_value(quote(&low).await.unwrap()).unwrap();
        assert_eq!(offer["overLimit"], true);
        assert!(dispatch(&host, &scope, &low, generate(offer))
            .await
            .is_err());
        assert_eq!(
            gateway
                .requests()
                .iter()
                .filter(|r| r.path == "/v1/images/generations")
                .count(),
            3
        );
        assert!(!gateway.requests().iter().any(|r| r.path == "/v1/videos"));
        assert_no_secret_on_disk(config.path(), &[KEY, NEW_KEY]);
        host.shutdown().await;
    }
}
