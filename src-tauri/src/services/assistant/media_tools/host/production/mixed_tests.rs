use super::{
    sequence::{reconcile, within_limit},
    *,
};

pub(super) fn approved(state: &str, one_only: bool) -> VideoProject {
    serde_json::from_value(json!({
        "title":"Label","apex":"ofox.ai","inputIds":["photo"],
        "shots":[
            {"id":"a","duration":5,"composition":"front","camera":"move"},
            {"id":"b","duration":5,"composition":"label","camera":"hold"}
        ],
        "production":{
            "version":id(),"quotedAt":0,"inputIds":["photo"],"planningUsd":"0",
            "videoUsd":"0.1","firstUsd":"0.1","reserveUsd":"0.02","limitUsd":"0.12",
            "customLimit":false,"belowEstimate":false,"complete":true,
            "rows":[
                {"shotId":"a","options":[],"selected":{"model":"provider/motion","resolution":"480p","generateAudio":false,"costUsd":"0.1"}},
                {"shotId":"b","options":[],"localMotion":{"kind":"still","zoom":100,"x":50,"y":50},
                 "selected":{"model":"local/photo-motion","resolution":"source","generateAudio":false,"costUsd":"0"}}
            ],
            "review":{"state":"ready","frames":[{"shotId":"a","attachmentId":"photo"},{"shotId":"b","attachmentId":"photo"}],"spentUsd":"0"},
            "filming":{"state":state,"oneOnly":one_only,"jobs":[
                {"shotId":"a","callId":"shot-a","status":"queued","heldUsd":"0.1"}
            ]}
        }
    })).unwrap()
}

pub(super) fn receipt() -> MediaRecord {
    MediaRecord {
        kind: "video".into(),
        apex: Some("ofox.ai".into()),
        status: "completed".into(),
        tool_call_id: Some("shot-a".into()),
        cost: Some("0.1".into()),
        outputs: vec!["movie".into()],
        ..Default::default()
    }
}

#[test]
fn video_mixed_production_respects_background_light_and_same_photo_cut() {
    let mut plan = approved("queued", false);
    let shot = &mut plan.shots[0];
    shot.composition = "Two rings on the label. Change only the background light.".into();
    shot.camera = "Fixed camera, return to the original brightness.".into();
    let describe = |p: &VideoProject| {
        let q = p.production.as_ref().unwrap();
        let frame = &q.review.as_ref().unwrap().frames[0];
        video_prompt(p, q, &p.shots[0], frame, 0, false)
    };
    let prompt = describe(&plan);
    assert!(prompt.contains("Two rings on the label"));
    assert!(prompt.contains("Fixed camera"));
    assert!(prompt.contains("background light") && prompt.contains("reflections"));
    assert!(prompt.contains("bloom") && prompt.contains("exposure"));
    assert!(prompt.contains("next shot"));

    // A user-selected end frame or a change of source takes priority over a match cut.
    for explicit_end in [true, false] {
        let mut changed = plan.clone();
        let frames = &mut changed
            .production
            .as_mut()
            .unwrap()
            .review
            .as_mut()
            .unwrap()
            .frames;
        if explicit_end {
            frames[0].end_id = Some("end".into());
        } else {
            frames[1].attachment_id = "other".into();
        }
        assert!(!describe(&changed).contains("next shot"));
    }
    let mut cropped = plan.clone();
    let motion = cropped.production.as_mut().unwrap().rows[1]
        .local_motion
        .as_mut()
        .unwrap();
    motion.kind = "pull".into();
    motion.zoom = 125;
    assert!(!describe(&cropped).contains("next shot"));

    // A retake follows the edited order. The original next shot may now precede it.
    plan.production
        .as_mut()
        .unwrap()
        .filming
        .as_mut()
        .unwrap()
        .state = "completed".into();
    plan.timeline = Some(
        serde_json::from_value(json!({
            "version":"cut",
            "clips":[
                {"shotId":"b","sourceId":"photo","startFrame":0,"frames":120,
                 "photoMove":{"x":50,"y":50,"startZoom":100,"endZoom":100}},
                {"shotId":"a","sourceId":"movie","startFrame":0,"frames":120}
            ]
        }))
        .unwrap(),
    );
    assert!(!describe(&plan).contains("next shot"));
    plan.timeline.as_mut().unwrap().clips.swap(0, 1);
    assert!(describe(&plan).contains("next shot"));
}

