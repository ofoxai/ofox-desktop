use super::*;

#[path = "video_director/scene_production.rs"]
mod scene_production;
#[path = "video_director/visual.rs"]
mod visual;

#[test]
fn video_director_asks_once_then_saves_options_on_both_apexes() {
    let bundle = runtime_dir().expect("prepare assistant runtime before testing video planning");
    runtime().block_on(async {
        for apex in ["ofox.ai", "ofox.io"] {
            let config = tempfile::tempdir().unwrap();
            let gateway = Gateway::start();
            let env = TestEnv::new(config.path(), &bundle, &[(apex, &gateway)]);
            *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video_model()];
            let host = AssistantHost::new(env.clone());
            let sid = create(&host).await;
            let prompt = if apex=="ofox.io" { "制作一条水彩风格 15 秒广告，没想好创意方向。使用 test/video，720p，9:16，关闭声音" } else { "制作一条 15 秒广告，没想好创意方向。使用 test/video，720p，9:16，关闭声音" };
            let question = "要推广哪款产品？";
            let choices = json!({"model":"test/video","resolution":"720p","aspectRatio":"9:16","generateAudio":false});
            let fact = json!({"field":"product","question":question,"choices":choices});
            gateway.reply(Reply::ToolCalls(vec![("request_product_fact", fact)]));
            gateway.reply(Reply::Stream(question.into()));
            let (_, end) = turn(&host,&env,request(&sid,prompt,json!({}))).await;
            let initial = &gateway.requests()[0];
            assert!(tool_names(initial).iter().any(|name|name=="request_product_fact"));
            assert!(initial.text().contains("## Camera"));
            assert!(!initial.text().contains("## Spatial"));
            assert_eq!(end.data["status"], "completed", "{:?}", end.data);
            let detail = host.get_session(&sid).await.unwrap();
            assert_eq!(active(&detail).last().unwrap().1, question);
            assert!(detail.messages.last().unwrap().video_project.is_none());
            let prompt_pin=serde_json::to_value(detail.messages.last().unwrap()).unwrap()["videoFactRequest"]["directorVersion"].clone();
            assert_eq!(prompt_pin["digest"].as_str().map(str::len), Some(64));
            assert!(prompt_pin["notice"].is_null());
            assert!(prompt_pin["signed"].is_null());
            host.shutdown().await;
            let reopened = AssistantHost::new(env.clone());
            let shot=json!({"duration":5,"sellingPoint":"Glass","composition":"Front","camera":"Dolly in"});
            let creative = json!({
                "audience":"建议面向首次接触产品的观众","change":"认出瓶子轮廓",
                "claim":"以瓶身轮廓建立记忆","mechanism":"先猜后揭",
                "support":[{"kind":"user","text":"玻璃瓶香水"},{"kind":"assumption","text":"用逆光强调轮廓"}],
                "locks":["保留正面"],"tradeoff":"优先记住瓶身，不加入促销信息"
            });
            let plan=json!({"title":"玻璃香水","shots":[shot,shot,shot],"creativeBrief":creative,"direction":{
                "concepts":[
                    {"title":"猜轮廓","mechanism":"先猜后揭","premise":"观众从剪影猜瓶形，再揭开全貌","element":"逆光剪影"},
                    {"title":"二选一","mechanism":"人物选择","premise":"手在两幅剪影中选出对应款","element":"手势转场"},
                    {"title":"找相同","mechanism":"并置对比","premise":"并置线描和实物，比对轮廓","element":"形状匹配转场"}
                ],
                "recommended":0,"reason":"正面照能坚持真实瓶身轮廓"
            }});
            gateway.reply(Reply::ToolCalls(vec![("plan_product_video",with_timed_script(plan.clone()))]));
            gateway.reply(Reply::Stream("推荐先猜后揭，可以结合并置对比。".into()));
            let prior_requests = gateway.requests().len();
            let (_, end)=turn(&reopened,&env,request(&sid,"一支玻璃瓶香水，保留正面",json!({}))).await;
            let resumed=&gateway.requests()[prior_requests];
            let names=tool_names(resumed);
            assert!(names.iter().any(|name|name=="plan_product_video"));
            assert!(!names.iter().any(|name|name=="request_product_fact"||name.starts_with("generate_")));
            assert!(resumed.text().contains("15 seconds"));
            assert_eq!(resumed.text().contains("#### Style watercolor"),apex=="ofox.io");
            assert_eq!(end.data["status"],"completed","{:?}",end.data);
            let data=serde_json::to_value(reopened.get_session(&sid).await.unwrap().messages).unwrap();
            assert_eq!(data.as_array().unwrap().last().unwrap()["videoProject"]["direction"],plan["direction"]);
            assert_eq!(data.as_array().unwrap().last().unwrap()["videoProject"]["directorVersion"],prompt_pin);
            for (key, expected) in choices.as_object().unwrap() {
                assert_eq!(&data.as_array().unwrap().last().unwrap()["videoProject"]["shots"][0][key], expected);
            }

            let mut selected = creative.clone();
            selected["mechanism"] = json!("剪影揭晓后以轮廓作形状匹配");
            let at = gateway.requests().len();
            gateway.reply(Reply::ToolCalls(vec![("plan_product_video",with_timed_script(json!({"title":"轮廓揭晓","creativeBrief":selected,"shots":plan["shots"]})))]));
            gateway.reply(Reply::Stream("已组合".into()));
            let (_, end)=turn(&reopened,&env,request(&sid,"把方向 1 和方向 3 的转场组合起来",json!({}))).await;
            assert_eq!(end.data["status"],"completed","{:?}",end.data);
            let detail=reopened.get_session(&sid).await.unwrap();
            assert_eq!(detail.messages.last().unwrap().video_project.as_ref().unwrap().title,"轮廓揭晓");
            let outbound = gateway.requests()[at].text();
            assert!(outbound.contains("<video_selection>") && outbound.contains("形状匹配转场"));
            assert!(!tool_names(&gateway.requests()[at]).iter().any(|name| name=="request_product_fact" || name.starts_with("generate_")));
            let mixed=serde_json::to_value(detail.messages.last().unwrap()).unwrap();
            assert_eq!(mixed["videoProject"]["creativeBrief"],selected);
            if apex=="ofox.io" { assert_eq!(mixed["videoProject"]["visualDirection"]["styles"],json!(["watercolor"])); }
            assert!(mixed["videoProject"]["direction"].is_null());
            assert!(mixed["videoProject"]["production"].is_null());
            assert!(!serde_json::to_string(&detail.messages).unwrap().contains("<video_selection>"));
            assert_eq!(mixed["videoProject"]["directorVersion"],prompt_pin);
            for (key, expected) in choices.as_object().unwrap() {
                assert_eq!(&mixed["videoProject"]["shots"][2][key],expected);
            }
            let ordinary=create(&reopened).await;
            let prior=gateway.requests().len();
            gateway.reply(Reply::Stream("Hello".into()));
            turn(&reopened,&env,request(&ordinary,"Hello",json!({}))).await;
            assert!(!gateway.requests()[prior].text().contains("ofox-video-director"));
            assert!(gateway.requests().iter().all(|r|r.path=="/v1/chat/completions"));
            assert_no_secret_on_disk(config.path(), &[KEY, NEW_KEY]);
            reopened.shutdown().await;
        }
    });
}

