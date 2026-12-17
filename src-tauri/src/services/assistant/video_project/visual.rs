//! Visual direction is chapter-local creative data. It cannot select a file,
//! a model or a method of production, or authorize generation.
use super::{VideoProject, INVALID};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Style {
    Anime,
    Donghua,
    LiveAction,
    Animation3d,
    Cinematic,
    Watercolor,
}

impl Style {
    fn note(&self) -> &'static str {
        match self {
            Style::Anime => "Original Japanese anime. Match line weight, cel-shadow edges and highlight shapes.",
            Style::Donghua => "Original Chinese animation. Keep the same silhouette, brush rhythm and color design.",
            Style::LiveAction => "Live action with natural textures and plausible lens perspective.",
            Style::Animation3d => "3D animation with consistent geometry, materials and key light.",
            Style::Cinematic => "Match lens perspective, contrast and motivated lighting across cuts.",
            Style::Watercolor => "Keep the same paper grain, translucent washes and pigment palette.",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Skill {
    CharacterDesign,
    Portrait,
    Acting,
    Identity,
    Lighting,
    LipSync,
    Camera,
    ProductFidelity,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Character {
    pub name: String,
    pub appearance: String,
    pub shots: Vec<usize>,
}

// The same clauses must survive both generation and the removal of a
// character record. Never turn a reference to an absent actor into staging.
pub(in crate::services::assistant) fn visible_cues(
    text: &str,
    allowed: impl Fn(&str) -> bool,
) -> Vec<&str> {
    if allowed(text) {
        return vec![text];
    }
    text.split(['，', ',', '。', '；', ';'])
        .filter(|part| !part.trim().is_empty() && allowed(part))
        .collect()
}

impl Character {
    pub(in crate::services::assistant) fn mentioned(&self, text: &str) -> bool {
        let lower = text.to_lowercase();
        [&self.name, &self.appearance].iter().any(|s| {
            let anchor = s.trim().to_lowercase();
            if anchor.bytes().all(|b| b.is_ascii_alphanumeric()) {
                lower
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|word| word == anchor)
            } else {
                lower.contains(&anchor)
            }
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VisualDirection {
    pub styles: Vec<Style>,
    pub skills: Vec<Skill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub characters: Vec<Character>,
}

fn unique<T: Eq + std::hash::Hash>(list: &[T]) -> bool {
    list.iter().collect::<HashSet<_>>().len() == list.len()
}

impl VisualDirection {
    pub(super) fn validate(&self, count: usize) -> Result<(), String> {
        let label = |s: &str, len: usize| {
            !s.trim().is_empty() && s.chars().count() <= len && !s.chars().any(char::is_control)
        };
        let mut names = HashSet::new();
        if (self.styles.is_empty() && self.skills.is_empty())
            || !unique(&self.styles)
            || !unique(&self.skills)
            || self.look.as_ref().is_some_and(|v| !label(v, 240))
            || self.characters.len() > 4
            || self.characters.iter().any(|actor| {
                !label(&actor.name, 48)
                    || !names.insert(actor.name.trim().to_lowercase())
                    || !label(&actor.appearance, 180)
                    || actor.shots.is_empty()
                    || actor.shots.len() > count
                    || !unique(&actor.shots)
                    || actor.shots.iter().any(|i| !(1..=count).contains(i))
            })
        {
            return Err(INVALID.into());
        }
        Ok(())
    }

    // Titles, concept premises and shared looks can mention an actor even
    // when the cast list is correct. Keep those lines out of cutaways.
    fn belongs(&self, number: usize, text: &str) -> bool {
        !self
            .characters
            .iter()
            .any(|actor| !actor.shots.contains(&number) && actor.mentioned(text))
    }

    // Reuse the same descriptors verbatim for keyframes, single-frame edits,
    // movie shots and retakes. Never list the rest of the cast in an insert.
    fn notes(&self, number: usize, locked: bool) -> String {
        let safe = |s: &str| !locked || super::super::video_budget::product::supported_edit(s);
        let cast: Vec<_> = self
            .characters
            .iter()
            .filter(|actor| actor.shots.contains(&number))
            .collect();
        let mut lines: Vec<&str> = self.styles.iter().map(Style::note).collect();
        if let Some(look) = self
            .look
            .as_deref()
            .filter(|s| safe(s) && self.belongs(number, s))
        {
            lines.push(look);
        }
        if !cast.is_empty() {
            lines.push("Match face proportions, hair silhouette, wardrobe and accessories across cuts. Preserve eyelines and screen direction.");
            if self.skills.contains(&Skill::Portrait) {
                lines.push("Keep catchlights, gaze, hands and skin detail natural. Hold the key light on the same side.");
            }
        } else if !self.characters.is_empty() {
            lines.push("Keep the recurring cast out of this shot.");
        }
        if self.skills.contains(&Skill::ProductFidelity) {
            lines.push("Keep the product silhouette, label and mark faithful to the supplied original. Apply the look to staging and background.");
        }
        let mut text = lines.join("\n");
        for actor in cast {
            // The cast list determines who appears. A forbidden viewpoint
            // or a shared costume can never turn an actor into an empty shot.
            if safe(&actor.name) {
                text.push('\n');
                text.push_str(&actor.name);
            }
            let appearance = if safe(&actor.appearance) {
                actor.appearance.clone()
            } else {
                actor
                    .appearance
                    .split(['，', ',', '。', '；', ';'])
                    .filter(|part| safe(part))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            if !appearance.trim().is_empty() {
                text.push_str(" — ");
                text.push_str(&appearance);
            }
        }
        text
    }
}

impl VideoProject {
    pub(in crate::services::assistant) fn matches_cast(&self, shot_id: &str, text: &str) -> bool {
        self.visual_direction.as_ref().is_none_or(|visual| {
            self.shots
                .iter()
                .position(|shot| shot.id == shot_id)
                .is_some_and(|i| visual.belongs(i + 1, text))
        })
    }

    pub(in crate::services::assistant) fn visual_notes(
        &self,
        shot_id: &str,
        imported: bool,
    ) -> Option<String> {
        let direction = self.visual_direction.as_ref()?;
        let number = self.shots.iter().position(|shot| shot.id == shot_id)? + 1;
        Some(direction.notes(number, imported || !self.standalone_script()))
            .filter(|s| !s.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn visual_direction_validates_cast_and_routes_only_its_own_appearances() {
        let mut v: VisualDirection = serde_json::from_value(json!({
            "styles":["anime","cinematic"],"skills":["identity","productFidelity"],
            "look":"amber light","characters":[
                {"name":"Nia","appearance":"blue collar","shots":[1,3]},
                {"name":"Lea","appearance":"gold cuffs","shots":[3]}]
        }))
        .unwrap();
        v.validate(3).unwrap();
        assert!(v.notes(1, false).contains("blue collar") && !v.notes(1, false).contains("Lea"));
        assert!(!v.notes(2, false).contains("Nia") && v.notes(2, false).contains("amber light"));
        assert!(
            v.notes(3, false).contains("blue collar") && v.notes(3, false).contains("gold cuffs")
        );
        for shots in [vec![], vec![0], vec![1, 1], vec![4]] {
            v.characters[0].shots = shots;
            assert!(v.validate(3).is_err());
        }
        v.characters[0].shots = vec![1, 3];
        v.characters[0].name = " lea ".into();
        assert!(v.validate(3).is_err());
        v.characters.clear();
        v.styles.push(Style::Anime);
        assert!(v.validate(3).is_err());
        assert!(serde_json::from_value::<VisualDirection>(
            json!({"styles":["anime"],"skills":[],"authorize":true})
        )
        .is_err());
    }

    #[test]
    fn visual_direction_keeps_the_cast_when_an_angle_or_costume_is_shared() {
        let mut v: VisualDirection = serde_json::from_value(json!({
            "styles":["anime"], "skills":["identity"],"look":"Lin-Mei holds the bottle",
            "characters":[
                {"name":"Lin-Mei","appearance":"蓝色校服","shots":[1,3]},
                {"name":"阿雪","appearance":"蓝色校服","shots":[2]}]
        }))
        .unwrap();
        assert!(!v.notes(2, true).contains("Lin-Mei"));
        assert!(v.notes(2, true).contains("阿雪"));
        v.characters[0].appearance = "黑色短发，发夹位于头发侧面".into();
        v.look = None;
        let shot = v.notes(1, true);
        assert!(
            shot.contains("Lin-Mei") && shot.contains("黑色短发") && !shot.contains("cast out"),
            "{shot}"
        );
    }
}
