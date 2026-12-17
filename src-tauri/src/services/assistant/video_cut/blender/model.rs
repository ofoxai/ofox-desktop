//! Local meshes retain only numeric geometry in the project. Models, names,
//! IDs and original paths are never presented to Blender as files to open.
use super::super::{attachments, Attachment, SessionRecord};
use super::{obj, Project};
use crate::config::atomic_write;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path};

pub(in crate::services::assistant::video_cut) const MIME: &str = "application/x-ofox-mesh";
const MAX_OBJ: u64 = 8 * 1024 * 1024;
const MAX_GEOMETRY: u64 = 16 * 1024 * 1024;
const INVALID: &str = "assistant_video_model_invalid";

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Model {
    pub id: String,
    pub name: String,
    vertices: usize,
    faces: usize,
    extent: [f64; 3],
    digest: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Axis {
    Y,
    Z,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Lighting {
    Studio,
    Warm,
    Rim,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Material {
    Clay,
    Steel,
    Ceramic,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Motion {
    Still,
    Drop,
    Spin,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub id: String,
    axis: Axis,
    lighting: Lighting,
    material: Material,
    motion: Motion,
}

fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let (file, size) = attachments::open_written(path, limit).map_err(|_| INVALID)?;
    let mut data = vec![];
    file.take(size + 1)
        .read_to_end(&mut data)
        .map_err(|_| INVALID)?;
    if data.len() as u64 != size || size == 0 {
        return Err(INVALID.into());
    }
    Ok(data)
}

impl Model {
    pub(in crate::services::assistant::video_cut) fn import(
        path: &Path,
    ) -> Result<(Self, Vec<u8>), String> {
        let src = read(path, MAX_OBJ)?;
        let mesh = obj::parse(&src).ok_or(INVALID)?;
        let bytes = serde_json::to_vec(&(&mesh.vertices, &mesh.faces)).map_err(|_| INVALID)?;
        if bytes.len() as u64 > MAX_GEOMETRY {
            return Err(INVALID.into());
        }
        let name = path.file_name().and_then(|s| s.to_str()).ok_or(INVALID)?;
        let metadata = Self {
            id: super::super::id(),
            name: attachments::clean_name(&crate::redact::scrub(name)),
            vertices: mesh.vertices.len(),
            faces: mesh.faces.len(),
            extent: mesh.extent,
            digest: format!("{:x}", Sha256::digest(&bytes)),
        };
        Ok((metadata, bytes))
    }
    pub(in crate::services::assistant::video_cut) fn from_file(
        file: &Attachment,
        record: &SessionRecord,
        mid: &str,
    ) -> Option<Self> {
        if file.origin.as_deref() != Some("video-input")
            || file.mime_type != MIME
            || file.source_message_id.as_deref() != Some(mid)
            || !record
                .messages
                .iter()
                .any(|m| m.id == mid && m.attachments.iter().any(|a| a.id == file.id))
        {
            return None;
        }
        let model = Self::deserialize(file.details.as_ref()?.get("videoModel")?).ok()?;
        (file.id == model.id && file.name == model.name).then_some(model)
    }
}

impl Settings {
    pub(super) fn spins(&self) -> bool {
        matches!(self.motion, Motion::Spin)
    }

    pub(super) fn scene(&self) -> serde_json::Value {
        serde_json::json!({"axis":self.axis,"lighting":self.lighting,"material":self.material,"motion":self.motion})
    }
    pub(super) fn prepare(
        &self,
        project: &Project,
        record: &SessionRecord,
        dir: &Path,
    ) -> Result<(), String> {
        let model = project
            .collect(record)?
            .models
            .into_iter()
            .find(|m| m.id == self.id)
            .ok_or(INVALID)?;
        let root = project.store.attachment_root(&project.scope.session_id)?;
        let bytes = read(&root.join(model.id), MAX_GEOMETRY)?;
        // A restored record and its attachment can both be corrupt. A digest
        // detects drift but never replaces validating the numeric payload.
        if format!("{:x}", Sha256::digest(&bytes)) != model.digest
            || bytes.iter().filter(|b| **b == b'[').count() > obj::VERTICES + obj::FACES + 3
            || bytes.iter().filter(|b| **b == b',').count() > obj::VERTICES * 3 + obj::FACES * 4
        {
            return Err(INVALID.into());
        }
        let (vertices, faces) = serde_json::from_slice::<(Vec<[f64; 3]>, Vec<Vec<usize>>)>(&bytes)
            .map_err(|_| INVALID)?;
        if vertices.len() != model.vertices || faces.len() != model.faces {
            return Err(INVALID.into());
        }
        let mesh = obj::checked(vertices, faces).ok_or(INVALID)?;
        if mesh.vertices.len() != model.vertices
            || mesh
                .extent
                .iter()
                .zip(model.extent)
                .any(|(a, b)| (*a - b).abs() > 1e-8)
        {
            return Err(INVALID.into());
        }
        atomic_write(&dir.join("mesh.json"), &bytes).map_err(|_| INVALID.into())
    }
}
