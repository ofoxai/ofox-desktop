use super::*;

pub(super) async fn budget(
    host: &Arc<AssistantHost>,
    req: &Value,
    action: &str,
    prior: &Value,
) -> Result<Value, String> {
    let mut req = req.clone();
    req["action"] = json!(action);
    req["version"] = prior["version"].clone();
    let request = serde_json::from_value(req).map_err(|e| e.to_string())?;
    host.video_budget(request)
        .await
        .map(|b| serde_json::to_value(b).unwrap())
}

#[test]
fn video_preview_requires_an_explicit_current_approval_and_stops_before_video() {
    let Some(bundle) = runtime_dir() else { return };
    runtime().block_on(async{
        for apex in ["ofox.ai","ofox.io"]{
            let config=tempfile::tempdir().unwrap();
            let gateway=Gateway::start();
            let env=TestEnv::new(config.path(), &bundle,&[(apex,&gateway)]);
            *env.catalog.lock().unwrap()=vec![vision_model(),image_model(),video_model()];
            let host=AssistantHost::new(env.clone());
            let sid=create(&host).await;
            let shot=json!({"duration":5,"sellingPoint":"Light","composition":"front","camera":"Pan"});
            gateway.reply(Reply::ToolCalls(vec![("plan_product_video",with_creative_brief(json!({"title":"Perfume","shots":[shot,shot]})))]));
            gateway.reply(Reply::Stream("See your storyboard.".into()));
            let (_,end)=turn(&host,&env,request(&sid,"Make a 10-second cinematic perfume commercial",json!({}))).await;
            assert_eq!(end.data["status"],"completed","{:?}",end.data);
            let saved=host.get_session(&sid).await.unwrap();
            let mid=&saved.messages.last().unwrap().id;
            let mut req=json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
            let quote=budget(&host,&req,"quote",&Value::Null).await.unwrap();
            assert_eq!(quote["previewUsd"],"0.04");
            let declined=budget(&host,&req,"declinePreview",&quote).await.unwrap();
            assert!(budget(&host,&req,"preview",&quote).await.is_err());
            req["limitUsd"]=json!("0.01");
            let low=budget(&host,&req,"limit",&declined).await.unwrap();
            assert!(budget(&host,&req,"preview",&low).await.is_err());
            assert!(gateway.requests().iter().all(|r|r.path=="/v1/chat/completions"));
            req["limitUsd"]=json!("1");
            let paid=budget(&host,&req,"limit",&low).await.unwrap();
            for _ in 0..2 {gateway.reply(Reply::Json(200,json!({"data":[{"b64_json":PNG_1X1}]})));}
            let (one,two)=tokio::join!(budget(&host,&req,"preview",&paid),budget(&host,&req,"preview",&paid));
            assert_ne!(one.is_ok(),two.is_ok(),"{one:?}, {two:?}");
            let ready=one.or(two).unwrap();
            assert_eq!(ready["review"]["state"],"ready");
            assert_eq!(ready["review"]["spentUsd"],"0.04");
            assert_eq!(ready["review"]["frames"].as_array().unwrap().len(),2);
            assert_eq!(gateway.requests().iter().filter(|r|r.path=="/v1/images/generations").count(),2);
            assert!(gateway.requests().iter().all(|r|r.path!="/v1/videos"));
            assert!(budget(&host,&req,"preview",&ready).await.is_err());
            assert_eq!(budget(&host,&req,"quote",&Value::Null).await.unwrap(),ready);
            let declined=budget(&host,&req,"declineVideo",&ready).await.unwrap();
            assert!(budget(&host,&req,"produce",&ready).await.is_err());
            let store=cc_switch_lib::assistant::store::AssistantStore::for_owner(config.path(),&owner()).unwrap();
            let later=store.attachment_dir(&sid).unwrap().join(ready["review"]["frames"][1]["attachmentId"].as_str().unwrap());
            let missing=config.path().join("unavailable.png");
            std::fs::rename(&later,&missing).unwrap();
            assert!(budget(&host,&req,"produce",&declined).await.is_err());
            std::fs::rename(&missing,&later).unwrap();
            assert!(!gateway.requests().iter().any(|r|r.path=="/v1/videos"));
            let job=types::id();
            gateway.reply(Reply::Json(202,json!({"id":job,"status":"pending"})));
            gateway.reply(Reply::Json(200,json!({"id":job,"status":"in_progress"})));
            let (one,two)=tokio::join!(budget(&host,&req,"produce",&declined),budget(&host,&req,"produce",&declined));
            assert_ne!(one.is_ok(),two.is_ok(),"{one:?}, {two:?}");
            let film=one.or(two).unwrap();
            assert_eq!(film["filming"]["jobs"][0]["status"],"queued");
            assert_eq!(film["filming"]["jobs"][0]["heldUsd"],"0.15");
            assert!(budget(&host,&req,"produce",&film).await.is_err());
            let calls=gateway.requests();
            let submitted:Vec<_>=calls.iter().filter(|r|r.path=="/v1/videos").collect();
            assert_eq!(submitted.len(),1);
            assert_eq!(submitted[0].body["frame_images"][0]["frame_type"],"first_frame");
            assert_eq!(submitted[0].body["model"],"test/video");
            host.shutdown().await;
        }
    });
}