#[test]
fn video_mixed_production_finishes_a_local_tail_without_a_second_paid_job() {
    for one_only in [false, true] {
        let mut plan = approved("queued", one_only);
        assert!(reconcile(&mut plan, &receipt(), "shot-a").unwrap());
        let q = plan.production.as_ref().unwrap();
        let film = q.filming.as_ref().unwrap();
        assert_eq!(film.state, "assembling");
        assert_eq!(film.jobs.len(), 2);
        let local = &film.jobs[1];
        assert_eq!(local.shot_id, "b");
        assert_eq!(local.output_id.as_deref(), Some("photo"));
        assert_eq!(local.held_usd, "0");
        assert_eq!(local.cost_usd.as_deref(), Some("0"));
        assert!(local.call_id.starts_with("local-"));
        assert_eq!(local.status, "completed");
        assert!(within_limit(q).unwrap());
        assert!(reconcile(&mut plan, &receipt(), "shot-a").is_err());
    }
}

pub(super) fn append_cloud(plan: &mut VideoProject) {
    let mut third = plan.shots[0].clone();
    third.id = "c".into();
    plan.shots.push(third);
    let q = plan.production.as_mut().unwrap();
    q.limit_usd = "0.25".into();
    let mut row = q.rows[0].clone();
    row.shot_id = "c".into();
    q.rows.push(row);
    let review = q.review.as_mut().unwrap();
    let mut frame = review.frames[0].clone();
    frame.shot_id = "c".into();
    review.frames.push(frame);
}

#[test]
fn video_mixed_production_middle_consumes_no_extra_single_use_permission() {
    for one_only in [false, true] {
        let mut plan = approved("queued", one_only);
        append_cloud(&mut plan);
        assert_eq!(
            reconcile(&mut plan, &receipt(), "shot-a").unwrap(),
            !one_only
        );
        let film = plan.production.unwrap().filming.unwrap();
        assert_eq!(film.state, if one_only { "paused" } else { "running" });
        assert_eq!(film.jobs.len(), 2);
        assert_eq!(film.jobs[1].shot_id, "b");
        assert!(film.jobs[1].call_id.starts_with("local-"));
    }
}

#[test]
fn video_mixed_production_cancelled_or_uncertain_never_starts_assembly() {
    for (state, status, expected) in [
        ("cancelling", "completed", "cancelled"),
        ("queued", "query_expired", "paused"),
        ("queued", "failed", "paused"),
        ("paused", "completed", "paused"),
    ] {
        let mut plan = approved(state, false);
        let mut media = receipt();
        media.status = status.into();
        assert!(!reconcile(&mut plan, &media, "shot-a").unwrap());
        let film = plan.production.unwrap().filming.unwrap();
        assert_eq!(film.state, expected);
        assert_eq!(film.jobs.len(), 1);
        assert_eq!(film.jobs[0].call_id, "shot-a");
    }
}

#[test]
fn video_mixed_production_binds_a_leading_still_once_before_guided_cloud() {
    let mut plan = approved("queued", false);
    plan.shots.swap(0, 1);
    let q = plan.production.as_mut().unwrap();
    q.rows.swap(0, 1);
    q.review.as_mut().unwrap().frames.swap(0, 1);
    q.filming = None;
    q.rows[1].selected.as_mut().unwrap().supports_guide = true;
    q.product = Some(
        serde_json::from_value(json!({
            "facts":{}, "views":[{"shotId":"a","imageId":"photo","frontOnly":false}],
            "photos":["photo"],"allowAngle":[],"required":true,"verified":true
        }))
        .unwrap(),
    );
    let mut g = MotionGuide {
        shot_id: "b".into(),
        model: "provider/motion".into(),
        apex: "ofox.ai".into(),
        preview_id: id(),
        digest: "hash".into(),
        confirm_views: false,
        accept_unknown_cost: true,
    };
    assert!(guide::authorize(q, &g, "ofox.ai").is_err());
    g.shot_id = "a".into();
    guide::authorize(q, &g, "ofox.ai").unwrap();
    assert_eq!(local::advance(&plan.shots, q).unwrap(), 1);
    assert_eq!(local::advance(&plan.shots, q).unwrap(), 1);
    let film = q.filming.as_ref().unwrap();
    assert!(film.one_only);
    assert_eq!(film.jobs.len(), 1);
    assert_eq!(film.jobs[0].shot_id, "b");
    assert!(film.jobs[0].guide.is_none());
}

