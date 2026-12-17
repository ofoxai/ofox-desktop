use super::*;

fn scene() -> blender::Scene {
    serde_json::from_value(json!({"camera":"orbit","shape":"bottle"})).unwrap()
}

#[test]
fn video_guide_binds_digest_only_to_the_published_preview() {
    use sha2::{Digest, Sha256};
    let f = setup("ofox.ai");
    let project = &f.project;
    let record = project
        .store
        .load_record(&project.scope.session_id)
        .unwrap();
    let shot = project.plan(&record).unwrap().shots[0].id.clone();
    let (dir, preview) = project.preview(shot, scene()).unwrap();
    let path = dir.path().join("previs.mp4");
    fs::write(&path, CLIP).unwrap();
    let local = project.publish(&path, None, || Ok(())).unwrap();
    assert!(local.previews.is_empty());
    let lib = project
        .publish_file(&path, None, Some(preview), || Ok(()))
        .unwrap();
    assert_eq!(
        lib.previews[0].digest,
        Some(format!("{:x}", Sha256::digest(CLIP)))
    );
}

#[tokio::test]
async fn video_cut_blender_does_not_admit_script_paths_or_orphan_shots() {
    for invalid in [
        json!({"camera":"orbit","shape":"bottle","python":"evil()"}),
        json!({"camera":"orbit","shape":"../external.blend"}),
        json!({"shape":"box","camera":"--python"}),
    ] {
        assert!(serde_json::from_value::<blender::Scene>(invalid).is_err());
    }
    let f = setup("ofox.ai");
    let old = f.import().await;
    assert!(f
        .host
        .video_cut(
            f.request(Action::Previs {
                shot_id: id(),
                job_id: id(),
                scene: scene()
            }),
            no_picker
        )
        .await
        .is_err());
    let files = f.project.inspect().unwrap();
    assert_eq!(files.sources[0].id, old);
    assert!(files.previews.is_empty());
    assert!(files.blender.is_none());
}

async fn stream(f: &Fixture, aid: &str) -> tauri::http::StatusCode {
    let scope = &f.project.scope;
    let uri = format!(
        "http://assistant-media.localhost/{}/{}?owner={}&generation={}",
        scope.session_id, aid, scope.expected_owner, scope.expected_generation
    );
    f.host
        .media_response(
            tauri::http::Request::builder()
                .uri(uri)
                .body(vec![])
                .unwrap(),
        )
        .await
        .status()
}

#[tokio::test]
#[ignore = "requires local Blender 4.5+, FFmpeg and ffprobe"]
async fn video_cut_blender_renders_private_camera_motion_and_preserves_the_existing_cut() {
    let f = setup("ofox.io");
    let original = f.import().await;
    let sid = &f.project.scope.session_id;
    let initial = f
        .host
        .video_cut(
            f.request(Action::Render {
                job_id: id(),
                source_ids: vec![original.clone(), original.clone()],
            }),
            no_picker,
        )
        .await
        .unwrap()
        .unwrap();
    let old = initial.timeline.unwrap();
    let shot_id = old.clips[0].shot_id.clone();
    let status = f
        .host
        .video_cut(f.request(Action::BlenderStatus), no_picker)
        .await
        .unwrap()
        .unwrap()
        .blender
        .unwrap();
    assert!(status.contains('.'), "unexpected Blender status {status}");
    let next = f
        .host
        .video_cut(
            f.request(Action::Previs {
                job_id: id(),
                scene: scene(),
                shot_id: shot_id.clone(),
            }),
            no_picker,
        )
        .await
        .unwrap()
        .unwrap();
    let preview = &next.previews[0];
    assert_eq!(preview.shot_id, shot_id);
    assert_eq!(next.timeline.as_ref(), Some(&old));
    assert_eq!(next.outputs.len(), 1);
    assert_eq!(next.sources.len(), 2);
    assert_eq!(stream(&f, &preview.id).await, 200);
    assert_eq!(stream(&f, &original).await, 404);
    let record = f.project.store.load_record(sid).unwrap();
    assert!(!record
        .attachments
        .iter()
        .find(|file| file.id == preview.id)
        .unwrap()
        .selectable());
    let folder = f.project.store.attachment_root(sid).unwrap();
    let (ffmpeg, _) = render::binaries().unwrap();
    render::verify(&ffmpeg, &folder, &preview.id, 24)
        .await
        .unwrap();
    let sums = render::run(
        &ffmpeg,
        &folder,
        &[
            "-v",
            "error",
            "-i",
            &preview.id,
            "-map",
            "0:v:0",
            "-f",
            "framemd5",
            "-",
        ]
        .map(String::from),
    )
    .await
    .unwrap();
    let frames = sums
        .lines()
        .filter(|s| !s.starts_with('#'))
        .filter_map(|s| s.split(',').next_back())
        .collect::<std::collections::HashSet<_>>();
    assert!(frames.len() >= 10);
    f.project
        .store
        .mutate(sid, |r| {
            r.messages[0].video_project.as_mut().unwrap().shots[0].duration = 3;
            Ok(())
        })
        .unwrap();
    assert_eq!(stream(&f, &preview.id).await, 404);
    assert!(f.project.inspect().unwrap().previews.is_empty());
    f.project
        .store
        .mutate(sid, |r| {
            r.messages[0].video_project.as_mut().unwrap().shots[0].duration = 1;
            r.messages[0].video_project.as_mut().unwrap().apex = Some("ofox.ai".to_owned());
            Ok(())
        })
        .unwrap();
    assert_eq!(stream(&f, &preview.id).await, 404);
    assert_eq!(fs::read(folder.join(&original)).unwrap(), CLIP);
}