#[test]
fn video_preview_scopes_local_photos_and_stops_on_an_ambiguous_image() {
    let Some(bundle) = runtime_dir() else { return };
    runtime().block_on(async {
        for apex in ["ofox.ai","ofox.io"] {
            for edit in [false,true] {
                let config=tempfile::tempdir().unwrap();
                let gateway=Gateway::start();
                let env=TestEnv::new(config.path(), &bundle,&[(apex,&gateway)]);
                *env.catalog.lock().unwrap()=vec![vision_model(),image_model(),video_model()];
                let host=AssistantHost::new(env.clone());
                let sid=create(&host).await;
                let image=host.pick_attachments(&sid,{
                    let path=picked(config.path(),"product.png",&png_bytes());
                    move||Ok(vec![path])
                }).await.unwrap().remove(0);
                let shot=json!({"duration":5,"sellingPoint":"Light","composition":"front","camera":"Pan"});
                gateway.reply(Reply::ToolCalls(vec![("plan_product_video",with_creative_brief(json!({"title":"Perfume","shots":[shot,shot]})))]));
                gateway.reply(Reply::Stream("See your storyboard.".into()));
                let (_,end)=turn(&host,&env,request(&sid,"Make a 10-second cinematic perfume commercial",json!({"attachmentIds":[image.id]}))).await;
                assert_eq!(end.data["status"],"completed");
                let saved=host.get_session(&sid).await.unwrap();
                let mid=&saved.messages.last().unwrap().id;
                let req=json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid,"generate":true});
                let mut quote=budget(&host,&req,"quote",&Value::Null).await.unwrap();
                assert_eq!(quote["previewUsd"],"0");
                let photo=|generation:u64|tauri::http::Request::builder().uri(format!("assistant-media://localhost/{sid}/{}?owner={}&generation={generation}",image.id,owner())).body(vec![]).unwrap();
                assert_eq!(host.media_response(photo(host.generation())).await.status(),404);
                if edit {
                    quote=budget(&host,&req,"frameMode",&quote).await.unwrap();
                    assert_eq!(quote["previewUsd"],"0.04");
                    gateway.reply(Reply::Drop);
                }
                let after=budget(&host,&req,"preview",&quote).await.unwrap();
                if edit {
                    assert_eq!(after["review"]["state"],"paused");
                    assert!(budget(&host,&req,"preview",&after).await.is_err());
                    assert_eq!(gateway.requests().iter().filter(|r|r.path=="/v1/images/edits").count(),1);
                } else {
                    assert_eq!(after["review"]["state"],"ready");
                    assert_eq!(host.media_response(photo(host.generation()+1)).await.status(),403);
                    assert_eq!(host.media_response(photo(host.generation())).await.status(),200);
                    assert!(gateway.requests().iter().all(|r|r.path=="/v1/chat/completions"));
                    *env.video_price.lock().unwrap()="0.10".into();
                    let changed=budget(&host,&req,"produce",&after).await.unwrap();
                    assert_eq!(changed["priceChange"]["deltaUsd"],"0.7");
                    assert!(changed["filming"].is_null());
                    *env.video_price.lock().unwrap()="unknown".into();
                    let unpriced=budget(&host,&req,"refresh",&changed).await.unwrap();
                    assert_eq!(unpriced["complete"],false);
                    assert!(budget(&host,&req,"produce",&unpriced).await.is_err());
                    assert!(!gateway.requests().iter().any(|r|r.path=="/v1/videos"));
                    gateway.reply(Reply::Json(401,json!({"error":{"message":"refused"}})));
                    let paused=budget(&host,&req,"produceOnce",&unpriced).await.unwrap();
                    assert_eq!(paused["filming"]["state"],"paused");
                    assert!(budget(&host,&req,"produceOnce",&unpriced).await.is_err());
                    assert_eq!(gateway.requests().iter().filter(|r|r.path=="/v1/videos").count(),1);
                }
                host.shutdown().await;
            }
        }
    });
}

