//! Looking after the server itself, as this view asks for it: its plugins,
//! and the facts its administration pages are offered by.

pub(crate) use mumble_tauri_lib::engine_api::server_admin::{
    AdminPlugin, AdminPlugins, PluginAck, ServerFacts,
};

/// A Fancy Mumble version as a server announces it: Mumble's v2 encoding.
#[must_use]
pub(crate) const fn fancy_version(major: u64, minor: u64, patch: u64) -> u64 {
    (major << 48) | (minor << 32) | (patch << 16)
}

/// The oldest Fancy server whose plugins can be looked after from a client,
/// 0.4.0 (the web client's `PLUGIN_ADMIN_MIN_FANCY_VERSION`).
pub(crate) const PLUGIN_ADMIN_MIN: u64 = fancy_version(0, 4, 0);

/// Whether the server's plugins can be looked after from here: the web
/// client's `isPluginAdminSupported`.
#[must_use]
pub(crate) fn plugin_admin_supported(facts: ServerFacts) -> bool {
    facts
        .fancy_version
        .is_some_and(|version| version >= PLUGIN_ADMIN_MIN)
}

/// Something asked of the server's plugins. Each is answered later, with
/// [`AdminNews::Plugins`] or [`AdminNews::PluginAck`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PluginTask {
    /// List them.
    List,
    /// Switch one on or off.
    Enable { name: String, enabled: bool },
    /// Switch one off and on again, which has the server read its settings
    /// again without a restart.
    Reload { name: String },
    /// Install one from the marketplace.
    Install {
        marketplace_id: String,
        version: Option<String>,
        manifest_url: String,
        /// The SHA-256 of the manifest as it was read here: the server
        /// refuses one that hashes otherwise.
        expected_sha256: Option<String>,
    },
    /// Remove one.
    Uninstall { name: String },
}

/// What the server said of its administration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AdminNews {
    /// Its plugins, as listed.
    Plugins(AdminPlugins),
    /// How a request about a plugin went.
    PluginAck(PluginAck),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_reads_the_version_as_the_web_client_does() {
        let at = |version| ServerFacts {
            fancy_version: Some(version),
            fancy_protocol: None,
        };
        assert!(!plugin_admin_supported(ServerFacts::default()));
        assert!(!plugin_admin_supported(at(fancy_version(0, 3, 9))));
        assert!(plugin_admin_supported(at(fancy_version(0, 4, 0))));
        // Starling says no version.
        let starling = ServerFacts {
            fancy_version: None,
            fancy_protocol: Some(1),
        };
        assert!(!plugin_admin_supported(starling));
    }
}
