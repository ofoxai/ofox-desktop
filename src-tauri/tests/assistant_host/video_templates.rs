use super::*;

#[test]
fn retired_video_templates_stay_untouched_across_chat_and_restart() {
    let bundle = runtime_dir().expect("prepare the assistant runtime");
    runtime().block_on(async {
        for apex in ["ofox.ai", "ofox.io"] {
            let root = tempfile::tempdir().unwrap();
            let gateway = Gateway::start();
            let env = TestEnv::new(root.path(), &bundle, &[(apex, &gateway)]);
            let dir = cc_switch_lib::assistant::store::owner_dir(root.path(), &owner()).unwrap();
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("video-templates-{apex}.json"));
            let data = serde_json::to_vec(&json!({
                "version": 1, "templates": [{
                    "id": types::id(), "name": "Studio look", "style": "studio",
                    "camera": "glide", "workflow": "direct", "roles": ["product"],
                    "durations": [2, 3]
                }]
            }))
            .unwrap();
            std::fs::write(&path, &data).unwrap();
            let host = AssistantHost::new(env.clone());
            let id = create(&host).await;
            host.shutdown().await;
            assert_eq!(std::fs::read(&path).unwrap(), data);

            let host = AssistantHost::new(env);
            let list = host.list_sessions(false, "").await.unwrap();
            assert_eq!(list.sessions.len(), 1);
            assert_eq!(list.sessions[0].id, id);
            host.shutdown().await;
            assert_eq!(std::fs::read(&path).unwrap(), data);
        }
    });
}
