//! A matching duration does not bind an export to this exact cut.
use serde_json::Value;
pub fn matches(stored: &Value, current: &Value) -> bool {
    ["sourceIds", "clips", "mix", "framing", "layer"]
        .iter()
        .all(|key| stored.get(key).is_some_and(|v| Some(v) == current.get(key)))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn video_quality_requires_the_published_cut_with_the_same_sources_trims_and_mix() {
        let original = json!({"sourceIds":["a","a"],"clips":[{"shotId":"1","startFrame":3,"frames":12},{"shotId":"2","startFrame":0,"frames":12}],"mix":{"level":90},"framing":"portrait","layer":null});
        assert!(matches(&original, &original));
        for edit in ["reorder", "trim", "mix", "layer", "framing", "source"] {
            let mut other = original.clone();
            match edit {
                "reorder" => other["clips"].as_array_mut().unwrap().swap(0, 1),
                "trim" => other["clips"][0]["startFrame"] = json!(0),
                "mix" => other["mix"]["level"] = json!(85),
                "layer" => other["layer"] = json!("caption"),
                "framing" => other["framing"] = json!("square"),
                _ => other["sourceIds"][1] = json!("b"),
            }
            assert!(!matches(&original, &other), "{edit}");
        }
    }
}
