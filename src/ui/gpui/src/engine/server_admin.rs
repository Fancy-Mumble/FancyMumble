//! Looking after the server itself, as this view asks for it: its plugins,
//! and the facts its administration pages are offered by.

pub(crate) use mumble_tauri_lib::engine_api::audit::{
    AuditEntry, AuditFacts, AuditPage, AuditQuery,
};
pub(crate) use mumble_tauri_lib::engine_api::file_admin::{
    FileStore, StorageStats, StoredCalendar, StoredDocument, StoredFile, StoredFiles,
};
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

/// The oldest Fancy server that keeps an audit log, 0.4.2 (the web
/// client's `AUDIT_LOG_MIN_FANCY_VERSION`).
pub(crate) const AUDIT_LOG_MIN: u64 = fancy_version(0, 4, 2);

/// The wire epoch of a server that speaks the canon, which keeps one
/// whatever version it says.
pub(crate) const FANCY_PROTOCOL_EPOCH: u32 = 1;

/// Whether the server keeps an audit log this client can read: the web
/// client's `isAuditLogSupported`.
#[must_use]
pub(crate) fn audit_log_supported(facts: ServerFacts) -> bool {
    facts.fancy_protocol == Some(FANCY_PROTOCOL_EPOCH)
        || facts
            .fancy_version
            .is_some_and(|version| version >= AUDIT_LOG_MIN)
}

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

/// Something asked of the server's file store. Each is answered later,
/// with [`AdminNews::Files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileTask {
    /// List the files, the live documents and the calendars.
    List,
    /// See whether the file server answers, and how fast.
    Health,
    /// Remove these files and these documents, one after another, carrying
    /// on past a failure.
    Forget {
        files: Vec<String>,
        documents: Vec<String>,
    },
    /// Fetch up to `most` bytes of a file, for its picture or its preview.
    Bytes { id: String, most: u64 },
}

/// What the file store answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileNews {
    /// The listing. The documents and calendars are optional stores: a
    /// failure there leaves them empty rather than failing the files.
    Listed {
        files: Result<StoredFiles, String>,
        documents: Vec<StoredDocument>,
        calendars: Vec<StoredCalendar>,
    },
    /// Whether it answered, after how many milliseconds, and why not.
    Health {
        ok: bool,
        millis: u64,
        error: Option<String>,
    },
    /// What was removed, and why the rest was not.
    Forgotten {
        files: Vec<String>,
        documents: Vec<String>,
        failures: Vec<String>,
    },
    /// The bytes of a file, or why there are none.
    Bytes {
        id: String,
        bytes: Result<std::sync::Arc<Vec<u8>>, String>,
    },
}

/// What the server said of its administration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AdminNews {
    /// Its plugins, as listed.
    Plugins(AdminPlugins),
    /// How a request about a plugin went.
    PluginAck(PluginAck),
    /// What its file store answered.
    Files(FileNews),
    /// A page of its audit log, in answer to a query.
    AuditPage(AuditPage),
    /// A new entry of its audit log, for a live tail.
    AuditEntry(AuditEntry),
    /// What it says of its audit log changed.
    AuditFacts(AuditFacts),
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

    #[test]
    fn the_audit_log_is_offered_by_version_or_by_the_canons_wire() {
        let at = |version| ServerFacts {
            fancy_version: Some(version),
            fancy_protocol: None,
        };
        assert!(!audit_log_supported(ServerFacts::default()));
        assert!(!audit_log_supported(at(fancy_version(0, 4, 1))));
        assert!(audit_log_supported(at(fancy_version(0, 4, 2))));
        assert!(audit_log_supported(ServerFacts {
            fancy_version: None,
            fancy_protocol: Some(1),
        }));
    }
}