#[test]
#[ignore = "local FFmpeg and FFprobe, isolated gateway with six synthetic MP4 responses"]
fn video_automatic_creates_a_thirty_second_vertical_cut_on_both_regions() {
    let bundle = runtime_dir().unwrap();
    runtime().block_on(async {
        for apex in ["ofox.ai","ofox.io"] {
            let config=tempfile::tempdir().unwrap();
            let gateway=Gateway::start();
            let env=TestEnv::new(config.path(),&bundle,&[(apex,&gateway)]);
            let mut video=video_model();
            video.video.as_mut().unwrap().aspect_ratios=vec!["9:16".into()];
            *env.catalog.lock().unwrap()=vec![vision_model(),image_model(),video];
            let host=AssistantHost::new(env.clone());
            let sid=create(&host).await;
            let image=host.pick_attachments(&sid,{
                let path=picked(config.path(),"product.png",&png_bytes());
                move||Ok(vec![path])
            }).await.unwrap().remove(0);
            let shots=(0..6).map(|i|json!({"duration":5,"sellingPoint":"Glass","composition":format!("Frame {i}"),"camera":"Push in"})).collect::<Vec<_>>();
            gateway.reply(Reply::ToolCalls(vec![("plan_product_video",with_creative_brief(json!({"title":"Perfume","shots":shots})))]));
            gateway.reply(Reply::Stream("See your storyboard.".into()));
            let (_,end)=turn(&host,&env,request(&sid,"Make a 30-second cinematic perfume commercial",json!({"attachmentIds":[image.id]}))).await;
            assert_eq!(end.data["status"],"completed");
            let saved=host.get_session(&sid).await.unwrap();
            let mid=&saved.messages.last().unwrap().id;
            let req=json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
            let quote=budget(&host,&req,"quote",&Value::Null).await.unwrap();
            let ready=budget(&host,&req,"preview",&quote).await.unwrap();
            for _ in 0..6 {
                let job=types::id();
                gateway.reply(Reply::Json(202,json!({"id":job,"status":"pending"})));
                gateway.reply(Reply::Json(200,json!({"id":job,"status":"completed","usage":{"video_cost":"0.15"},"mirror_urls":[VIDEO_FIXTURE_URL]})));
                gateway.reply(Reply::Bytes("video/mp4",VIDEO_FIXTURE.to_vec()));
            }
            budget(&host,&req,"produce",&ready).await.unwrap();
            if apex=="ofox.io" {
                let assembling=await_film(&host,&req,|f| f["state"]=="assembling").await;
                let stopped=budget(&host,&req,"pause",&assembling).await.unwrap();
                assert_eq!(stopped["filming"]["state"],"paused");
                assert!(budget(&host,&req,"resume",&assembling).await.is_err());
                tokio::time::sleep(Duration::from_millis(300)).await;
                budget(&host,&req,"resume",&stopped).await.unwrap();
            }
            let deadline=Instant::now()+Duration::from_secs(50);
            let result=loop {
                let q=budget(&host,&req,"quote",&Value::Null).await.unwrap();
                let film=&q["filming"];
                if film["state"]=="completed"{break film.clone()}
                assert!(film["state"]!="paused" && Instant::now()<deadline,"{film}");
                tokio::time::sleep(Duration::from_millis(150)).await;
            };
            let calls=gateway.requests();
            assert_eq!(calls.iter().filter(|r|r.path=="/v1/videos").count(),6);
            assert_eq!(result["jobs"].as_array().unwrap().len(),6);
            let store=cc_switch_lib::assistant::store::AssistantStore::for_owner(config.path(),&owner()).unwrap();
            let file=store.attachment_dir(&sid).unwrap().join(result["outputId"].as_str().unwrap());
            let probe=std::process::Command::new("ffprobe").args(["-v","error","-select_streams","v:0","-show_entries","stream=width,height,nb_frames","-of","json"]).arg(&file).output().unwrap();
            let stream=&serde_json::from_slice::<Value>(&probe.stdout).unwrap()["streams"][0];
            assert_eq!(stream["nb_frames"],"720");
            assert_eq!(stream["width"],720);
            assert_eq!(stream["height"],1280);
            host.shutdown().await;
        }
    });
}

