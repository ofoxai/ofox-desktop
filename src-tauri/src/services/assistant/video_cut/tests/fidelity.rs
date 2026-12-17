use super::super::super::video_budget::LocalMotion;
use super::*;

#[test]
fn video_fidelity_ambient_is_a_locked_static_source_not_a_zoom() {
    let motion = |zoom, x| {
        serde_json::from_value::<LocalMotion>(json!({
            "kind":"ambient", "zoom":zoom, "x":x, "y":50
        }))
        .unwrap()
    };
    assert!(motion(100, 50).valid());
    assert!(!motion(101, 50).valid());
    assert!(!motion(100, 51).valid());
    let hint: super::super::super::types::ProductionHint =
        serde_json::from_str("\"ambient\"").unwrap();
    assert_eq!(serde_json::to_value(hint).unwrap(), "ambient");
}

fn mixed(f: &Fixture, photo: &str, movie: &str, middle: &str) -> Prepared {
    let p = &f.project;
    let ids = [photo, if middle == "cloud" { movie } else { photo }, photo];
    let version = id();
    p.store
        .mutate(&p.scope.session_id, |r| {
            let plan = r.messages[0].video_project.as_mut().unwrap();
            let mut rows = Vec::new();
            let mut jobs = Vec::new();
            let mut frames = Vec::new();
            for (i, shot) in plan.shots.iter_mut().enumerate() {
                shot.duration = 1;
                shot.camera = "Fixed".into();
                let method = ["still", middle, "still"][i];
                let mut row = json!({"shotId":shot.id,"options":[]});
                if method != "cloud" {
                    row["localMotion"] = json!({"kind":method,"zoom":100,"x":50,"y":50});
                }
                rows.push(row);
                jobs.push(json!({
                    "shotId":shot.id, "status":"completed", "callId":id(),
                    "outputId":ids[i], "heldUsd":"0", "costUsd":"0"
                }));
                frames.push(json!({"shotId":shot.id, "attachmentId":photo}));
            }
            let budget = json!({
                "version":version, "quotedAt":0, "inputIds":[photo], "rows":rows,
                "videoUsd":"0.1", "firstUsd":"0.1", "reserveUsd":"0.02", "limitUsd":"0.12",
                "customLimit":false, "belowEstimate":false, "complete":true,
                "review":{"state":"ready","frames":frames,"spentUsd":"0"},
                "filming":{"state":"assembling","jobs":jobs}
            });
            plan.production = Some(serde_json::from_value(budget).unwrap());
            Ok(())
        })
        .unwrap();
    p.prepare(&Action::FinishProduction {
        job_id: version,
        source_ids: ids.map(str::to_owned).to_vec(),
    })
    .unwrap()
}

#[test]
fn video_fidelity_keeps_explicit_framing_and_ignores_unrelated_shapes() {
    use continuity::match_size;
    let layout = framing::Framing::default();
    assert!(!layout.match_edges());
    assert!(layout.for_mixed_cut().match_edges());
    assert!(!layout.manual().for_mixed_cut().match_edges());
    assert!(match_size((496, 864), (720, 1280))
        .unwrap()
        .contains("top=12:bottom=14"));
    assert!(match_size((864, 496), (1280, 720))
        .unwrap()
        .contains("left=12:right=14"));
    assert_eq!(
        match_size((1280, 1280), (960, 960)).as_deref(),
        Some("scale=960:960")
    );
    assert!(match_size((960, 960), (720, 1280)).is_none());
}

#[tokio::test]
async fn video_fidelity_limits_joins_to_verified_shared_edges() {
    let f = setup("ofox.io");
    let movie = f.import().await;
    let photo = photo_fixture(&f, b"original").await;
    let cut = mixed(&f, &photo, &movie, "cloud").cut;
    assert!(cut.design.framing.match_edges());
    let mut clips = cut.sequence;
    let p = &f.project;
    let record = p.store.load_record(&p.scope.session_id).unwrap();
    let mut plan = p.plan(&record).unwrap().clone();
    let join = continuity::join(&plan, &clips, 1, None).unwrap();
    assert!(join.enter && join.exit);
    clips[0].source_id = Some(id());
    let join = continuity::join(&plan, &clips, 1, None).unwrap();
    assert!(!join.enter && join.exit && join.photo_index == 2);
    clips[1].start_frame = 1;
    assert!(continuity::join(&plan, &clips, 1, None).is_none());
    clips[1].start_frame = 0;
    let replacement = id();
    clips[1].source_id = Some(replacement.clone());
    assert!(continuity::join(&plan, &clips, 1, None).is_none());
    let action = Action::ReplaceShot {
        job_id: id(),
        version: id(),
        shot_id: clips[1].shot_id.clone(),
        previous: movie,
        source_id: replacement,
        change: None,
    };
    assert!(continuity::join(&plan, &clips, 1, Some(&action)).is_some());
    plan.production
        .as_mut()
        .unwrap()
        .review
        .as_mut()
        .unwrap()
        .frames[1]
        .end_id = Some(id());
    assert!(continuity::join(&plan, &clips, 1, Some(&action)).is_none());
}

