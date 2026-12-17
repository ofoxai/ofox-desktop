use super::*;
use cc_switch_lib::assistant::store::AssistantStore;

#[test]
fn video_project_library_reopens_only_live_projects_of_this_owner_and_apex() {
    let bundle = runtime_dir().expect("prepare the assistant runtime");
    runtime().block_on(async {
        for (apex, other) in [("ofox.ai", "ofox.io"), ("ofox.io", "ofox.ai")] {
            let root = tempfile::tempdir().unwrap();
            let gateway = Gateway::start();
            let env = TestEnv::new(root.path(), &bundle, &[(apex, &gateway), (other, &gateway)]);
            let host = AssistantHost::new(env.clone());
            let legacy = create(&host).await;
            let sid = create(&host).await;
            let image = host
                .pick_attachments(&sid, {
                    let path = picked(root.path(), "sample.png", &png_bytes());
                    move || Ok(vec![path])
                })
                .await
                .unwrap()
                .remove(0);
            let store = AssistantStore::for_owner(root.path(), &owner()).unwrap();
            let mid = types::id();
            let directions = json!({
                "concepts":(["Window","Silhouette","Still"].map(|title| json!({"title":title,"premise":title,"element":title}))),
                "recommended":1,"reason":"Preserve the outline"
            });
            let brief = json!({"audience":"newcomers","change":"look","claim":"See the edge","mechanism":"reveal",
                "support":[{"kind":"user","text":"Keep the last frame"}],"locks":["Keep the last frame"]});
            store
                .mutate(&sid, |record| {
                    let shot = |duration: u32| {
                        json!({"id":types::id(),"duration":duration,"sellingPoint":"Glass",
                            "composition":"Profile","camera":"Pan"})
                    };
                    let message: Message = serde_json::from_value(json!({
                        "id":mid,"role":"assistant","content":"Private text","createdAt":100,
                        "status":"completed","attachments":[image],
                        "videoProject":{"title":"Dawn","apex":apex,"inputIds":[image.id],
                            "direction":directions,"creativeBrief":brief,"shots":[shot(3),shot(5)]},
                        "usage":{"estimatedCostUsd":"0.13"},
                        "generations":[{"kind":"video","model":"test/video","params":{},
                            "apex":apex,"jobId":"private-id","status":"queued","cost":"0.13"}]
                    }))
                    .unwrap();
                    let mut superseded = message.clone();
                    superseded.id = types::id();
                    superseded.superseded = true;
                    let mut failed = message.clone();
                    failed.id = types::id();
                    failed.status = "error".into();
                    let mut unknown = message.clone();
                    unknown.id = types::id();
                    unknown.video_project.as_mut().unwrap().apex = None;
                    let facts: Message = serde_json::from_value(json!({
                        "id":types::id(),"role":"assistant","status":"completed",
                        "content":"Which angle?","createdAt":105,
                        "videoFactRequest":{"apex":apex,"duration":8,"inputIds":[image.id],"alternatives":false}
                    })).unwrap();
                    record.messages = vec![message, superseded, failed, unknown, facts];
                    Ok(())
                })
                .unwrap();
            host.shutdown().await;
            let reopened = AssistantHost::new(env.clone());
            let index = reopened.list_video_projects().await.unwrap();
            assert_eq!(index["owner"], owner());
            assert_eq!(index["apex"], apex);
            assert_eq!(index["generation"], reopened.generation());
            assert_eq!(index["projects"].as_array().unwrap().len(), 1);
            let row = &index["projects"][0];
            assert_eq!(row["messageId"], mid);
            assert_eq!(row["sessionId"], sid);
            assert_eq!(row["title"], "Dawn");
            assert_eq!(row["duration"], 8);
            assert_eq!(row["shotCount"], 2);
            for private in ["Private text", "private-id", "sample.png", "0.13"] {
                assert!(!row.to_string().contains(private));
            }
            let detail = reopened
                .get_session(row["sessionId"].as_str().unwrap())
                .await
                .unwrap();
            let entry = detail.messages.iter().find(|m| m.id == mid).unwrap();
            assert_eq!(
                entry.video_project.as_ref().unwrap().input_ids,
                vec![image.id]
            );
            let saved = serde_json::to_value(&entry.video_project).unwrap();
            assert_eq!(saved["direction"], directions);
            assert_eq!(saved["creativeBrief"], brief);
            assert_eq!(entry.generations[0].status, "queued");
            assert_eq!(entry.usage.as_ref().unwrap()["estimatedCostUsd"], "0.13");
            assert_eq!(
                reopened.get_session(&legacy).await.unwrap().session.id,
                legacy
            );
            env.signed_in(other);
            assert_eq!(
                reopened.list_video_projects().await.unwrap()["projects"],
                json!([])
            );
            let hidden = reopened.get_session(&sid).await.unwrap();
            assert!(hidden.messages.iter().all(|m| m.video_project.is_none()));
            assert!(hidden.messages.iter().all(|m| m.video_fact_request.is_none()));
            env.set_identity(Ok(Identity {
                owner: "cd".repeat(32),
                apex: apex.to_owned(),
            }));
            assert_eq!(
                reopened.list_video_projects().await.unwrap()["projects"],
                json!([])
            );
            assert!(reopened.get_session(&sid).await.is_err());
            env.signed_in(apex);
            for deleted in [true, false] {
                reopened
                    .update_session(
                        serde_json::from_value(json!({
                            "sessionId":sid,"deleted":deleted
                        }))
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                let index = reopened.list_video_projects().await.unwrap();
                assert_eq!(index["projects"].as_array().unwrap().is_empty(), deleted);
                let detail = reopened.get_session(&sid).await.unwrap();
                assert_eq!(detail.messages[0].video_project.is_none(), deleted);
                assert_eq!(detail.messages[4].video_fact_request.is_none(), deleted);
            }
            // Swap to another version with the same title and then return.
            for alternate in [true,false] {
                store.mutate(&sid, |record|{
                    record.messages[0].superseded=alternate;
                    record.messages[1].superseded = !alternate;
                    Ok(())
                }).unwrap();
                let index=reopened.list_video_projects().await.unwrap();
                assert_eq!(index["projects"].as_array().unwrap().len(),1);
                let selected=&index["projects"][0]["messageId"];
                assert_eq!(selected.as_str()==Some(mid.as_str()), !alternate);
                let restored=reopened.get_session(&sid).await.unwrap();
                let plan=&restored.messages.iter().find(|m|Some(m.id.as_str())==selected.as_str()).unwrap().video_project;
                assert_eq!(serde_json::to_value(plan).unwrap(),saved);
            }
            assert!(gateway.requests().is_empty());
            reopened.shutdown().await;
        }
    });
}

#[test]
fn video_revision_preview_reorder_conflicts_and_restart_without_submissions() {
    let bundle = runtime_dir().expect("prepare the assistant runtime");
    runtime().block_on(revise_script(&bundle));
}
async fn revise_script(bundle: &Path) {
    for apex in ["ofox.ai", "ofox.io"] {
        let config = tempfile::tempdir().unwrap();
        let gateway = Gateway::start();
        let env = TestEnv::new(config.path(), bundle, &[(apex, &gateway)]);
        let host = AssistantHost::new(env.clone());
        let sid = create(&host).await;
        let store = AssistantStore::for_owner(config.path(), &owner()).unwrap();
        let mid = types::id();
        let other = types::id();
        let shot = |name: &str| json!({"id":name,"duration":5,"purpose":"show","composition":name,"camera":"hold"});
        let clip = |name: &str| json!({"shotId":name,"startFrame":0,"frames":120});
        let plan = json!({"apex":apex,"title":"One","shots":[shot("a"),shot("b"),shot("c")],
   "creativeBrief":{"audience":"all","change":"learn","claim":"one","mechanism":"show","support":[{"kind":"user","text":"one"}],"locks":["保留结尾"]},
   "timeline":{"version":"cut1","clips":[clip("c"),clip("a"),clip("b")],"outputId":"prior"},
   "script":{"beats":[{"startMs":0,"endMs":15000,"purpose":"show","change":"new"}],
    "rows":[{"startMs":0,"endMs":6000,"visual":"start","voiceover":"First","subtitle":"First"},
    {"startMs":6000,"endMs":10000,"visual":"middle","voiceover":"Second"},
    {"startMs":10000,"endMs":15000,"visual":"end","voiceover":"Last"}]}});
        let msg = |id: &str| {
            serde_json::from_value::<Message>(json!({"id":id,"role":"assistant","status":"completed","createdAt":101,"content":"storyboard","videoProject":plan})).unwrap()
        };
        store
            .mutate(&sid, |r| {
                r.messages = vec![msg(&mid), msg(&other)];
                Ok(())
            })
            .unwrap();
        let request = |id: &str, action: &str, version: &str, change: Value| {
            serde_json::from_value(json!({
 "sessionId":sid,"messageId":id,"expectedOwner":owner(),"expectedGeneration":host.generation(),
 "action":action,"version":version,"change":change}))
            .unwrap()
        };
        let inspect = host
            .video_revision(request(&mid, "inspect", "", Value::Null))
            .await
            .unwrap();
        let opening = json!({"kind":"replace","field":"opening","value":"What changed?"});
        let preview = host
            .video_revision(request(&mid, "preview", &inspect.version, opening.clone()))
            .await
            .unwrap();
        assert_eq!(preview.shot_ids, ["a", "b"]);
        assert!(!preview.locked);
        assert_eq!(preview.diffs.len(), 2);
        let read = || {
            store.load_record(&sid).unwrap().messages[0]
                .video_project
                .clone()
                .unwrap()
        };
        assert!(read().edit_history.is_empty());
        assert!(host
            .video_revision(request(&other, "apply", &inspect.version, opening.clone()))
            .await
            .is_err());
        let saved = host
            .video_revision(request(&mid, "apply", &inspect.version, opening.clone()))
            .await
            .unwrap();
        assert!(host
            .video_revision(request(&mid, "apply", &inspect.version, opening))
            .await
            .is_err());
        let second = json!({"kind":"replace","field":"voiceover","number":2,"value":"Different"});
        let next = host
            .video_revision(request(&mid, "apply", &saved.version, second))
            .await
            .unwrap();
        assert_eq!(next.diffs.len(), 1);
        let locked = json!({"kind":"replace","field":"ending","value":"Don't overwrite"});
        assert!(host
            .video_revision(request(&mid, "apply", &next.version, locked))
            .await
            .is_err());
        let third = json!({"kind":"replace","field":"composition","number":3,"value":"new shot"});
        let pending = host
            .video_revision(request(&mid, "preview", &next.version, third.clone()))
            .await
            .unwrap();
        assert!(pending.locked);
        let confirmed = |version: &str, change: Value| {
            serde_json::from_value(json!({
 "sessionId":sid,"messageId":mid,"expectedOwner":owner(),"expectedGeneration":host.generation(),
 "action":"apply","version":version,"change":change,"confirmLocks":true}))
            .unwrap()
        };
        let result = host
            .video_revision(confirmed(&next.version, third))
            .await
            .unwrap();
        assert_eq!(result.shot_ids, ["b"]);
        let actual = read();
        assert_eq!(actual.shots[1].composition, "new shot");
        assert_eq!(actual.shots[0].composition, "a");
        assert_eq!(actual.shots[2].composition, "c");
        assert_eq!(actual.timeline, inspect.plan.timeline);
        let restore = json!({"kind":"restore","id":actual.edit_history[0].id});
        let back = host
            .video_revision(confirmed(&result.version, restore))
            .await
            .unwrap();
        assert_eq!(
            serde_json::to_value(&back.plan.script).unwrap(),
            plan["script"]
        );
        assert_eq!(
            serde_json::to_value(&back.plan.shots).unwrap(),
            plan["shots"]
        );
        host.shutdown().await;
        let fresh = AssistantHost::new(env.clone());
        let detail = fresh.get_session(&sid).await.unwrap();
        let original = detail.messages[1].video_project.as_ref().unwrap();
        assert!(original.edit_history.is_empty());
        let restored = detail.messages[0].video_project.as_ref().unwrap();
        assert_eq!(restored.edit_history.len(), 4);
        assert_eq!(restored.timeline, original.timeline);
        assert!(gateway.requests().is_empty());
        fresh.shutdown().await;
    }
}