async fn await_film(
    host: &Arc<AssistantHost>,
    req: &Value,
    condition: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let q = budget(host, req, "quote", &Value::Null).await.unwrap();
        if condition(&q["filming"]) {
            return q;
        }
        assert!(Instant::now() < deadline, "{}", q["filming"]);
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}

#[test]
fn video_project_control_holds_the_next_post_and_recovers_only_the_saved_download() {
    let Some(bundle) = runtime_dir() else { return };
    runtime().block_on(async {
        for (apex,drop_submit) in [("ofox.ai",true),("ofox.ai",false),("ofox.io",false)]{
            let config=tempfile::tempdir().unwrap();
            let gateway=Gateway::start();
            let env=TestEnv::new(config.path(),&bundle,&[(apex,&gateway)]);
            *env.catalog.lock().unwrap()=vec![vision_model(),image_model(),video_model()];
            let host=AssistantHost::new(env.clone());
            let sid=create(&host).await;
            let image=host.pick_attachments(&sid,{
                let path=picked(config.path(),"product.png",&png_bytes());
                move||Ok(vec![path])
            }).await.unwrap().remove(0);
            let shot=json!({"duration":5,"sellingPoint":"Glass","composition":"Label","camera":"Push in"});
            gateway.reply(Reply::ToolCalls(vec![("plan_product_video",with_creative_brief(json!({"title":"Perfume","shots":[shot,shot]})))]));
            gateway.reply(Reply::Stream("See your storyboard.".into()));
            turn(&host,&env,request(&sid,"Make a perfume commercial",json!({"attachmentIds":[image.id]}))).await;
            let saved=host.get_session(&sid).await.unwrap();
            let mid=&saved.messages.last().unwrap().id;
            let mut req=json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
            let quote=budget(&host,&req,"quote",&Value::Null).await.unwrap();
            let ready=budget(&host,&req,"preview",&quote).await.unwrap();
            let job=types::id();
            let gate=Arc::new(AtomicBool::new(false));
            if drop_submit {
                gateway.reply(Reply::Wait(gate.clone(),Box::new(Reply::Drop)));
                let cancel=async {
                    let deadline=Instant::now()+Duration::from_secs(10);
                    while !gateway.requests().iter().any(|r|r.path=="/v1/videos"){
                        assert!(Instant::now()<deadline);
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    let submitting=budget(&host,&req,"quote",&Value::Null).await.unwrap();
                    let held=budget(&host,&req,"cancel",&submitting).await;
                    gate.store(true,Ordering::SeqCst);
                    assert_eq!(held.unwrap()["filming"]["state"],"cancelling");
                };
                let _=tokio::join!(budget(&host,&req,"produce",&ready),cancel);
                let held=budget(&host,&req,"quote",&Value::Null).await.unwrap();
                assert_eq!(held["filming"]["state"],"cancelling");
                assert_eq!(held["filming"]["jobs"][0]["status"],"unknown");
                let again=budget(&host,&req,"cancel",&held).await.unwrap();
                assert_eq!(again["filming"]["state"],"cancelling");
                assert!(budget(&host,&req,"resume",&again).await.is_err());
                assert_eq!(gateway.requests().iter().filter(|r|r.path=="/v1/videos").count(),1);
                host.shutdown().await;
                continue;
            }
            gateway.reply(Reply::Json(202,json!({"id":job,"status":"pending"})));
            gateway.reply(Reply::Wait(gate.clone(),Box::new(Reply::Json(200,json!({"id":job,"status":"completed","usage":{"video_cost":"0.14"},"mirror_urls":["http://localhost/private"]})))));
            let started=budget(&host,&req,"produce",&ready).await.unwrap();
            let paused=budget(&host,&req,"pause",&started).await;
            gate.store(true,Ordering::SeqCst);
            let paused=paused.unwrap();
            assert_eq!(paused["filming"]["state"],"paused");
            assert!(budget(&host,&req,"resume",&started).await.is_err());
            let failed=await_film(&host,&req,|f| f["jobs"][0]["status"]=="downloadFailed").await;
            assert_eq!(failed["filming"]["jobs"][0]["costUsd"],"0.14");
            host.shutdown().await;
            // Simulate a crash between the durable media receipt and the
            // project callback. No query or second POST is needed to settle it.
            let store=cc_switch_lib::assistant::store::AssistantStore::for_owner(config.path(),&owner()).unwrap();
            store.mutate(&sid,|record|{
                let m=record.messages.iter_mut().find(|m|m.id==*mid).unwrap();
                let f=m.video_project.as_mut().unwrap().production.as_mut().unwrap().filming.as_mut().unwrap();
                f.state="queued".into();
                f.jobs[0].status="queued".into();
                f.jobs[0].cost_usd=None;
                f.jobs[0].held_usd="0.15".into();
                Ok(())
            }).unwrap();
            let host=AssistantHost::new(env.clone());
            req["expectedGeneration"]=json!(host.generation());
            host.recover_all().await;
            let failed=budget(&host,&req,"quote",&Value::Null).await.unwrap();
            assert_eq!(failed["filming"]["jobs"][0]["status"],"downloadFailed");
            assert_eq!(failed["filming"]["jobs"][0]["costUsd"],"0.14");
            assert_eq!(failed["filming"]["state"],"paused");
            gateway.reply(Reply::Json(200,json!({"id":job,"status":"completed","usage":{"video_cost":"0.14"},"mirror_urls":[VIDEO_FIXTURE_URL]})));
            gateway.reply(Reply::Bytes("video/mp4",VIDEO_FIXTURE.to_vec()));
            budget(&host,&req,"resume",&failed).await.unwrap();
            let saved=await_film(&host,&req,|f| f["jobs"][0]["status"]=="completed").await;
            assert_eq!(saved["filming"]["state"],"paused");
            let posts=||gateway.requests().iter().filter(|r|r.path=="/v1/videos").count();
            assert_eq!(posts(),1);
            assert_eq!(gateway.requests().iter().filter(|r|r.path==format!("/v1/videos/{job}")).count(),2);
            *env.video_price.lock().unwrap()="0.10".into();
            budget(&host,&req,"resume",&saved).await.unwrap();
            let changed=await_film(&host,&req,|f|f["state"]=="paused").await;
            assert_eq!(changed["priceChange"]["deltaUsd"],"0.35");
            assert_eq!(changed["filming"]["jobs"][0]["costUsd"],"0.14");
            assert_eq!(posts(),1);
            assert!(budget(&host,&req,"resume",&changed).await.is_err());
            req["limitUsd"]=json!("0.65");
            let saved=budget(&host,&req,"limit",&changed).await.unwrap();
            if apex=="ofox.io"{
                gateway.reply(Reply::Drop);
                budget(&host,&req,"resume",&saved).await.unwrap();
                let uncertain=await_film(&host,&req,|f|f["state"]=="paused").await;
                assert!(budget(&host,&req,"resume",&uncertain).await.is_err());
                assert_eq!(posts(),2);
                host.shutdown().await;
                continue;
            }
            let cancelled=budget(&host,&req,"cancel",&saved).await.unwrap();
            assert_eq!(cancelled["filming"]["state"],"cancelled");
            assert!(budget(&host,&req,"resume",&cancelled).await.is_err());
            assert_eq!(posts(),1);
            host.shutdown().await;
        }
    });
}

#[test]
fn video_chapter_reopens_only_the_next_batch_without_prior_approval_or_new_media_calls() {
    let bundle = runtime_dir().expect("prepare the assistant before testing chapters");
    runtime().block_on(async {
        for apex in ["ofox.ai","ofox.io"] {
            let config = tempfile::tempdir().unwrap();
            let gateway = Gateway::start();
            let env = TestEnv::new(config.path(), &bundle, &[(apex, &gateway)]);
            *env.catalog.lock().unwrap() = vec![vision_model(),image_model(),video_model()];
            let host = AssistantHost::new(env.clone());
            let sid = create(&host).await;
            let path=picked(config.path(),"perfume.png",&png_bytes());
            let image=host.pick_attachments(&sid, move || Ok(vec![path])).await.unwrap().remove(0);
            host.shutdown().await;
            let mut saved: Vec<Value> = vec![];
            let mut series = Value::Null;
            for (index, (text, shots)) in [("帮我制作一条 1 分 15 秒的香水广告",6),("Next chapter",6),("次の章を作成",3)].into_iter().enumerate() {
                let host = AssistantHost::new(env.clone());
                host.recover_all().await;
                let shot=json!({"duration":5,"sellingPoint":"glass","composition":"front","camera":"slow push","photo":1});
                gateway.reply(Reply::ToolCalls(vec![("plan_product_video",with_creative_brief(json!({"title":"Perfume", "shots":vec![shot;shots]})))]));
                gateway.reply(Reply::Stream("Saved.".into()));
                let extra=if index==0 {json!({"attachmentIds":[image.id]})} else {json!({})};
                let at = gateway.requests().len();
                let (_,end)=turn(&host,&env,request(&sid,text,extra)).await;
                assert_eq!(end.data["status"],"completed","{:?}",end.data);
                let messages=serde_json::to_value(host.get_session(&sid).await.unwrap().messages).unwrap();
                let plans=messages.as_array().unwrap().iter().filter_map(|m|m.get("videoProject").cloned()).collect::<Vec<_>>();
                assert_eq!(plans.len(),index+1);
                assert_eq!(&plans[..index],saved.as_slice());
                let plan=&plans[index];
                let chapter=&plan["chapter"];
                assert_eq!(plan["creativeBrief"]["claim"],"The contour is distinctive");
                assert_eq!(plan["creativeBrief"]["change"],"Recognize the outline");
                assert_eq!(gateway.requests()[at].text().contains("<video_goal>"), index > 0);
                assert!(!messages.to_string().contains("<video_goal>"));
                if index==0 {series=chapter["seriesId"].clone();assert!(series.is_string());}
                assert_eq!(chapter["seriesId"], series);
                assert_eq!(chapter["number"], index+1);
                assert_eq!(chapter["count"],3);
                assert_eq!(chapter["offsetSeconds"],index*30);
                assert_eq!(chapter["totalSeconds"],75);
                assert_eq!(chapter["seconds"],shots*5);
                assert_eq!(plan["inputIds"],json!([image.id]));
                assert!(plan["production"].is_null());
                let library = host.list_video_projects().await.unwrap();
                assert!(library["projects"].as_array().unwrap().iter().any(|row|
                    row["chapter"]==json!({"number":index+1,"count":3})
                ));
                let mid=messages.as_array().unwrap().last().unwrap()["id"].clone();
                let req=json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
                let quote=budget(&host,&req,"quote",&Value::Null).await.unwrap();
                assert!(quote["review"].is_null());
                if let Some(prior)=saved.last() {
                    assert_eq!(prior["production"]["review"]["state"], "ready");
                    assert!(budget(&host,&req,"produce",&prior["production"]).await.is_err());
                }
                let approved=budget(&host,&req,"preview",&quote).await.unwrap();
                assert_eq!(approved["review"]["state"],"ready");
                assert_eq!(approved["previewUsd"],"0");
                assert!(approved["filming"].is_null());
                saved=plans;
                saved[index]["production"]=approved;
                host.shutdown().await;
            }
            assert!(gateway.requests().iter().all(|r|r.path=="/v1/chat/completions"));
        }
    });
}

#[test]
#[ignore = "requires local FFmpeg, FFprobe and bundled runtime, loopback model replies only"]
fn video_mixed_production_renders_approved_stills_and_only_posts_cloud_shots() {
    let bundle = runtime_dir().unwrap();
    runtime().block_on(async {
        for apex in ["ofox.ai","ofox.io"] {
            let config=tempfile::tempdir().unwrap();
            let gateway=Gateway::start();
            let env=TestEnv::new(config.path(),&bundle,&[(apex,&gateway)]);
            let mut video=video_model();
            video.video.as_mut().unwrap().aspect_ratios=vec!["9:16".into()];
            *env.catalog.lock().unwrap()=vec![vision_model(),image_model(),video];
            let host=AssistantHost::new(env.clone());
            let sid=create(&host).await;
            let image=host.pick_attachments(&sid,{
                let path=picked(config.path(),"product.png",&png_bytes());
                move||Ok(vec![path])
            }).await.unwrap().remove(0);
            let shots=["push","pull","cloud","ambient"].iter().enumerate().map(|(i,hint)|json!({"duration":5,"productionHint":hint,"sellingPoint":"Glass","composition":format!("Frame {i}"),"camera":"Push in"})).collect::<Vec<_>>();
            gateway.reply(Reply::ToolCalls(vec![("plan_product_video",with_creative_brief(json!({"title":"Perfume","shots":shots})))]));
            gateway.reply(Reply::Stream("See your storyboard.".into()));
            let (_,end)=turn(&host,&env,request(&sid,"Make a 20-second cinematic perfume commercial",json!({"attachmentIds":[image.id]}))).await;
            assert_eq!(end.data["status"],"completed");
            let saved=host.get_session(&sid).await.unwrap();
            let mid=&saved.messages.last().unwrap().id;
            let req=json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
            let quote=budget(&host,&req,"quote",&Value::Null).await.unwrap();
            assert_eq!(quote["videoUsd"],"0.6","a suggestion is not a route change");
            let mut current=quote.clone();
            let mut cloud=0;
            for (index,kind) in ["push","pull","still","ambient"].iter().enumerate() {
                if index==2 && apex=="ofox.ai" {cloud=1;continue;}
                let mut change=req.clone();
                change["shotId"]=current["rows"][index]["shotId"].clone();
                change["motion"]=if *kind=="ambient"{json!({"kind":"ambient","zoom":100,"x":50,"y":50})}else{json!({"kind":kind,"zoom":if *kind=="still" {100} else {135},"x":60,"y":47})};
                current=budget(&host,&change,"route",&current).await.unwrap();
                assert!(budget(&host,&change,"route",&quote).await.is_err());
            }
            assert_eq!(current["videoUsd"],if cloud==0 {"0"} else {"0.15"});
            let ready=budget(&host,&req,"preview",&current).await.unwrap();
            assert!(budget(&host,&req,"produce",&current).await.is_err());
            assert!(!gateway.requests().iter().any(|r|r.path=="/v1/videos"));
            if cloud>0 {
                // A still whose signature and size survived, but whose pixels
                // no longer decode, must stop a later paid motion request.
                let store=cc_switch_lib::assistant::store::AssistantStore::for_owner(config.path(),&owner()).unwrap();
                let source=store.attachment_dir(&sid).unwrap().join(&image.id);
                let mut bytes=std::fs::read(&source).unwrap();
                let original=bytes.clone();
                bytes[32..].fill(0);
                std::fs::write(&source,bytes).unwrap();
                let blocked=budget(&host,&req,"produce",&ready).await;
                assert!(blocked.is_err() && !gateway.requests().iter().any(|r|r.path=="/v1/videos"),"undecodable local shot reached submission");
                std::fs::write(&source,original).unwrap();
                let job=types::id();
                gateway.reply(Reply::Json(202,json!({"id":job,"status":"pending"})));
                gateway.reply(Reply::Json(200,json!({"id":job,"status":"completed","usage":{"video_cost":"0.15"},"mirror_urls":[VIDEO_FIXTURE_URL]})));
                gateway.reply(Reply::Bytes("video/mp4",VIDEO_FIXTURE.to_vec()));
            }
            budget(&host,&req,"produce",&ready).await.unwrap();
            let deadline=Instant::now()+Duration::from_secs(65);
            loop {
                let q=budget(&host,&req,"quote",&Value::Null).await.unwrap();
                let film=&q["filming"];
                if film["state"]=="completed" {
                    assert_eq!(film["jobs"].as_array().unwrap().len(),4);
                    assert_eq!(film["jobs"][3]["costUsd"],"0");
                    break;
                }
                assert!(film["state"]!="paused" && Instant::now()<deadline,"{film}");
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            let saved=host.get_session(&sid).await.unwrap();
            let t=serde_json::to_value(&saved.messages.last().unwrap().video_project).unwrap()["timeline"].clone();
            assert_eq!(t["clips"][0]["photoMove"]["endZoom"],135);
            assert_eq!(t["clips"][1]["photoMove"]["startZoom"],135);
            assert_eq!(t["clips"][2]["photoMove"].is_null(),cloud==1);
            assert_eq!(t["clips"][3]["photoMove"]["endZoom"],100);
            assert_eq!(t["clips"][3]["photoMove"]["ambient"],true);
            for req in gateway.requests().iter().filter(|r|r.path=="/v1/videos"){
                assert!(req.body["prompt"].as_str().unwrap().contains("next shot"));
            }
            assert_eq!(gateway.requests().iter().filter(|r|r.path=="/v1/videos").count(),cloud);
            host.shutdown().await;
        }
    });
}