const MODEL:&str="# no instructions from here\nmtllib secret.mtl\nv -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nv 0 0 3\nf 4 3 2 1\nf 1 2 5\nf 2 3 5\nf 3 4 5\nf 4 1 5\n";

fn mesh_scene(id: &str) -> blender::Scene {
    serde_json::from_value(json!({
        "camera":"orbit","shape":"model","model":{
            "id":id,"axis":"z","lighting":"warm","material":"steel","motion":"drop"
        }
    }))
    .unwrap()
}

async fn import_model(f: &Fixture) -> String {
    let path = f.env.root.join("模型.obj");
    fs::write(&path, MODEL).unwrap();
    let files = f
        .host
        .video_cut(f.request(Action::ImportModel), move || Ok(Some(path)))
        .await
        .unwrap()
        .unwrap();
    assert!(files.sources.is_empty() && files.outputs.is_empty() && files.previews.is_empty());
    let metadata = serde_json::to_value(&files.models[0]).unwrap();
    assert_eq!(metadata["extent"], json!([2.0, 2.0, 3.0]));
    assert_eq!(metadata["vertices"], 5);
    assert_eq!(metadata["faces"], 5);
    files.models[0].id.clone()
}

#[tokio::test]
async fn video_cut_blender_models_are_private_project_geometry_and_never_open_user_scripts() {
    let f = setup("ofox.io");
    for (name, content) in [
        ("unsafe.blend", MODEL.to_owned()),
        ("unsafe.obj", format!("{MODEL}\ncall ./script.py")),
    ] {
        let path = f.env.root.join(name);
        fs::write(&path, content).unwrap();
        assert!(f
            .host
            .video_cut(f.request(Action::ImportModel), move || Ok(Some(path)))
            .await
            .is_err());
    }
    assert!(f.project.inspect().unwrap().models.is_empty());
    let source = import_model(&f).await;
    let sid = &f.project.scope.session_id;
    let record = f.project.store.load_record(sid).unwrap();
    let shot_id = f.project.plan(&record).unwrap().shots[0].id.clone();
    assert!(!record.attachments[0].selectable());
    assert_eq!(stream(&f, &source).await, 404);
    let path = f.project.store.attachment_root(sid).unwrap().join(&source);
    let sanitized = fs::read_to_string(&path).unwrap();
    assert!(!sanitized.contains("secret") && !sanitized.contains("instructions"));
    let (stage, _) = f
        .project
        .preview(shot_id.clone(), mesh_scene(&source))
        .unwrap();
    assert_eq!(
        fs::read_to_string(stage.path().join("mesh.json")).unwrap(),
        sanitized
    );
    assert!(f
        .project
        .preview(shot_id.clone(), mesh_scene("../private"))
        .is_err());
    fs::write(&path, "tampered").unwrap();
    assert!(f
        .project
        .preview(shot_id.clone(), mesh_scene(&source))
        .is_err());

    use sha2::{Digest, Sha256};
    let mut forged = serde_json::from_str::<serde_json::Value>(&sanitized).unwrap();
    forged[1][0][0] = json!(9);
    let bytes = serde_json::to_vec(&forged).unwrap();
    fs::write(&path, &bytes).unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    f.project
        .store
        .mutate(sid, |record| {
            for file in record
                .attachments
                .iter_mut()
                .chain(record.messages[0].attachments.iter_mut())
            {
                file.details.as_mut().unwrap()["videoModel"]["digest"] = json!(&digest);
            }
            Ok(())
        })
        .unwrap();
    assert!(f.project.preview(shot_id, mesh_scene(&source)).is_err());
    assert_eq!(
        fs::read_to_string(f.env.root.join("模型.obj")).unwrap(),
        MODEL
    );
}

#[tokio::test]
#[ignore = "requires local Blender 4.5+, FFmpeg and ffprobe"]
async fn video_cut_blender_renders_imported_geometry_then_assembles_only_the_selected_clip() {
    let f = setup("ofox.ai");
    let model = import_model(&f).await;
    let original = f.import().await;
    let sid = &f.project.scope.session_id;
    let record = f.project.store.load_record(sid).unwrap();
    let shot_id = f.project.plan(&record).unwrap().shots[0].id.clone();
    let loaded = f
        .host
        .video_cut(
            f.request(Action::Previs {
                job_id: id(),
                scene: mesh_scene(&model),
                shot_id,
            }),
            no_picker,
        )
        .await
        .unwrap()
        .unwrap();
    assert!(loaded.timeline.is_none());
    let preview = &loaded.previews[0];
    assert_eq!(preview.scene.model.as_ref().unwrap().id, model);
    assert_eq!(stream(&f, &preview.id).await, 200);
    let sources = vec![preview.id.clone(), original.clone()];
    let uploaded = f
        .host
        .video_cut(
            f.request(Action::Render {
                job_id: id(),
                source_ids: sources.clone(),
            }),
            no_picker,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(uploaded.outputs[0].source_ids.as_ref(), Some(&sources));
    let folder = f.project.store.attachment_root(sid).unwrap();
    let (ffmpeg, probe) = render::binaries().unwrap();
    let dimensions = render::run(
        &probe,
        &folder,
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0:s=x",
            &preview.id,
        ]
        .map(String::from),
    )
    .await
    .unwrap();
    assert_eq!(dimensions.trim(), "540x720");
    render::verify(&ffmpeg, &folder, &uploaded.outputs[0].id, 72)
        .await
        .unwrap();
    assert_eq!(fs::read(folder.join(&original)).unwrap(), CLIP);
    assert_eq!(
        fs::read_to_string(f.env.root.join("模型.obj")).unwrap(),
        MODEL
    );
}