#[test]
fn video_director_converts_a_chosen_script_without_creating_a_product() {
    let bundle = runtime_dir().expect("prepare assistant runtime");
    runtime().block_on(async {
        for apex in ["ofox.ai", "ofox.io"] {
            let config = tempfile::tempdir().unwrap();
            let gateway = Gateway::start();
            let env = TestEnv::new(config.path(), &bundle, &[(apex, &gateway)]);
            *env.catalog.lock().unwrap() = vec![vision_model(),video_model()];
            let host = AssistantHost::new(env.clone());
            let sid = create(&host).await;
            let line = "先对齐两条边，再压实折痕。";
            gateway.reply(Reply::Stream(line.into()));
            let (_, draft) = turn(&host,&env,request(&sid,"只写 15 秒折纸教学视频脚本，面向折纸新手",json!({}))).await;
            assert_eq!(draft.data["status"],"completed");
            assert!(host.get_session(&sid).await.unwrap().messages.last().unwrap().video_project.is_none());
            let shot=json!({"duration":5,"purpose":"核对折痕","composition":"俯拍纸边","camera":"固定"});
            let plan=json!({"title":"对齐两边","shots":[shot,shot,shot],
                "creativeBrief":{"audience":"折纸新手","change":"能独立折叠","claim":"对齐再压折","mechanism":"动作示范",
                    "support":[{"kind":"user","text":"折纸新手"},{"kind":"assumption","text":"建议俯拍示范"}]},
                "script":{"beats":[
                    {"startMs":0,"endMs":7000,"purpose":"示范","change":"知道对齐位置"},
                    {"startMs":7000,"endMs":15000,"purpose":"迁移","change":"能自己判断"}],
                    "rows":[{"startMs":0,"endMs":6500,"visual":"一侧对另一侧","voiceover":line,"subtitle":"对齐"},
                        {"startMs":6500,"endMs":15000,"visual":"展开看折痕","silence":true}]}
            });
            gateway.reply(Reply::ToolCalls(vec![("plan_product_video",plan.clone())]));
            gateway.reply(Reply::Stream("已保存分镜".into()));
            let (_,saved)=turn(&host,&env,request(&sid,"把刚才的稿子转成分镜，保留原旁白",json!({}))).await;
            assert_eq!(saved.data["status"],"completed","{:?}",saved.data);
            assert!(gateway.requests()[1].text().contains(line));
            assert!(gateway.requests()[1].text().contains("15 seconds"));
            host.shutdown().await;
            let reopened=AssistantHost::new(env.clone());
            let detail=reopened.get_session(&sid).await.unwrap();
            let project=serde_json::to_value(detail.messages.last().unwrap().video_project.as_ref().unwrap()).unwrap();
            assert_eq!(project["script"],plan["script"]);
            assert_eq!(project["shots"][0]["purpose"],shot["purpose"]);
            assert!(project["shots"][0].get("sellingPoint").is_none());
            assert!(project.get("product").is_none() && project.get("production").is_none());
            let scope=json!({"expectedOwner":owner(),"expectedGeneration":reopened.generation(),"sessionId":sid,
                "messageId":detail.messages.last().unwrap().id});
            let quote=super::video_frames::dispatch(&reopened,&scope,&Value::Null,json!({"action":"quote"})).await.unwrap();
            assert!(quote["product"].is_null());
            assert_eq!(quote["rows"].as_array().unwrap().len(),3);
            assert!(gateway.requests().iter().all(|r|r.path=="/v1/chat/completions"));
            reopened.shutdown().await;
        }
    });
}

