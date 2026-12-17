//! Optional Ofox narration. Only a character-priced model with a usable WAV
//! response can be priced before the two production reviews.
use super::{amount, money, Budget, Model, VideoProject, INVALID, STALE};
use crate::services::assistant::{catalog::Kind, speech};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Narrator {
    model: String,
    voice: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Script {
    pub text: String,
    pub model: String,
    pub voice: String,
    pub language: String,
    pub offset_ms: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Narration {
    pub script: Script,
    pub estimate_usd: String,
    pub status: String,
    pub call_id: Option<String>,
    pub cost_usd: Option<String>,
    pub output_id: Option<String>,
    pub duration_ms: Option<u64>,
}

pub(super) fn speakers(models: &[Model]) -> Vec<Narrator> {
    models
        .iter()
        .filter_map(|m| {
            let caps = m.audio.as_ref()?;
            if m.kind != Kind::Speech
                || !caps.language
                || !caps.response_formats.iter().any(|f| f == "wav")
                || speech::estimate(m, "A").is_none()
            {
                return None;
            }
            Some(Narrator {
                model: m.id.clone(),
                voice: caps.suggested_voices.first()?.clone(),
            })
        })
        .collect()
}

impl Script {
    pub(in crate::services::assistant) fn quote(
        &self,
        models: &[Model],
        project: &VideoProject,
    ) -> Result<Narration, String> {
        let duration = project
            .shots
            .iter()
            .map(|s| u64::from(s.duration) * 1000)
            .sum::<u64>();
        if super::super::video_revision::withdrawal::contains(&self.text, &project.withdrawn)
            || self.text.trim() != self.text
            || self.text.is_empty()
            || self.text.chars().count() > speech::MAX_INPUT_CHARS
            || self.text.chars().any(|c| c.is_control() && c != '\n')
            || crate::redact::scrub(&self.text) != self.text
            || self.voice.len() != 20
            || !self.voice.as_bytes().iter().all(u8::is_ascii_alphanumeric)
            || !matches!(self.language.as_str(), "en" | "zh" | "ja")
            || u64::from(self.offset_ms) >= duration
            || !speakers(models).iter().any(|s| s.model == self.model)
        {
            return Err(INVALID.into());
        }
        let model = models.iter().find(|m| m.id == self.model).ok_or(INVALID)?;
        let estimate = speech::estimate(model, &self.text).ok_or(INVALID)?;
        Ok(Narration {
            script: self.clone(),
            estimate_usd: money(amount(&estimate)?),
            status: "planned".into(),
            call_id: None,
            cost_usd: None,
            output_id: None,
            duration_ms: None,
        })
    }
}

pub(in crate::services::assistant) fn reserved(q: &Budget) -> Result<Decimal, String> {
    match q.narration.as_ref() {
        None => Ok(Decimal::ZERO),
        Some(n) => match n.status.as_str() {
            "planned" | "submitting" => amount(&n.estimate_usd),
            "completed" | "tooLong" | "failed" => amount(n.cost_usd.as_deref().ok_or(STALE)?),
            _ => Err(STALE.into()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::assistant::catalog::{parse_models, Source};
    use serde_json::json;
    #[test]
    fn video_narration_only_prices_confirmable_voices_and_valid_scripts() {
        let models = parse_models(
            json!({"data":[{"id":"elevenlabs/eleven_v4","supported_endpoints":["audio/speech"],"pricing":{"input_text_per_character":"0.0002"}},{"id":"google/gemini-2.5-flash-tts","supported_endpoints":["audio/speech"],"pricing":{"prompt":"0.000001","output_audio":"0.0001"}}]}),
            Source::V1,
        );
        let project:VideoProject=serde_json::from_value(json!({"title":"Glass","shots":[{"id":"s","duration":5,"sellingPoint":"Clear","composition":"Front","camera":"hold"}]})).unwrap();
        let people = speakers(&models);
        assert_eq!(people.len(), 1);
        let valid = json!({"text":"晨光☀","language":"zh","model":people[0].model,"voice":people[0].voice,"offsetMs":0});
        let quote = |v| {
            serde_json::from_value::<Script>(v)
                .map_err(|_| INVALID.to_owned())?
                .quote(&models, &project)
        };
        assert_eq!(quote(valid.clone()).unwrap().estimate_usd, "0.0006");
        let mut withdrawn = project.clone();
        withdrawn.withdrawn.push("晨光".into());
        let repeated: Script = serde_json::from_value(valid.clone()).unwrap();
        assert!(repeated.quote(&models, &withdrawn).is_err());
        for (key, value) in [
            ("voice", json!("wrong")),
            ("language", json!("rr")),
            ("model", json!("google/gemini-2.5-flash-tts")),
            ("text", json!(" ")),
            ("offsetMs", json!(5000)),
            ("status", json!("approved")),
            ("estimateUsd", json!("0")),
        ] {
            let mut bad = valid.clone();
            bad[key] = value;
            assert!(quote(bad).is_err(), "{key}");
        }
    }
}
