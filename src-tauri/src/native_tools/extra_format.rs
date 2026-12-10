use serde_json::{Map, Value};
use toml_edit::{DocumentMut, Item, TableLike};

use super::common::Format;

pub(super) fn parse_toml(text: &str) -> Result<Value, String> {
    let parsed = toml::from_str::<toml::Value>(text).map_err(|_| "Invalid agent TOML")?;
    serde_json::to_value(parsed).map_err(|_| "Invalid agent TOML".into())
}

pub(super) fn render_toml(text: &str, before: &Value, after: &Value) -> Result<String, String> {
    let mut doc = text
        .parse::<DocumentMut>()
        .map_err(|_| "Invalid agent TOML")?;
    let desired = toml_edit::ser::to_document(after).map_err(|_| "Cannot encode agent TOML")?;
    patch_table(doc.as_table_mut(), desired.as_table(), before, after)?;
    Ok(doc.to_string())
}

fn patch_table(
    current: &mut dyn TableLike,
    desired: &dyn TableLike,
    before: &Value,
    after: &Value,
) -> Result<(), String> {
    if let Some(keys) = before.as_object() {
        for key in keys.keys().filter(|key| after.get(*key).is_none()) {
            current.remove(key);
        }
    }
    for (key, next) in after.as_object().ok_or("Invalid agent TOML table")? {
        let old = before.get(key).unwrap_or(&Value::Null);
        if old == next {
            continue;
        }
        let item = desired.get(key).ok_or("Missing agent TOML value")?;
        if let (Some(live), Some(wanted)) = (
            current.get_mut(key).and_then(Item::as_table_like_mut),
            item.as_table_like(),
        ) {
            patch_table(live, wanted, old, next)?;
        } else {
            current.insert(key, item.clone());
        }
    }
    Ok(())
}

fn registry_fields(format: Format) -> &'static [&'static str] {
    match format {
        Format::ClaudeMeta => &["entries"],
        Format::CopilotRegistry => &["providers", "models"],
        _ => &[],
    }
}

fn row_id(field: &str, row: &Value) -> Option<String> {
    let field_value = |key| {
        row.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    };
    Some(match field {
        "providers" => field_value("name")?.into(),
        "models" => format!("{}/{}", field_value("provider")?, field_value("id")?),
        _ => field_value("id")?.into(),
    })
}

pub(super) fn parse_registry(text: &str, format: Format) -> Result<Value, String> {
    let mut doc = super::common::parse(Some(text), Format::Json)?;
    let object = doc.as_object_mut().ok_or("Invalid agent registry")?;
    for &field in registry_fields(format) {
        let Some(value) = object.get_mut(field) else {
            continue;
        };
        let mut keyed = Map::new();
        for row in value.as_array().ok_or("Invalid agent registry list")? {
            let id = row_id(field, row).ok_or("Invalid agent registry entry")?;
            if keyed.insert(id, row.clone()).is_some() {
                return Err("Duplicate agent registry entry".into());
            }
        }
        *value = Value::Object(keyed);
    }
    Ok(doc)
}

pub(super) fn render_registry(text: &str, format: Format, after: &Value) -> Result<String, String> {
    let before = super::common::parse(Some(text), Format::Json)?;
    let mut next = after.clone();
    for &field in registry_fields(format) {
        let Some(rows) = after.get(field).and_then(Value::as_object) else {
            continue;
        };
        let mut remaining = rows.clone();
        let mut ordered = Vec::with_capacity(rows.len());
        if let Some(old) = before.get(field).and_then(Value::as_array) {
            for row in old {
                let id = row_id(field, row).ok_or("Invalid agent registry entry")?;
                if let Some(next) = remaining.remove(&id) {
                    ordered.push(next);
                }
            }
        }
        ordered.extend(remaining.into_values());
        next[field] = Value::Array(ordered);
    }
    super::common::render(text, Format::Json, &before, &next)
}