// A cloud service may round the raster to a codec block boundary (496x864).
// Use contrasting, solid frames so the test detects black bars as well as
// both hard cuts and accidental replacement of the entire paid shot.
#[tokio::test]
#[ignore = "requires local FFmpeg and FFprobe"]
async fn video_fidelity_real_mixed_preserves_interior_and_matches_both_cuts() {
    let f = setup("ofox.ai");
    let (ffmpeg, _) = render::binaries().unwrap();
    let dir = f.env.root.as_path();
    render::run(
        &ffmpeg,
        dir,
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=gray:s=486x864",
            "-frames:v",
            "1",
            "front.png",
        ]
        .map(String::from),
    )
    .await
    .unwrap();
    render::run(
        &ffmpeg,
        dir,
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=white:s=496x864:r=24:d=1",
            "-c:v",
            "libx264",
            "shot.mp4",
        ]
        .map(String::from),
    )
    .await
    .unwrap();
    let path = dir.join("shot.mp4");
    let movie = f
        .host
        .video_cut(f.request(Action::Import), move || Ok(Some(path)))
        .await
        .unwrap()
        .unwrap()
        .sources
        .remove(0)
        .id;
    let photo = photo_fixture(&f, &fs::read(dir.join("front.png")).unwrap()).await;
    for method in ["cloud", "ambient"] {
        let p = mixed(&f, &photo, &movie, method);
        let stage = p.stage.path();
        render::preflight_stills(stage, &["png_pipe"], true, true)
            .await
            .unwrap();
        render::render(stage, p.clips, &p.cut.mix, &p.audio, &p.cut.design)
            .await
            .unwrap();
        render::run(
            &ffmpeg,
            stage,
            &[
                "-v",
                "error",
                "-i",
                "cut.mp4",
                "-vf",
                "scale=90:160:flags=area,format=gray",
                "-an",
                "-f",
                "rawvideo",
                "out.gray",
            ]
            .map(String::from),
        )
        .await
        .unwrap();
        let pixels = fs::read(stage.join("out.gray")).unwrap();
        assert_eq!(pixels.len(), 72 * 90 * 160);
        let sample = |n: usize, x: usize, y: usize| pixels[n * 90 * 160 + y * 90 + x];
        let mid = sample(36, 45, 80);
        let edge = sample(36, 45, 0);
        if method == "cloud" {
            assert!(mid > 235, "cloud frame disappeared: {mid}");
            assert!(
                edge > 100 && sample(36, 45, 159) > 100,
                "narrow black bands: {edge}"
            );
        } else {
            assert!(
                mid.abs_diff(sample(0, 45, 80)) <= 2,
                "center changed: {mid}"
            );
            assert!(
                edge >= mid + 4 && edge <= mid + 20,
                "edge light out of range: {edge}"
            );
        }
        for frame in [24, 48] {
            assert!(
                sample(frame, 45, 80).abs_diff(sample(frame - 1, 45, 80)) <= 3,
                "hard cut at {frame}"
            );
            assert!(
                sample(frame, 45, 0).abs_diff(sample(frame - 1, 45, 0)) <= 3,
                "edge jump at {frame}"
            );
        }
    }
}
#[tokio::test]
async fn video_fidelity_preflight_follows_current_edit_and_actual_hold() {
    let f = setup("ofox.io");
    let movie = f.import().await;
    let photo = photo_fixture(&f, b"original").await;
    let cut = mixed(&f, &photo, &movie, "cloud").cut;
    let p = &f.project;
    let record = p.store.load_record(&p.scope.session_id).unwrap();
    let mut plan = p.plan(&record).unwrap().clone();
    let first = continuity::still_checks(&plan, None).unwrap();
    assert!(first.edges && !first.ambient);
    let mut clips = cut.sequence;
    let mut previous = clips[0].photo_move.unwrap();
    previous.start_zoom = 125;
    clips[0].photo_move = Some(previous);
    clips[0].hold_frames = clips[0].frames;
    let join = continuity::join(&plan, &clips, 1, None).unwrap();
    assert!(!join.enter && join.exit);
    let replacement = id();
    let shot = clips[1].shot_id.clone();
    clips[0].source_id = Some(replacement.clone());
    clips[0].hold_frames = 0;
    clips[0].photo_move = clips[2].photo_move;
    clips[0].photo_move.as_mut().unwrap().ambient = true;
    clips[2].photo_move = None;
    clips[2].source_id = Some(movie);
    for row in &mut plan.production.as_mut().unwrap().rows {
        row.local_motion = None;
    }
    plan.timeline = Some(Timeline {
        clips,
        output_id: Some(id()),
        version: id(),
        mix: Default::default(),
        layer: None,
        framing: cut.design.framing,
    });
    let after = continuity::still_checks(&plan, Some(&shot)).unwrap();
    assert!(after.ambient && !after.edges);
    assert_eq!(
        after.sources,
        std::collections::HashSet::from([replacement])
    );
    plan.timeline.as_mut().unwrap().clips[0].source_id = Some(photo);
    assert!(continuity::still_checks(&plan, Some(&shot)).unwrap().edges);
    plan.timeline.as_mut().unwrap().framing = framing::Framing::default().manual();
    assert!(!continuity::still_checks(&plan, Some(&shot)).unwrap().edges);
    assert!(!continuity::still_checks(&plan, None).unwrap().ambient);
}