// The gateway returns authored scripts. The two PNGs are attachment handles,
// not evidence of a model's ability to recognise a logo or assess a crop.
#[test]
fn video_director_teaching_and_identity_keep_the_bound_stills_without_product_entry() {
    let bundle = runtime_dir().expect("prepare the assistant runtime for scene replay");
    runtime().block_on(replay_still_bindings(&bundle));
}

async fn replay_still_bindings(bundle: &Path) {
    for apex in ["ofox.ai", "ofox.io"] {
        for (request_text, scene, goal, method, cues) in [
            (
                "制作一条 15 秒的短视频，教新手如何给香水瓶构图，再换叶子试试",
                "Knowledge",
                "换一张照片也能检查主体是否被裁断",
                "从裁坏的照片开始，标出边界，再换图自测",
                [
                    (
                        1_usize,
                        "提出问题",
                        "瓶口去哪了？",
                        "原图上移，瓶口越过上边界",
                    ),
                    (
                        1,
                        "演示方法",
                        "留出边距",
                        "缩小裁切框内的主体，指明瓶口与画框间的空隙",
                    ),
                    (
                        2,
                        "迁移检查",
                        "换一张，叶尖完整吗？",
                        "换到叶片图，停顿后标出叶尖上方的空隙",
                    ),
                ],
            ),
            (
                "做一条 15 秒品牌宣传片，保留双环原标，不展示商品，不引导购买",
                "Brand",
                "把两个缺口相对的圆环与原标联系起来",
                "用双环缺口的节奏在片尾复现开场",
                [
                    (2, "埋设母题", "相对的缺口", "左侧缺口的弧线局部，轻响一次"),
                    (
                        2,
                        "建立节奏",
                        "两声相应",
                        "第二道弧线与第一道缺口相对，再响一次",
                    ),
                    (
                        1,
                        "回扣开头",
                        "双环原标",
                        "落在完整原标，保留两个缺口和两声回响",
                    ),
                ],
            ),
        ] {
            let config = tempfile::tempdir().unwrap();
            let gateway = Gateway::start();
            let env = TestEnv::new(config.path(), bundle, &[(apex, &gateway)]);
            *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video_model()];
            let host = AssistantHost::new(env.clone());
            let sid = create(&host).await;
            let photos = host
                .pick_attachments(&sid, {
                    let a = picked(config.path(), "first.png", &png_bytes());
                    let b = picked(config.path(), "second.png", &png_bytes());
                    move || Ok(vec![a, b])
                })
                .await
                .unwrap();
            let mut shots = vec![];
            let mut beats = vec![];
            let mut rows = vec![];
            for (i, (photo, purpose, change, visual)) in cues.iter().enumerate() {
                shots.push(json!({"purpose":purpose,"duration":5,"photo":photo,"composition":visual,"camera":"固定"}));
                beats.push(
                    json!({"startMs":i*5000,"endMs":(i+1)*5000,"purpose":purpose,"change":change}),
                );
                let mut row = json!({"startMs":i*5000,"endMs":(i+1)*5000,"visual":visual});
                if scene == "Knowledge" {
                    row["silence"] = json!(true);
                    row["subtitle"] = json!(change);
                } else {
                    row["sound"] = json!(["一声轻响", "第二声应答", "两声轻响后静止"][i]);
                }
                rows.push(row);
            }
            let draft = json!({"title":goal,"shots":shots,"script":{"beats":beats,"rows":rows},
                    "creativeBrief":{"audience":"初次观看的人","change":goal,"claim":goal,"mechanism":method,
                    "support":[{"kind":"user","text":request_text}]}});
            gateway.reply(Reply::ToolCalls(vec![(
                "plan_product_video",
                draft.clone(),
            )]));
            gateway.reply(Reply::Stream("已保存分镜".into()));
            let (_, end) = turn(
                &host,
                &env,
                request(
                    &sid,
                    request_text,
                    json!({"attachmentIds":[photos[0].id,photos[1].id]}),
                ),
            )
            .await;
            assert_eq!(end.data["status"], "completed", "{scene} {:?}", end.data);
            assert!(gateway.requests()[0]
                .text()
                .contains(&format!("### Scene {scene}")));
            let session = host.get_session(&sid).await.unwrap();
            let msg = session.messages.last().unwrap();
            let plan = msg.video_project.as_ref().unwrap();
            assert_eq!(serde_json::to_value(&plan.script).unwrap(), draft["script"]);
            assert!(plan.product.is_none() && plan.shots.iter().all(|s| s.selling_point.is_none()));
            let scope = json!({"expectedOwner":owner(),"expectedGeneration":host.generation(),"sessionId":sid,"messageId":msg.id});
            use super::video_frames::dispatch;
            let quote = dispatch(&host, &scope, &Value::Null, json!({"action":"quote"}))
                .await
                .unwrap();
            let binding = &quote["product"];
            assert_eq!(binding["sourcesOnly"], true);
            assert_eq!(binding["required"], true);
            let preview = json!({"action":"preview"});
            assert!(dispatch(&host, &scope, &quote, preview.clone())
                .await
                .is_err());
            let verified = dispatch(
                &host,
                &scope,
                &quote,
                json!({"action":"product","facts":{},"views":binding["views"]}),
            )
            .await
            .unwrap();
            let ready = dispatch(&host, &scope, &verified, preview).await.unwrap();
            for (i, (n, ..)) in cues.iter().enumerate() {
                assert_eq!(
                    ready["review"]["frames"][i]["attachmentId"],
                    photos[*n - 1].id
                );
            }
            assert!(gateway
                .requests()
                .iter()
                .all(|r| r.path == "/v1/chat/completions"));
            host.shutdown().await;
        }
    }
}
