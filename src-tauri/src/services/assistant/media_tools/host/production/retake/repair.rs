//! The stop button revokes future submissions. A previously accepted remote
//! request may still complete and its cost always stays on the project.
use super::*;
impl AssistantHost {
    pub(super) async fn stop_repair(
        self: &Arc<Self>,
        identity: Identity,
        scope: Scope,
        call: String,
    ) -> Result<Value, String> {
        let store = self.store(&identity.owner)?;
        let host = self.clone();
        blocking(move || {
            store.mutate(&scope.session_id, |record| {
                host.admit(scope.expected_generation)?;
                let index = project_index(record, &scope.message_id, &identity.apex)?;
                let q = record.messages[index]
                    .video_project
                    .as_mut()
                    .and_then(|p| p.production.as_mut())
                    .ok_or(STALE)?;
                let item = q
                    .retakes
                    .last_mut()
                    .filter(|r| {
                        r.call_id == call && r.offer.repair.is_some() && r.status != "submitting"
                    })
                    .ok_or(STALE)?;
                item.stopped = true;
                if let Some(c) = &mut item.comparison {
                    c.next = false;
                }
                q.version = id();
                Ok(json!(item))
            })
        })
        .await
    }
}
impl AssistantHost {
    pub(super) async fn block_repair(
        self: &Arc<Self>,
        scope: Scope,
        identity: Identity,
        call: String,
        version: String,
    ) -> Result<(), String> {
        self.ensure_current(&identity, scope.expected_generation)
            .await?;
        let store = self.store(&identity.owner)?;
        let host = self.clone();
        blocking(move || {
            store.mutate(&scope.session_id, |record| {
                host.admit(scope.expected_generation)?;
                let index = project_index(record, &scope.message_id, &identity.apex)?;
                let q = record.messages[index]
                    .video_project
                    .as_mut()
                    .and_then(|p| p.production.as_mut())
                    .ok_or(STALE)?;
                if q.version == version {
                    if let Some(item) = q.retakes.last_mut().filter(|r| r.call_id == call) {
                        if let Some(c) = &mut item.comparison {
                            c.next = false;
                            item.stopped = true;
                            q.version = id();
                        }
                    }
                }
                Ok(())
            })
        })
        .await
    }
}
