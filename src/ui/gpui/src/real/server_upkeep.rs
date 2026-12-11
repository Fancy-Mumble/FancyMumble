//! The real engine's side of looking after the server: its plugins and its
//! file store.
//!
//! A request that cannot even be sent (no connection, the operator API
//! refusing a ticket) is answered as the server answers a refused one, so
//! the page that asked says why where it asked, and does not wait.

use std::sync::Arc;
use std::time::Instant;

use mumble_tauri_lib::engine_api::server_admin::PluginAck;

use super::Shared;
use crate::engine::{
    AdminNews, AuditPage, AuditQuery, EngineEvent, FileNews, FileTask, PluginTask,
};

impl Shared {
    /// Do `task` on the runtime.
    pub(super) fn plugin_admin(
        self: &Arc<Self>,
        runtime: &tokio::runtime::Handle,
        task: PluginTask,
    ) {
        let shared = Arc::clone(self);
        drop(runtime.spawn(async move {
            let (name, verb) = named(&task);
            if let Err(error) = shared.plugin_task(task).await {
                shared.tell(EngineEvent::ServerAdmin(AdminNews::PluginAck(PluginAck {
                    plugin_name: name,
                    ok: false,
                    error: Some(error),
                    verb: verb.map(str::to_owned),
                })));
            }
        }));
    }

    /// Send `query` to the audit log. One that cannot be sent is answered
    /// as a page that says why.
    pub(super) fn audit_query(
        self: &Arc<Self>,
        runtime: &tokio::runtime::Handle,
        query: AuditQuery,
    ) {
        let shared = Arc::clone(self);
        drop(runtime.spawn(async move {
            let query_id = query.query_id.clone();
            if let Err(error) = shared.engine.query_audit(query).await {
                shared.tell(EngineEvent::ServerAdmin(AdminNews::AuditPage(AuditPage {
                    query_id,
                    error: Some(error),
                    ..AuditPage::default()
                })));
            }
        }));
    }

    /// Do `task` of the file store on the runtime, and tell what it said.
    /// Ask how the server is, with the pass kept from last time.
    pub(super) fn server_health(self: &Arc<Self>, runtime: &tokio::runtime::Handle) {
        let shared = Arc::clone(self);
        drop(runtime.spawn(async move {
            let pass = shared
                .health_pass
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let answer = match shared.engine.server_health(pass).await {
                Ok((health, pass)) => {
                    *shared
                        .health_pass
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(pass);
                    Ok(health)
                }
                Err(error) => Err(error.into()),
            };
            shared.tell(EngineEvent::ServerAdmin(AdminNews::Health(answer)));
        }));
    }

    pub(super) fn file_admin(self: &Arc<Self>, runtime: &tokio::runtime::Handle, task: FileTask) {
        let shared = Arc::clone(self);
        drop(runtime.spawn(async move {
            let news = shared.file_task(task).await;
            shared.tell(EngineEvent::ServerAdmin(AdminNews::Files(news)));
        }));
    }

    /// Ask `task` of the file store.
    async fn file_task(&self, task: FileTask) -> FileNews {
        let engine = &self.engine;
        match task {
            // The three at once, as the web client's `Promise.allSettled`.
            FileTask::List => {
                let asked = engine.clone();
                let documents = tokio::spawn(async move { asked.stored_documents().await });
                let asked = engine.clone();
                let calendars = tokio::spawn(async move { asked.stored_calendars().await });
                let files = engine.stored_files().await;
                FileNews::Listed {
                    files,
                    documents: documents
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .unwrap_or_default(),
                    calendars: calendars
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .unwrap_or_default(),
                }
            }
            FileTask::Health => {
                let began = Instant::now();
                let answered = engine.file_server_health().await;
                let millis = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
                FileNews::Health {
                    ok: answered.is_ok(),
                    millis,
                    error: answered.err(),
                }
            }
            FileTask::Forget { files, documents } => {
                let mut failures = Vec::new();
                let mut gone = Vec::new();
                for id in files {
                    match engine.forget_stored_file(&id).await {
                        Ok(()) => gone.push(id),
                        Err(why) => failures.push(why),
                    }
                }
                let mut gone_documents = Vec::new();
                for name in documents {
                    match engine.forget_stored_document(&name).await {
                        Ok(()) => gone_documents.push(name),
                        Err(why) => failures.push(why),
                    }
                }
                FileNews::Forgotten {
                    files: gone,
                    documents: gone_documents,
                    failures,
                }
            }
            FileTask::Bytes { id, most } => {
                let bytes = engine.stored_file_bytes(&id, most).await.map(Arc::new);
                FileNews::Bytes { id, bytes }
            }
        }
    }

    /// Send `task` to the server.
    async fn plugin_task(&self, task: PluginTask) -> Result<(), String> {
        let engine = &self.engine;
        match task {
            PluginTask::List => engine.request_server_plugins().await,
            PluginTask::Enable { name, enabled } => {
                engine.set_server_plugin_enabled(name, enabled).await
            }
            // Off, then on: the server handles the two in order, so the
            // plugin has let go of what it held before it starts again,
            // and reads its settings anew.
            PluginTask::Reload { name } => {
                engine
                    .set_server_plugin_enabled(name.clone(), false)
                    .await?;
                engine.set_server_plugin_enabled(name, true).await
            }
            PluginTask::Install {
                marketplace_id,
                version,
                manifest_url,
                expected_sha256,
            } => {
                engine
                    .install_server_plugin(marketplace_id, version, manifest_url, expected_sha256)
                    .await
            }
            PluginTask::Uninstall { name } => engine.uninstall_server_plugin(name).await,
        }
    }
}

/// The plugin `task` is about, and the server's word for what it asks.
fn named(task: &PluginTask) -> (Option<String>, Option<&'static str>) {
    match task {
        PluginTask::List => (None, None),
        PluginTask::Enable { name, .. } | PluginTask::Reload { name } => {
            (Some(name.clone()), Some("set_enabled"))
        }
        PluginTask::Install { marketplace_id, .. } => {
            (Some(marketplace_id.clone()), Some("install"))
        }
        PluginTask::Uninstall { name } => (Some(name.clone()), Some("uninstall")),
    }
}