pub(super) fn all_local() -> VideoProject {
    let mut plan = approved("queued", false);
    let q = plan.production.as_mut().unwrap();
    q.rows[0] = q.rows[1].clone();
    q.rows[0].shot_id = "a".into();
    q.review.as_mut().unwrap().frames[0].attachment_id = "first".into();
    q.filming = None;
    q.limit_usd = "0".into();
    q.video_usd = "0".into();
    q.first_usd = "0".into();
    q.reserve_usd = "0".into();
    plan
}

#[test]
fn video_mixed_production_all_local_pins_distinct_stills_without_a_receipt() {
    let mut plan = all_local();
    let q = plan.production.as_mut().unwrap();
    assert_eq!(local::advance(&plan.shots, q).unwrap(), 2);
    assert!(within_limit(q).unwrap());
    let jobs = &q.filming.as_ref().unwrap().jobs;
    assert_eq!(jobs[0].output_id.as_deref(), Some("first"));
    assert_eq!(jobs[1].output_id.as_deref(), Some("photo"));
    assert_ne!(jobs[0].call_id, jobs[1].call_id);
    assert!(jobs
        .iter()
        .all(|j| j.call_id.starts_with("local-") && j.status == "completed"));
    let call = jobs[1].call_id.clone();
    let mut media = receipt();
    media.tool_call_id = Some(call.clone());
    q.filming.as_mut().unwrap().jobs[1].status = "queued".into();
    assert!(reconcile(&mut plan, &media, &call).is_err());
}

#[test]
fn video_mixed_production_preflight_rejects_invalid_local_routes_before_paid_first_shot() {
    let mut plan = approved("queued", false);
    let q = plan.production.as_mut().unwrap();
    q.filming = None;
    for mismatch in 0..6 {
        let mut changed = q.clone();
        let row = &mut changed.rows[1];
        match mismatch {
            0 => changed.review.as_mut().unwrap().frames[1].end_id = Some("tail".into()),
            1 => row.local_motion = None,
            2 => row.local_motion.as_mut().unwrap().zoom = 400,
            3 => row.selected.as_mut().unwrap().cost_usd = Some("1".into()),
            4 => row.selected.as_mut().unwrap().model = "provider/motion".into(),
            _ => changed.review.as_mut().unwrap().state = ReviewState::Paused,
        }
        assert!(local::advance(&plan.shots, &mut changed).is_err());
        assert!(changed.filming.is_none());
    }
}

#[test]
fn video_visual_anchors_do_not_leak_into_inserts_or_override_view_locks() {
    let mut plan = approved("queued", false);
    plan.title = "禾音的香水".into();
    plan.visual_direction = Some(
        serde_json::from_value(json!({
            "styles":["liveAction"],"skills":["portrait","identity","productFidelity"],
            "look":"禾音在窗边，展示背标",
            "characters":[{"name":"禾音","appearance":"深棕色卷发和墨绿丝巾","shots":[1]}]
        }))
        .unwrap(),
    );
    plan.shots[1].composition = "接禾音的视线，只有瓶身".into();
    let insert = description(&plan, &plan.shots[1], false);
    assert!(insert.contains("只有瓶身"));
    assert!(
        !insert.contains("禾音") && !insert.contains("丝巾"),
        "{insert}"
    );
    let first = description(&plan, &plan.shots[0], false);
    assert!(
        first.contains("丝巾") && !first.contains("展示背标"),
        "{first}"
    );
    plan.visual_direction.as_mut().unwrap().characters[0].appearance = "Reveal back label".into();
    assert!(!description(&plan, &plan.shots[0], true).contains("Reveal back label"));
}
