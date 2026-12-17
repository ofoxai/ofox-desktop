use super::{video_production::budget, *};

fn voice_model() -> cc_switch_lib::assistant::catalog::Model {
    parse_models(json!({"data":[{"id":"elevenlabs/eleven_v4","supported_endpoints":["/v1/audio/speech"],"pricing":{"input_text_per_character":"0.0002"}}]}), Source::V1).remove(0)
}

fn tone(seconds: u32) -> Vec<u8> {
    let mut bytes = wav(seconds);
    for (n, pair) in bytes[44..].chunks_exact_mut(2).enumerate() {
        let sample = (6000.0 * (n as f32 * std::f32::consts::TAU * 440.0 / 8000.0).sin()) as i16;
        pair.copy_from_slice(&sample.to_le_bytes());
    }
    bytes
}

#[test]
#[ignore = "temporary gateways and local FFmpeg only"]
fn video_narration_needs_its_own_plan_and_finishes_once_after_all_paid_shots() {
    let bundle = runtime_dir().unwrap();
    runtime().block_on(async {
        for apex in ["ofox.ai","ofox.io"] {
            let config=tempfile::tempdir().unwrap();
            let gateway=Gateway::start();
            let env=TestEnv::new(config.path(),&bundle,&[(apex,&gateway)]);
            *env.catalog.lock().unwrap()=vec![vision_model(),image_model(),video_model(),voice_model()];
            let host=AssistantHost::new(env.clone());
            let sid=create(&host).await;
            let image=host.pick_attachments(&sid,{
                let path=picked(config.path(),"perfume.png",&png_bytes());
                move||Ok(vec![path])
            }).await.unwrap().remove(0);
            let shot=json!({"duration":5,"sellingPoint":"Glass","composition":"front","camera":"Push in","generateAudio":false});
            gateway.reply(Reply::ToolCalls(vec![("plan_product_video",with_creative_brief(json!({"title":"Perfume","shots":[shot,shot]})))]));
            gateway.reply(Reply::Stream("Review the shots.".into()));
            let (_,end)=turn(&host,&env,request(&sid,"Make a 10-second perfume commercial",json!({"attachmentIds":[image.id]}))).await;
            assert_eq!(end.data["status"],"completed");
            let saved=host.get_session(&sid).await.unwrap();
            let mid=&saved.messages.last().unwrap().id;
            let mut req=json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":mid});
            let quote=budget(&host,&req,"quote",&Value::Null).await.unwrap();
            assert!(quote["narration"].is_null());
            assert_eq!(quote["narrators"][0]["model"],"elevenlabs/eleven_v4");
            let script=json!({"text":"Welcome in","voice":"21m00Tcm4TlvDq8ikWAM","language":"en","model":"elevenlabs/eleven_v4","offsetMs":500});
            req["script"]=script.clone();
            req["script"]["model"]=json!("not-approved");
            assert!(budget(&host,&req,"narrate",&quote).await.is_err());
            req["script"]=script.clone();
            let with_voice=budget(&host,&req,"narrate",&quote).await.unwrap();
            assert_eq!(with_voice["narration"]["estimateUsd"],"0.002");
            assert!(with_voice["firstUsd"]!=quote["firstUsd"]);
            assert!(budget(&host,&req,"preview",&quote).await.is_err());
            req["script"]=Value::Null;
            let off=budget(&host,&req,"narrate",&with_voice).await.unwrap();
            assert_eq!(off["firstUsd"],quote["firstUsd"]);
            assert!(off["narration"].is_null());
            req["script"]=script;
            let with_voice=budget(&host,&req,"narrate",&off).await.unwrap();
            let ready=budget(&host,&req,"preview",&with_voice).await.unwrap();
            assert!(budget(&host,&req,"produce",&ready).await.is_err());
            assert!(budget(&host,&req,"produceOnce",&ready).await.is_err());
            let decline=budget(&host,&req,"declineVideo",&ready).await.unwrap();
            assert!(budget(&host,&req,"produceNarrated",&ready).await.is_err());
            assert!(gateway.requests().iter().all(|r|r.path=="/v1/chat/completions"));
            for _ in 0..2 {
                let job=types::id();
                gateway.reply(Reply::Json(202,json!({"id":job,"status":"pending"})));
                gateway.reply(Reply::Json(200,json!({"id":job,"status":"completed","usage":{"video_cost":"0.15"},"mirror_urls":[VIDEO_FIXTURE_URL]})));
                gateway.reply(Reply::Bytes("video/mp4",VIDEO_FIXTURE.to_vec()));
            }
            gateway.reply(Reply::Bytes("audio/wav",tone(1)));
            budget(&host,&req,"produceNarrated",&decline).await.unwrap();
            let deadline=Instant::now()+Duration::from_secs(45);
            let result=loop {
                let q=budget(&host,&req,"quote",&Value::Null).await.unwrap();
                let state=&q["filming"]["state"];
                if state=="completed"{break q}
                assert!(state!="paused" && Instant::now()<deadline,"{q}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            };
            let calls=gateway.requests();
            assert_eq!(calls.iter().filter(|r|r.path=="/v1/videos").count(),2);
            let speech=calls.iter().filter(|r|r.path=="/v1/audio/speech").collect::<Vec<_>>();
            assert_eq!(speech.len(),1);
            assert_eq!(speech[0].body["input"],"Welcome in");
            assert_eq!(speech[0].body["response_format"],"wav");
            assert_eq!(result["narration"]["status"],"completed");
            assert_eq!(result["narration"]["costUsd"],"0.002");
            assert_eq!(result["narration"]["durationMs"],1000);
            let store=cc_switch_lib::assistant::store::AssistantStore::for_owner(config.path(),&owner()).unwrap();
            let file=store.attachment_dir(&sid).unwrap().join(result["filming"]["outputId"].as_str().unwrap());
            let decoded=std::process::Command::new("ffmpeg").args(["-v","error","-i"]).arg(&file).args(["-vn","-ac","1","-ar","8000","-f","s16le","-"]).output().unwrap();
            assert!(decoded.status.success());
            let samples=decoded.stdout.chunks_exact(2).map(|c|i16::from_le_bytes([c[0],c[1]]).unsigned_abs()).collect::<Vec<_>>();
            assert!((80000..81400).contains(&samples.len()));
            assert!(samples[0..3500].iter().all(|s|*s<90));
            assert!(samples[4200..11000].iter().any(|s|*s>3000));
            assert!(samples[13000..].iter().all(|s|*s<90));
            host.shutdown().await;
            let reopened=AssistantHost::new(env.clone());
            req["expectedGeneration"]=json!(reopened.generation());
            assert_eq!(budget(&reopened,&req,"quote",&Value::Null).await.unwrap()["narration"],result["narration"]);
            assert!(budget(&reopened,&req,"produceNarrated",&result).await.is_err());
            assert_eq!(gateway.requests().iter().filter(|r|r.path=="/v1/audio/speech").count(),1);
            reopened.shutdown().await;
        }
    });
}
