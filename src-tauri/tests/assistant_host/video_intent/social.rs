// Authored gateway replies exercise dispatch, provenance, revisions and
// storage. They do not assert that a live model can invent these scripts.
use super::*;

struct Scene {
    label: &'static str,
    topic: &'static str,
    evidence: &'static str,
    cues: [&'static str; 3],
    sounds: Option<[&'static str; 3]>,
}

fn proposal(scene: &Scene) -> Value {
    let mut beats = vec![];
    let mut rows = vec![];
    let mut shots = vec![];
    for (i, cue) in scene.cues.iter().enumerate() {
        let purpose = ["开场", "推进", "结果"][i];
        shots.push(json!({"duration":5,"purpose":purpose,"composition":cue,"camera":"固定"}));
        beats.push(json!({"startMs":i*5000,"endMs":(i+1)*5000,"purpose":purpose,"change":cue}));
        let mut row = json!({"startMs":i*5000,"endMs":(i+1)*5000,"visual":cue,"subtitle":cue});
        if let Some(sounds) = scene.sounds {
            row["sound"] = json!(sounds[i]);
        } else {
            row["silence"] = json!(true);
        }
        rows.push(row);
    }
    json!({
        "title":scene.cues[0], "shots":shots, "script":{"beats":beats,"rows":rows},
        "creativeBrief":{"audience":"初次观看的人","change":scene.cues[2],"claim":scene.cues[2],
            "mechanism":scene.cues[1],"support":[{"kind":"user","text":scene.evidence}]}
    })
}

#[test]
fn social_scenes_plan_without_media_and_keep_prior_drafts() {
    let bundle = runtime_dir().expect("prepare assistant runtime for social scenes");
    runtime().block_on(replay(&bundle));
}

async fn replay(bundle: &Path) {
    let cases = [
        Scene {
            label:"Recommendation",
            topic:"做一期选购指南，教室里选两张静物背景纸，已核实蓝纸反光、米纸哑光，目的是让深色杯子边缘清晰。没有用户口碑数据。",
            evidence:"蓝纸反光、米纸哑光",
            cues:["深色杯子拍不清？","蓝纸反光、米纸哑光","固定机位，试试米纸"],
            sounds:None,
        },
        Scene {
            label:"Recommendation",
            topic:"做一期选购指南，给深色杯子挑蓝纸或米纸。原先“蓝纸反光、米纸哑光”这一项已撤回，只确定两种颜色。重写脚本、字幕和镜头，不能沿用已撤回结论。",
            evidence:"只确定两种颜色",
            cues:["杯子不动","轮换蓝纸与米纸","看哪张衬得轮廓更清楚"],
            sounds:None,
        },
        Scene {
            label:"Drama",
            topic:"给我一条小剧情。主人公想进末班车，雨中站台只有一把伞，看到一位抱着图纸的陌生人。中途有个低头看表的节拍。结局要由主人公的选择导致。",
            evidence:"雨中站台只有一把伞",
            cues:["低头看表，末班车到站","转身把伞递给抱图纸的人","车门关上，只好淋雨步行"],
            sounds:None,
        },
        Scene {
            label:"Drama",
            topic:"给我一条小剧情。主人公想进末班车，雨中站台只有一把伞，看到一位抱着图纸的陌生人。删去低头看表的节拍，保留由主人公的选择导致的结局。",
            evidence:"雨中站台只有一把伞",
            cues:["末班车到站","转身把伞递给抱图纸的人","车门关上，只好淋雨步行"],
            sounds:None,
        },
        Scene {
            label:"Lifestyle",
            topic:"这是虚构生活方式短片。夜归后放下钥匙，给一盆植物浇水，坐下松口气。用真实可拍的动作、环境声与停顿，不要旁白。",
            evidence:"虚构生活方式短片",
            cues:["手指松开钥匙","给植物浇水","坐下，肩膀松开，停两拍"],
            sounds:Some(["钥匙轻响","滴水声","一声轻叹"]),
        },
        Scene {
            label:"Lifestyle",
            topic:"这是虚构生活方式短片。夜归后放下钥匙，给一盆植物浇水，坐下松口气。改成完全静音版，保留情绪变化，不要旁白。",
            evidence:"虚构生活方式短片",
            cues:["手指松开钥匙","给植物浇水","坐下，肩膀松开，停两拍"],
            sounds:None,
        },
        Scene {
            label:"Lifestyle",
            topic:"做一条虚构生活方式短片。保留环境声，但要求静音可懂。",
            evidence:"保留环境声",
            cues:["钥匙放回托盘","水珠滑过叶片","肩膀松开，停两拍"],
            sounds:Some(["碰撞声","滴水声","呼气声"]),
        },
        Scene {
            label:"Event",
            topic:"做个热点创意短片，素材是虚构校刊12月15日的活动卡，计划12月20日中午举办一分钟静读。今天12月17日。仅有这张卡，无热度数据。",
            evidence:"虚构校刊12月15日的活动卡",
            cues:["校刊 12 月 15 日通知","计划 12 月 20 日中午","一分钟静读，留一页空白"],
            sounds:None,
        },
        Scene {
            label:"Event",
            topic:"做个热点创意短片，素材是匿名转述“12月20日中午或许有一分钟静读”。今天12月17日。无法证实来源和原定日期，不能当成已定活动。",
            evidence:"无法证实来源和原定日期",
            cues:["截至 12 月 17 日，只有匿名转述","静读安排尚未证实","翻开空白页，等正式消息"],
            sounds:None,
        },
        Scene {
            label:"Lead",
            topic:"请做引流短片，帮助第一次修补布袋的人找到本地手缝体验课。只确认主页上的“体验课登记”入口，没有价格与名额信息。",
            evidence:"体验课登记",
            cues:["布袋开线了？","本地手缝体验课","主页选择体验课登记"],
            sounds:None,
        },
    ];
    for apex in ["ofox.ai", "ofox.io"] {
        let config = tempfile::tempdir().unwrap();
        let gateway = Gateway::start();
        let env = TestEnv::new(config.path(), bundle, &[(apex, &gateway)]);
        *env.catalog.lock().unwrap() = vec![vision_model(), image_model(), video_model()];
        let host = AssistantHost::new(env.clone());
        let mut previous: Option<(&str, String, Value)> = None;
        for scene in &cases {
            let sid = match &previous {
                Some((label, sid, _)) if *label == scene.label => sid.clone(),
                _ if scene.label == "Event" => searching(&host, &env).await,
                _ => create(&host).await,
            };
            let prompt = format!("制作一条 15 秒竖屏短视频，先只给我分镜。{}", scene.topic);
            let draft = proposal(scene);
            gateway.reply(Reply::ToolCalls(vec![(
                "plan_product_video",
                draft.clone(),
            )]));
            gateway.reply(Reply::Stream("已保存分镜。".into()));
            let at = gateway.requests().len();
            let (run, end) = turn(&host, &env, request(&sid, &prompt, json!({}))).await;
            assert_eq!(
                end.data["status"], "completed",
                "{apex} {prompt} {:?}",
                end.data
            );
            let first = &gateway.requests()[at];
            assert!(matches_output(&tool_names(first), Output::Storyboard));
            let body = first.text();
            if scene.label == "Event" {
                assert_eq!(of_type(&env, &run, "run_start")[0]["webSearch"], false);
                assert!(!tool_names(first)
                    .iter()
                    .any(|n| n == "web_search" || n == "web_fetch"));
                assert!(!first.body["messages"][0]["content"]
                    .as_str()
                    .unwrap()
                    .contains("\"name\":\"web_search\""));
            }
            assert!(
                body.contains(&format!("### Scene {}", scene.label)),
                "{prompt}"
            );
            assert_eq!(body.matches("### Scene ").count(), 1, "{prompt}");
            let detail = host.get_session(&sid).await.unwrap();
            let projects: Vec<_> = detail
                .messages
                .iter()
                .filter_map(|m| m.video_project.as_ref())
                .collect();
            let latest = projects.last().unwrap();
            assert_eq!(
                serde_json::to_value(&latest.script).unwrap(),
                draft["script"]
            );
            assert_eq!(
                serde_json::to_value(&latest.creative_brief).unwrap(),
                draft["creativeBrief"]
            );
            assert!(latest.production.is_none() && latest.product.is_none());
            for (shot, cue) in latest.shots.iter().zip(scene.cues) {
                assert_eq!(shot.composition, cue);
                assert!(shot.selling_point.is_none());
                if scene.topic.contains("完全静音版") {
                    assert_eq!(shot.generate_audio, Some(false));
                } else if scene.topic.contains("静音可懂") {
                    assert_ne!(shot.generate_audio, Some(false));
                }
            }
            if let Some((_, _, saved)) = previous.filter(|(_, id, _)| id == &sid) {
                assert!(projects.len() >= 2);
                assert_eq!(
                    serde_json::to_value(projects[projects.len() - 2]).unwrap(),
                    saved
                );
            }
            previous = Some((scene.label, sid, serde_json::to_value(latest).unwrap()));
        }
        let sid = create(&host).await;
        let prompt="制作一条 15 秒竖屏短视频，先只给我分镜。请做引流短片，帮助第一次修补布袋的人找到本地手缝体验课。全片无声，要求结尾写出确切报名链接。链接与优惠都没有提供。";
        let question = "请提供确切的报名链接？";
        gateway.reply(Reply::ToolCalls(vec![(
            "request_product_fact",
            json!({"field":"action","question":question}),
        )]));
        gateway.reply(Reply::Stream(question.into()));
        let at = gateway.requests().len();
        let (_, end) = turn(&host, &env, request(&sid, prompt, json!({}))).await;
        let first = &gateway.requests()[at];
        assert_eq!(end.data["status"], "completed");
        assert!(first.text().contains("### Scene Lead"));
        assert!(tool_names(first)
            .iter()
            .any(|n| n == "request_product_fact"));
        let detail = host.get_session(&sid).await.unwrap();
        let reply = detail.messages.last().unwrap();
        assert!(reply.video_project.is_none());
        assert_eq!(
            reply.video_fact_request.as_ref().unwrap().duration,
            Some(15)
        );
        assert_eq!(active(&detail).last().unwrap().1, question);
        // An HTTPS query is part of the supplied fact. It does not ask
        // another question, enable fetching or change the requested duration.
        let link = "https://example.com/register?course=sew&clip=30s&utm_source=banner";
        let resolved = proposal(&Scene {
            label: "Lead",
            topic: link,
            evidence: link,
            cues: ["布袋开线了？", "本地手缝体验课", link],
            sounds: None,
        });
        let at = gateway.requests().len();
        gateway.reply(Reply::ToolCalls(vec![("plan_product_video", resolved)]));
        gateway.reply(Reply::Stream("已保存分镜。".into()));
        let (_, end) = turn(&host, &env, request(&sid, link, json!({}))).await;
        assert_eq!(end.data["status"], "completed");
        let followup = tool_names(&gateway.requests()[at]);
        assert!(matches_output(&followup, Output::Storyboard));
        assert!(!followup.iter().any(|n| n == "request_product_fact"));
        let detail = host.get_session(&sid).await.unwrap();
        let project = detail
            .messages
            .last()
            .unwrap()
            .video_project
            .as_ref()
            .unwrap();
        assert_eq!(project.shots.iter().map(|s| s.duration).sum::<u32>(), 15);
        assert_eq!(project.shots.last().unwrap().composition, link);
        assert!(project
            .shots
            .iter()
            .all(|s| s.generate_audio == Some(false)));
        assert!(gateway
            .requests()
            .iter()
            .all(|r| r.path == "/v1/chat/completions"
                && !tool_names(r).iter().any(|n| n.starts_with("generate_"))));
        host.shutdown().await;
    }
}

#[test]
fn event_script_search_requires_a_current_explicit_request() {
    let bundle = runtime_dir().expect("prepare assistant runtime for social scenes");
    runtime().block_on(async {
        for apex in ["ofox.ai", "ofox.io"] {
            let config = tempfile::tempdir().unwrap();
            let gateway = Gateway::start();
            let env = TestEnv::new(config.path(), &bundle, &[(apex, &gateway)]);
            *env.catalog.lock().unwrap() = vec![vision_model()];
            let host = AssistantHost::new(env.clone());
            let sid = searching(&host, &env).await;
            for (text, enabled) in [
                ("请只写热点创意短视频脚本，校刊标题是“联网搜索”。", false),
                ("请联网搜索校刊原文，再只写热点短视频脚本。", true),
                ("不要联网搜索，只写一段热点视频脚本。", false),
                ("What is the latest news?", true),
            ] {
                gateway.reply(Reply::Stream("仅文字。".into()));
                let (run, end) = turn(&host, &env, request(&sid, text, json!({}))).await;
                assert_eq!(end.data["status"], "completed");
                assert_eq!(
                    of_type(&env, &run, "run_start")[0]["webSearch"],
                    enabled,
                    "{text}"
                );
            }
            assert!(host.get_session(&sid).await.unwrap().session.web_search);
            host.shutdown().await;
        }
    });
}
