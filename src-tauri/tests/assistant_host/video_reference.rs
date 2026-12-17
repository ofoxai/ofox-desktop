use super::*;

#[test]
#[serial_test::serial]
fn video_reference_rejects_stale_unscoped_unreadable_and_blind_requests_before_chat() {
    let bundle = runtime_dir().expect("prepare assistant runtime before testing video planning");
    runtime().block_on(async {
        for blind in [false, true] {
            let config = tempfile::tempdir().unwrap();
            let gateway = Gateway::start();
            let env = TestEnv::new(config.path(), &bundle, &[("ofox.ai", &gateway)]);
            let mut model = vision_model();
            model.supports_images = !blind;
            *env.catalog.lock().unwrap() = vec![model];
            let host = AssistantHost::new(env);
            let sid = create(&host).await;
            let video = attach(&host,config.path(),&sid,"reference.mp4",&VIDEO_FIXTURE[..24]).await;
            let valid = json!({"attachmentIds":[video],"videoReference":{"attachmentId":video,"modelId":MODEL},"expectedOwner":owner(),"expectedGeneration":host.generation()});
            for prompt in ["只写视频脚本，先别拆镜", "Make a single shot of the bottle"] {
                let error=host.send(request(&sid,prompt,valid.clone())).await.err().unwrap();
                assert_eq!(error, "assistant_video_reference_invalid");
            }
            for field in ["attachmentId","modelId","scope","valid"] {
                let mut payload=valid.clone();
                if field=="scope" {
                    payload["expectedOwner"]=Value::Null;
                    payload["expectedGeneration"]=Value::Null;
                } else if field!="valid" {
                    payload["videoReference"][field]=json!("wrong");
                }
                let error=host.send(request(&sid,"a perfume bottle",payload)).await.err().unwrap();
                assert_eq!(error, if !blind && field=="valid" {"assistant_video_reference_failed"} else {"assistant_video_reference_invalid"},"{field}");
            }
            assert!(gateway.requests().is_empty());
            host.shutdown().await;
        }
    });
}

#[test]
#[serial_test::serial]
fn video_reference_analyzes_local_mp4_for_one_turn_without_reusing_it_as_generation_input() {
    if ["ffprobe", "ffmpeg"].iter().any(|name| {
        std::process::Command::new(name)
            .arg("-version")
            .output()
            .is_err()
    }) {
        eprintln!("Local FFmpeg and FFprobe required for the reference integration exercise");
        return;
    }
    let bundle = runtime_dir().expect("prepare assistant runtime before testing video planning");
    runtime().block_on(async {
        for apex in ["ofox.ai", "ofox.io"] {
            let config=tempfile::tempdir().unwrap();
            let gateway=Gateway::start();
            let env=TestEnv::new(config.path(),&bundle,&[(apex,&gateway)]);
            *env.catalog.lock().unwrap()=vec![vision_model()];
            let host=AssistantHost::new(env.clone());
            let sid=create(&host).await;
            let video=attach(&host,config.path(),&sid,"private-source.mp4",VIDEO_FIXTURE).await;
            let product=attach(&host,config.path(),&sid,"perfume.png",&png_bytes()).await;
            let shot=json!({"duration":5,"sellingPoint":"Glass","composition":"Front","camera":"Dolly in"});
            let row=json!({"composition":"Geometry","light":"Even","movement":"Unclear","edit":"Continuous","sound":"No audio","rule":"Reframe the bottle"});
            gateway.reply(Reply::ToolCalls(vec![("plan_product_video",with_creative_brief(json!({"title":"Dawn","shots":[shot,shot],"referenceStudy":[row]})))]));
            gateway.reply(Reply::Stream("Storyboard saved.".into()));
            let (_,end)=turn(&host,&env,request(&sid,"Make an ad for a glass perfume bottle",json!({
                "attachmentIds":[video,product],"expectedOwner":owner(),"expectedGeneration":host.generation(),
                "videoReference":{"attachmentId":video,"modelId":MODEL}
            }))).await;
            assert_eq!(end.data["status"],"completed","{:?}",end.data);
            let calls=gateway.requests();
            let first=calls[0].text();
            assert!(first.contains("data:image/jpeg"));
            assert!(first.contains("data:image/png"));
            assert!(!first.contains("private-source.mp4") && !first.contains("data:video"));
            assert!(!tool_names(&calls[0]).iter().any(|n|n.starts_with("generate_")||n=="web_search"));
            host.shutdown().await;
            let host=AssistantHost::new(env.clone());
            let detail=host.get_session(&sid).await.unwrap();
            let plan=serde_json::to_value(&detail.messages.last().unwrap().video_project).unwrap();
            assert_eq!(plan["referenceStudy"][0]["timing"],json!({"startMs":0,"endMs":5000}));
            assert_eq!(plan["referenceStudy"][0]["observation"],row);
            assert_eq!(plan["inputIds"],json!([product]));
            let source=&detail.messages[0];
            let reply=detail.messages.last().unwrap();
            for replay in [
                request(&sid,"",json!({"regenerateMessageId":reply.id})),
                request(&sid,"Make an ad for a bottle",json!({"editMessageId":source.id,"attachmentIds":[video,product]})),
            ] {
                let Err(denied) = host.send(replay).await else {
                    panic!("a reference cannot be replayed as generation material");
                };
                assert_eq!(denied,"assistant_video_reference_invalid");
            }
            assert_eq!(gateway.requests().len(),calls.len());
            let offset=calls.len();
            gateway.reply(Reply::Stream("Hello".into()));
            turn(&host,&env,request(&sid,"Hello",json!({}))).await;
            let later=gateway.requests()[offset].text();
            assert!(!later.contains("data:image/jpeg") && !later.contains("private-source.mp4"));
            host.shutdown().await;
        }
    });
}
