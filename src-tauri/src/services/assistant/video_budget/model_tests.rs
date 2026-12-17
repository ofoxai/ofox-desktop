use super::*;
use crate::services::assistant::catalog::{parse_models, Source};
use serde_json::json;

const MINI: &str = "bytedance/seedance-2.0-mini";
const FAST: &str = "bytedance/seedance-2.0-fast";
const LABELED: &str = "Seedance 2.0 Mini (bytedance/seedance-2.0-mini)";

fn videos() -> Vec<Model> {
    let video = |id: &str, name: &str| {
        json!({"id":id, "name":name, "supported_endpoints":["/v1/videos"],
            "architecture":{"output_modalities":["video"]},
            "video_attributes":{"modes":["i2v"],"resolutions":["480p"],
                "min_duration_seconds":4,"max_duration_seconds":15,"aspect_ratios":["9:16"]}})
    };
    parse_models(
        json!({"data":[
            video(FAST, "ByteDance: Seedance 2.0 Fast"),
            video(MINI, "ByteDance: Seedance 2.0 Mini")
        ]}),
        Source::V1,
    )
}

fn project(requested: &str) -> VideoProject {
    let pic = id();
    serde_json::from_value(json!({
        "title":"Test","inputIds":[pic],"defaults":{"model": FAST},
        "shots":[{"id":"s","duration":5,"model":requested,
            "resolution":"480p","aspectRatio":"9:16","generateAudio":false,
            "composition":"front","camera":"fixed"}]
    }))
    .unwrap()
}

fn quote(models: &[Model], project: &VideoProject, action: Action) -> Budget {
    let rate = |price: &str| {
        json!({"provider_cards":[{"pricing":{"video_pricing":{
            "tiers":[{"resolution":"480p","input_type":"t2v","price":price}]}}}]})
    };
    calculate(
        models,
        &HashMap::from([(FAST.into(), rate("0.01")), (MINI.into(), rate("0.0176"))]),
        project,
        &materials::Plan {
            first_frame: Some(project.input_ids[0].clone()),
            ..Default::default()
        },
        Some(Decimal::ZERO),
        &action,
    )
    .unwrap()
}

#[test]
fn video_labeled_model_quotes_the_named_shot_over_a_cheaper_default() {
    let models = videos();
    for text in [
        LABELED,
        "Seedance 2.0 Mini（bytedance/seedance-2.0-mini）",
        " ByteDance: Seedance 2.0 Mini ( bytedance/seedance-2.0-mini ) ",
    ] {
        let budget = quote(&models, &project(text), Action::Quote);
        let row = &budget.rows[0];
        assert_eq!(row.issue, None, "{text}");
        assert_eq!(row.selected.as_ref().unwrap().model, MINI);
        assert_eq!(budget.video_usd, "0.088");
        assert!(budget.complete);
    }
}

#[test]
fn video_labeled_model_reopens_old_projects_and_sends_only_the_id_to_the_tool() {
    let models = videos();
    let mut p = project(LABELED);
    p.production = Some(quote(&[], &p, Action::Quote));
    let reviewed = quote(&models, &p, Action::Refresh);
    let choice = reviewed.rows[0].selected.as_ref().unwrap();
    assert_eq!(choice.model, MINI);
    let tool = |name| media_tools::pick_model(&models, Kind::Video, Some(name), Some(FAST));
    assert_eq!(tool(&choice.model).unwrap().id, MINI);
    assert!(tool(LABELED).is_err());

    p.production = Some(reviewed);
    let route = |motion| Action::Route {
        shot_id: "s".into(),
        motion,
    };
    let still = LocalMotion {
        kind: "still".into(),
        zoom: 100,
        x: 50,
        y: 50,
    };
    p.production = Some(quote(&models, &p, route(Some(still))));
    assert_eq!(p.production.as_ref().unwrap().video_usd, "0");
    let restored = quote(&models, &p, route(None));
    assert_eq!(restored.video_usd, "0.088");
    assert_eq!(restored.rows[0].selected.as_ref().unwrap().model, MINI);
}

#[test]
fn video_labeled_model_never_guesses_an_alternative_or_price() {
    let models = videos();
    for text in [
        "Seedance 2.0 Fast (bytedance/seedance-2.0-mini)",
        "Seedance 2.0 Mini (gone/seedance-2.0-mini)",
        "Seedance 2.0 Mini (seedance-2.0-mini)",
        "Mini (bytedance/seedance-2.0-mini)",
        "Seedance 2.0 Mini (bytedance/seedance-2.0-mini）",
        "Seedance 2.0 Mini (bytedance/seedance-2.0-mini) or fast",
    ] {
        let budget = quote(&models, &project(text), Action::Quote);
        let row = &budget.rows[0];
        assert_eq!(row.issue.as_deref(), Some("model"), "{text}");
        assert_eq!(row.requested_model.as_deref(), Some(text));
        assert!(row.selected.is_none() && !budget.complete);
        assert!(media_tools::pick_model(&models, Kind::Video, Some(text), Some(FAST)).is_err());
    }
}

#[test]
fn video_labeled_model_requires_a_unique_video_id_even_when_labels_collide() {
    let mut models = videos();
    let mut other = models[1].clone();
    other.id = "other/seedance-2.0-mini".into();
    models.insert(0, other);
    assert!(check_model(&models, "Seedance 2.0 Mini").is_none());
    assert_eq!(check_model(&models, LABELED).unwrap().id, MINI);
    models[0].id = MINI.into();
    assert!(check_model(&models, LABELED).is_none());
    models[0].kind = Kind::Image;
    models[2].kind = Kind::Image;
    assert!(check_model(&models, LABELED).is_none());
}

#[test]
fn video_labeled_model_preserves_parameter_checks_and_an_explicit_override() {
    let models = videos();
    let mut p = project(LABELED);
    p.shots[0].resolution = Some("1080p".into());
    let invalid = quote(&models, &p, Action::Quote);
    assert_eq!(invalid.rows[0].issue.as_deref(), Some("parameters"));
    assert!(!invalid.complete);

    p.shots[0].resolution = Some("480p".into());
    p.production = Some(quote(&models, &p, Action::Quote));
    p.production = Some(quote(
        &models,
        &p,
        Action::Switch {
            shot_id: "s".into(),
            model: FAST.into(),
        },
    ));
    let updated = quote(&models, &p, Action::Refresh);
    assert_eq!(updated.rows[0].selected.as_ref().unwrap().model, FAST);
    assert_eq!(updated.video_usd, "0.05");
}
