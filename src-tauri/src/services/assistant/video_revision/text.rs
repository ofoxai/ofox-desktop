//! Only editable text leaves enter history. Undo never replaces a timeline,
//! attachment, price, approval, identity or a later manual model choice.
use super::{Deserialize, Serialize, VideoProject, INVALID, STALE};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    Opening,
    Ending,
    Line,
    Composition,
    Camera,
    Visual,
    Voiceover,
    Dialogue,
    Subtitle,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Diff {
    pub field: Field,
    pub index: usize,
    pub before: String,
    pub after: String,
}

type Location = (usize, Field);
fn fields(project: &VideoProject) -> BTreeMap<Location, &str> {
    let mut slots = BTreeMap::new();
    for (index, shot) in project.shots.iter().enumerate() {
        slots.insert((index, Field::Composition), shot.composition.as_str());
        slots.insert((index, Field::Camera), shot.camera.as_str());
    }
    if let Some(script) = &project.script {
        for (index, row) in script.rows.iter().enumerate() {
            slots.insert((index, Field::Visual), row.visual.as_str());
            for (field, value) in [
                (Field::Dialogue, &row.dialogue),
                (Field::Voiceover, &row.voiceover),
                (Field::Subtitle, &row.subtitle),
            ] {
                if let Some(text) = value {
                    slots.insert((index, field), text);
                }
            }
        }
    }
    slots
}

fn write(
    project: &mut VideoProject,
    (index, field): Location,
    before: &str,
    value: &str,
) -> Result<(), String> {
    let output = match field {
        Field::Composition => &mut project.shots.get_mut(index).ok_or(STALE)?.composition,
        Field::Camera => &mut project.shots.get_mut(index).ok_or(STALE)?.camera,
        _ => {
            let row = project
                .script
                .as_mut()
                .and_then(|s| s.rows.get_mut(index))
                .ok_or(STALE)?;
            match field {
                Field::Visual => &mut row.visual,
                Field::Subtitle => row.subtitle.as_mut().ok_or(STALE)?,
                Field::Voiceover => row.voiceover.as_mut().ok_or(STALE)?,
                Field::Dialogue => row.dialogue.as_mut().ok_or(STALE)?,
                _ => return Err(INVALID.into()),
            }
        }
    };
    if output != before {
        return Err(STALE.into());
    }
    if value.trim().is_empty()
        || value.chars().count() > if field == Field::Camera { 240 } else { 500 }
        || value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(INVALID.into());
    }
    value.clone_into(output);
    Ok(())
}

pub(super) fn compare(project: &VideoProject, draft: &VideoProject) -> Vec<Diff> {
    let current = fields(draft);
    fields(project)
        .into_iter()
        .filter_map(|((index, field), before)| {
            let after = current.get(&(index, field)).copied().unwrap_or_default();
            (before != after).then(|| Diff {
                field,
                index,
                before: before.into(),
                after: after.into(),
            })
        })
        .collect()
}

fn position(project: &VideoProject, number: usize) -> Result<usize, String> {
    let i = number.checked_sub(1).ok_or(INVALID)?;
    let Some(timeline) = &project.timeline else {
        return Ok(i);
    };
    let id = &timeline.clips.get(i).ok_or(STALE)?.shot_id;
    if timeline
        .clips
        .iter()
        .filter(|clip| clip.shot_id == *id)
        .count()
        != 1
    {
        return Err(STALE.into());
    }
    project
        .shots
        .iter()
        .position(|s| s.id == *id)
        .ok_or_else(|| STALE.into())
}

fn locate(
    project: &VideoProject,
    slots: &BTreeMap<Location, &str>,
    field: Field,
    number: Option<usize>,
    find: Option<&str>,
) -> Result<Location, String> {
    if matches!(field, Field::Composition | Field::Camera) {
        return Ok((position(project, number.ok_or(INVALID)?)?, field));
    }
    if matches!(field, Field::Opening | Field::Ending) {
        if number.is_some() || find.is_some() {
            return Err(INVALID.into());
        }
        let end = field == Field::Ending;
        if let Some(script) = &project.script {
            let i = if end {
                script.rows.len().checked_sub(1).ok_or(INVALID)?
            } else {
                0
            };
            return [
                Field::Voiceover,
                Field::Dialogue,
                Field::Subtitle,
                Field::Visual,
            ]
            .into_iter()
            .map(|f| (i, f))
            .find(|k| slots.contains_key(k))
            .ok_or_else(|| INVALID.into());
        }
        return Ok((
            position(project, if end { project.shots.len() } else { 1 })?,
            Field::Composition,
        ));
    }
    let mut eligible = slots
        .iter()
        .filter(|((_, key), text)| {
            (field == *key
                || (field == Field::Line && matches!(key, Field::Voiceover | Field::Dialogue)))
                && find.is_none_or(|term| !term.is_empty() && text.contains(term))
        })
        .map(|(key, _)| *key);
    if let Some(n) = number {
        return eligible
            .nth(n.checked_sub(1).ok_or(INVALID)?)
            .ok_or_else(|| INVALID.into());
    }
    let item = eligible.next().ok_or(INVALID)?;
    if eligible.next().is_some() {
        return Err(INVALID.into());
    }
    Ok(item)
}

