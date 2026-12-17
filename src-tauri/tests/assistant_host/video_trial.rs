//! Local-only rehearsal for the frozen film comparison. The gateway is
//! in-process. A version receipt cannot authorize any live API call.
use super::video_production::budget;
use super::*;
use base64::Engine;
use sha2::{Digest, Sha256};
use std::io::Write;

#[test]
#[ignore = "requires the external frozen input set, local FFmpeg and a private output directory"]
fn video_trial_frozen_storyboards_and_two_approvals() {
    let dir = PathBuf::from(std::env::var_os("OFOX_FILM_REHEARSAL").unwrap());
    let source = std::fs::read(dir.join("glass.png")).unwrap();
    let manifest = std::fs::read(dir.join("manifest.json")).unwrap();
    let digest = format!("{:x}", Sha256::digest(&manifest));
    let rows: Vec<Value> = serde_json::from_slice(&manifest).unwrap();
    assert_eq!(rows.len(), 15);
    let bundle = runtime_dir().unwrap();
    let mut results = json!({"manifest":digest,"projects":{}});
    runtime().block_on(async {
        for part in rows.chunks_exact(3) {
            let arm=part[0]["arm"].as_str().unwrap();
            assert!(part.iter().all(|s|s["arm"]==arm &&s["brief"]==part[0]["brief"]));
            let config=tempfile::tempdir().unwrap();
            let gateway=Gateway::start();
            let env=TestEnv::new(config.path(),&bundle,&[("ofox.ai",&gateway)]);
            let mut video=video_model();
            video.id=part[0]["request"]["model"].as_str().unwrap().to_string();
            video.video.as_mut().unwrap().aspect_ratios=vec!["9:16".into()];
            *env.catalog.lock().unwrap()=vec![vision_model(),image_model(),video];
            *env.video_price.lock().unwrap()="0.0176".into();
            let host=AssistantHost::new(env.clone());
            let sid=create(&host).await;
            let image=host.pick_attachments(&sid,{
                let path=picked(config.path(),"product.png",&source);
                move||Ok(vec![path])
            }).await.unwrap().remove(0);
            let mut shots=vec![];
            let mut script=vec![];
            let mut beats=vec![];
            for (i,row) in part.iter().enumerate(){
                let req=&row["request"];
                let purpose=["开场","发展","定格"][i];
                let mut shot=json!({"duration":req["duration"],"model":req["model"],"resolution":req["resolution"],"aspectRatio":req["aspect_ratio"],"generateAudio":req["generate_audio"],"purpose":purpose,"composition":req["prompt"],"camera":"固定"});
                if arm=="P"{shot["sellingPoint"]=json!("深蓝棱纹与金色细节");}
                shots.push(shot);
                let mut segment=json!({"startMs":i*5000,"endMs":(i+1)*5000,"visual":row["crop"]});
                if arm.starts_with('B'){segment["sound"]=row["audio"].clone();}
                else {segment["voiceover"]=row["audio"].clone();segment["subtitle"]=row["caption"].clone();}
                script.push(segment);
                beats.push(json!({"startMs":i*5000,"endMs":(i+1)*5000,"purpose":purpose,"change":row["crop"]}));
            }
            let draft=json!({"title":"玻璃瓶","shots":shots,"script":{"beats":beats,"rows":script},"creativeBrief":{"audience":"初次观看者","change":part[0]["brief"],"claim":"辨认轮廓与标识","mechanism":"正面演示","support":[{"kind":"observation","photo":1,"text":"深蓝玻璃瓶和金环"}]}});
            gateway.reply(Reply::ToolCalls(vec![("plan_product_video",draft.clone())]));
            gateway.reply(Reply::Stream("已保存分镜。".into()));
            let (_,end)=turn(&host,&env,request(&sid,part[0]["brief"].as_str().unwrap(),json!({"attachmentIds":[image.id]}))).await;
            assert_eq!(end.data["status"],"completed","{arm} planning");
            let saved=host.get_session(&sid).await.unwrap();
            let msg=saved.messages.last().unwrap();
            let snapshot=serde_json::to_value(&msg.video_project).unwrap();
            assert_eq!(snapshot["script"],draft["script"]);
            assert!(snapshot["creativeReview"]["findings"].as_array().unwrap().iter().all(|f|f["blocking"]!=true));
            let mut req=json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":msg.id});
            let quote=budget(&host,&req,"quote",&Value::Null).await.unwrap();
            assert_eq!(quote["previewUsd"],"0");
            assert_eq!(quote["videoUsd"],"0.264");
            assert!(quote["rows"].as_array().unwrap().iter().all(|r|r["selected"]["costUsd"]=="0.088"));
            req["limitUsd"]=json!("0.30");
            let cap=budget(&host,&req,"limit",&quote).await.unwrap();
            assert!(!cap["belowEstimate"].as_bool().unwrap());
            let ready=budget(&host,&req,"preview",&cap).await.unwrap();
            assert_eq!(ready["review"]["state"],"ready");
            assert_eq!(ready["review"]["spentUsd"],"0");
            assert!(ready["review"]["frames"].as_array().unwrap().iter().all(|f|f["attachmentId"]==image.id));
            assert!(gateway.requests().iter().all(|r| r.path=="/v1/chat/completions"));
            for _ in 0..3 {
                let job=types::id();
                gateway.reply(Reply::Json(202,json!({"id":job,"status":"pending"})));
                gateway.reply(Reply::Json(200,json!({"id":job,"status":"completed","usage":{"video_cost":"0.0886165"},"mirror_urls":[VIDEO_FIXTURE_URL]})));
                gateway.reply(Reply::Bytes("video/mp4",VIDEO_FIXTURE.to_vec()));
            }
            let approved=budget(&host,&req,"produce",&ready).await.unwrap();
            let stop=Instant::now()+Duration::from_secs(50);
            loop{
                let q=budget(&host,&req,"quote",&Value::Null).await.unwrap();
                let state=&q["filming"]["state"];
                if state=="completed"{break;}
                assert!(Instant::now()<stop && state!="paused","{arm} failed at {state}");
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
            let calls=gateway.requests();
            let posts=calls.iter().filter(|r|r.path=="/v1/videos").collect::<Vec<_>>();
            assert_eq!(posts.len(),3);
            let mut digests=vec![];
            for (r,row) in posts.iter().zip(part){
                let body=&r.body;
                let expected=&row["request"];
                for key in ["model","duration","aspect_ratio","resolution","generate_audio"]{assert_eq!(body[key],expected[key]);}
                assert_eq!(body["frame_images"].as_array().unwrap().len(),1);
                assert_eq!(body["frame_images"][0]["frame_type"],"first_frame");
                let data=body["frame_images"][0]["image_url"]["url"].as_str().unwrap().strip_prefix("data:image/png;base64,").unwrap();
                assert!(base64::engine::general_purpose::STANDARD.decode(data).unwrap()==source);
                // A model comparison freezes only the camera instructions.
                // Test the exact agreed line inside the host safety envelope.
                let prompt=body["prompt"].as_str().unwrap();
                assert_eq!(prompt.lines().filter(|s|*s==expected["prompt"].as_str().unwrap()).count(),1);
                digests.push(format!("{:x}",Sha256::digest(prompt.as_bytes())));
            }
            results["projects"][arm]=json!({"preview_version":ready["version"],"production_version":approved["version"],"limit_usd":cap["limitUsd"],"preview_usd":ready["review"]["spentUsd"],"inflight":false,"unknown":false,"envelope_digests":digests});
            host.shutdown().await;
        }
    });
    let mut output = tempfile::NamedTempFile::new_in(&dir).unwrap();
    output
        .write_all(&serde_json::to_vec_pretty(&results).unwrap())
        .unwrap();
    output.as_file().sync_all().unwrap();
    output
        .persist_noclobber(dir.join("rehearsal.json"))
        .unwrap();
}
