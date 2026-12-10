//! The real engine's side of looking after the server: its plugins.
//!
//! A request that cannot even be sent (no connection, the operator API
//! refusing a ticket) is answered as the server answers a refused one, so
//! the page that asked says why where it asked, and does not wait.

use std::sync::Arc;

use mumble_tauri_lib::engine_api::server_admin::PluginAck;

use super::Shared;
use crate::engine::{AdminNews, EngineEvent, PluginTask};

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