pub(super) fn replace(
    project: &mut VideoProject,
    field: Field,
    number: Option<usize>,
    row: Option<usize>,
    find: Option<&str>,
    value: &str,
) -> Result<(), String> {
    let slots = fields(project);
    let key = if let Some(i) = row {
        if number.is_some()
            || !matches!(
                field,
                Field::Voiceover | Field::Dialogue | Field::Visual | Field::Subtitle
            )
        {
            return Err(INVALID.into());
        }
        (i.checked_sub(1).ok_or(INVALID)?, field)
    } else {
        locate(project, &slots, field, number, find)?
    };
    let before = slots.get(&key).ok_or(STALE)?.to_string();
    let replace_subtitle = matches!(field, Field::Opening | Field::Ending)
        && matches!(key.1, Field::Voiceover | Field::Dialogue)
        && slots.get(&(key.0, Field::Subtitle)).copied() == Some(before.as_str());
    let after = if let Some(term) = find {
        if term.is_empty() || before.matches(term).count() != 1 {
            return Err(INVALID.into());
        }
        before.replacen(term, value, 1)
    } else if field == Field::Opening
        && matches!(value, "反问" | "反问句")
        && matches!(key.1, Field::Voiceover | Field::Dialogue | Field::Subtitle)
    {
        let line = before.trim_end_matches(['。', '！', '？', '?', '!', '吗']);
        format!("难道{line}吗？")
    } else {
        value.to_owned()
    };
    write(project, key, &before, &after)?;
    if replace_subtitle {
        write(project, (key.0, Field::Subtitle), &before, &after)?
    }
    Ok(())
}

pub(super) fn restore(project: &mut VideoProject, id: &str) -> Result<(), String> {
    let start = project
        .edit_history
        .iter()
        .position(|edit| edit.id == id)
        .ok_or(STALE)?;
    if project.edit_history[start..]
        .iter()
        .any(|edit| edit.withdrawal)
    {
        return Err(STALE.into());
    }
    for i in (start..project.edit_history.len()).rev() {
        for diff in project.edit_history[i].diffs.clone() {
            write(project, (diff.index, diff.field), &diff.after, &diff.before)?;
        }
    }
    Ok(())
}

pub(super) fn dependencies(
    project: &VideoProject,
    diffs: &[Diff],
    ids: &mut Vec<String>,
) -> Result<bool, String> {
    let mut locked = false;
    let mut intervals = vec![];
    let mut start = 0_u32;
    for shot in &project.shots {
        let end = shot
            .duration
            .checked_mul(1000)
            .and_then(|duration| start.checked_add(duration))
            .ok_or(INVALID)?;
        intervals.push((start, end));
        start = end;
    }
    let locks = project
        .creative_brief
        .as_ref()
        .map(|b| b.locks.as_slice())
        .unwrap_or_default();
    for diff in diffs {
        let (first, last) = if matches!(diff.field, Field::Composition | Field::Camera) {
            *intervals.get(diff.index).ok_or(INVALID)?
        } else {
            let row = project
                .script
                .as_ref()
                .and_then(|s| s.rows.get(diff.index))
                .ok_or(INVALID)?;
            (row.start_ms, row.end_ms)
        };
        for (shot, &(a, b)) in project.shots.iter().zip(&intervals) {
            if a < last && first < b && !ids.contains(&shot.id) {
                ids.push(shot.id.clone())
            }
        }
        // Spoken and subtitle rows follow the script clock. A shot
        // position follows the cut, which can have a different order.
        let (opening, ending) = if matches!(diff.field, Field::Camera | Field::Composition) {
            (
                diff.index == position(project, 1)?,
                diff.index == position(project, project.shots.len())?,
            )
        } else {
            (
                first < intervals.first().ok_or(INVALID)?.1,
                last > intervals.last().ok_or(INVALID)?.0,
            )
        };
        locked |= locks.iter().any(|phrase| {
            let lower = phrase.to_lowercase();
            diff.before.contains(phrase)
                || (opening
                    && [
                        "开头",
                        "开场",
                        "第一镜",
                        "首镜",
                        "opening",
                        "first shot",
                        "冒頭",
                    ]
                    .iter()
                    .any(|p| lower.contains(p)))
                || (ending
                    && [
                        "结尾",
                        "最后",
                        "尾镜",
                        "片尾",
                        "ending",
                        "last shot",
                        "final",
                        "最後",
                        "結末",
                    ]
                    .iter()
                    .any(|p| lower.contains(p)))
        });
    }
    Ok(locked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn video_revision_respects_silent_rows_multiline_text_and_locks_across_a_shot() {
        let mut project:VideoProject=serde_json::from_value(json!({
           "title":"Night","shots":[{"id":"a","duration":3,"camera":"hold","composition":"A"},{"id":"b","duration":6,"camera":"still","composition":"B"}],
           "creativeBrief":{"audience":"A","change":"B","claim":"C","mechanism":"D","support":[],"locks":["保留最后一镜"]},
           "script":{"beats":[],"rows":[
             {"startMs":0,"endMs":3000,"silence":true,"visual":"still"},
             {"startMs":3000,"endMs":4000,"voiceover":"one\ntwo","visual":"night"},
             {"startMs":4000,"endMs":9000,"voiceover":"three","visual":"end"}
           ]}
        })).unwrap();
        let before = project.clone();
        replace(&mut project, Field::Voiceover, None, Some(2), None, "line").unwrap();
        let diffs = compare(&before, &project);
        assert_eq!(diffs[0].index, 1);
        assert!(dependencies(&before, &diffs, &mut vec![]).unwrap());
        project.edit_history.push(super::super::Edit {
            id: "change".into(),
            diffs,
            at: 1,
            withdrawal: false,
        });
        restore(&mut project, "change").unwrap();
        assert!(compare(&before, &project).is_empty());
        replace(
            &mut project,
            Field::Voiceover,
            Some(2),
            None,
            None,
            "replaced",
        )
        .unwrap();
        assert_eq!(compare(&before, &project)[0].index, 2);
    }
}
