//! Running the server's own plugins, for a view that is not the web page:
//! what the web client's `request_server_plugins`,
//! `set_server_plugin_enabled`, `install_server_plugin` and
//! `uninstall_server_plugin` commands do, and the facts its administration
//! pages are gated on.
//!
//! Every request is answered later: the inventory as
//! [`super::EngineEvent::PluginAdminList`], an action as
//! [`super::EngineEvent::PluginAdminAck`]. An epoch-0 server answers on the
//! control channel; an epoch-1 server (Starling) through its operator API,
//! which the engine reaches on its own.

use super::EngineHandle;
use crate::state::{PluginAdminAckPayload, PluginAdminEntryPayload, PluginAdminListPayload};

/// One plugin the server holds, as its administrator sees it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdminPlugin {
    /// Its name, which every action names it by.
    pub name: String,
    /// Its version, as it says it.
    pub version: String,
    /// Whether it is switched on.
    pub enabled: bool,
    /// Whether the server runs the build on disk. Switched on but not
    /// loaded: an older instance runs until the server restarts.
    pub loaded: bool,
    /// Where its file is on the server.
    pub path: Option<String>,
    /// The marketplace's id for it, when it was installed from there.
    pub marketplace_id: Option<String>,
    /// When it was installed, in seconds since 1970.
    pub installed_at: Option<u64>,
    /// It comes with the server: there is no file to remove.
    pub builtin: bool,
    /// Why the server could not load it. Only Starling says.
    pub load_error: Option<String>,
}

/// The server's plugins, as it listed them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdminPlugins {
    /// Each plugin, in the server's order.
    pub plugins: Vec<AdminPlugin>,
    /// Where the server keeps them.
    pub plugins_dir: Option<String>,
    /// The plugin interface the server's host was built against: a
    /// marketplace plugin built for another cannot be installed.
    pub host_abi_version: Option<u32>,
}

/// How one request about a plugin went.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PluginAck {
    /// The plugin it was about, where the server said.
    pub plugin_name: Option<String>,
    /// Whether it was done.
    pub ok: bool,
    /// The server's words, when it refused.
    pub error: Option<String>,
    /// What was asked: `install`, `set_enabled` or `uninstall`, where the
    /// server said.
    pub verb: Option<String>,
}

/// What the server on show says of itself that the administration pages
/// are offered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServerFacts {
    /// Its Fancy Mumble version, encoded as Mumble's v2 versions are
    /// (major << 48 | minor << 32 | patch << 16); `None` where it says
    /// none, which a Starling server never does.
    pub fancy_version: Option<u64>,
    /// The Fancy wire numbering it speaks: `Some(1)` for Starling.
    pub fancy_protocol: Option<u32>,
}

impl From<PluginAdminEntryPayload> for AdminPlugin {
    fn from(entry: PluginAdminEntryPayload) -> Self {
        Self {
            name: entry.plugin_name,
            version: entry.version,
            enabled: entry.enabled,
            loaded: entry.loaded,
            path: entry.path,
            marketplace_id: entry.marketplace_id,
            installed_at: entry.installed_at,
            builtin: entry.builtin,
            load_error: entry.load_error,
        }
    }
}

impl From<PluginAdminListPayload> for AdminPlugins {
    fn from(list: PluginAdminListPayload) -> Self {
        Self {
            plugins: list.plugins.into_iter().map(AdminPlugin::from).collect(),
            plugins_dir: list.plugins_dir,
            host_abi_version: list.host_abi_version,
        }
    }
}

impl From<PluginAdminAckPayload> for PluginAck {
    fn from(ack: PluginAdminAckPayload) -> Self {
        Self {
            plugin_name: ack.plugin_name,
            ok: ack.ok,
            error: ack.error,
            verb: ack.verb.map(str::to_owned),
        }
    }
}

impl EngineHandle {
    /// What the server on show says of its version and wire.
    #[must_use]
    pub fn server_facts(&self) -> ServerFacts {
        let info = self.state.server_info();
        ServerFacts {
            fancy_version: info.fancy_version,
            fancy_protocol: info.fancy_protocol,
        }
    }

    /// Ask the server for its plugins; they arrive as
    /// [`super::EngineEvent::PluginAdminList`].
    ///
    /// # Errors
    ///
    /// When not connected, or the operator API refused.
    pub async fn request_server_plugins(&self) -> Result<(), String> {
        self.state.request_server_plugins().await
    }

    /// Switch the plugin `name` on or off; how it went arrives as
    /// [`super::EngineEvent::PluginAdminAck`].
    ///
    /// # Errors
    ///
    /// When not connected, or the operator API refused.
    pub async fn set_server_plugin_enabled(
        &self,
        name: String,
        enabled: bool,
    ) -> Result<(), String> {
        self.state.set_server_plugin_enabled(name, enabled).await
    }

    /// Have the server install the marketplace's plugin `marketplace_id`
    /// from `manifest_url`, refusing a manifest whose SHA-256 is not
    /// `expected_sha256` where one is given.
    ///
    /// # Errors
    ///
    /// When not connected, or the operator API refused.
    pub async fn install_server_plugin(
        &self,
        marketplace_id: String,
        version: Option<String>,
        manifest_url: String,
        expected_sha256: Option<String>,
    ) -> Result<(), String> {
        self.state
            .install_server_plugin(marketplace_id, version, manifest_url, expected_sha256)
            .await
    }

    /// Have the server remove the plugin `name` and unload it.
    ///
    /// # Errors
    ///
    /// When not connected, or the operator API refused.
    pub async fn uninstall_server_plugin(&self, name: String) -> Result<(), String> {
        self.state.uninstall_server_plugin(name).await
    }
}
