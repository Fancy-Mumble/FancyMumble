//! What the server's operator changes from the pages of the administration
//! that are not lists of people: its settings, as this view hears of them.

use gpui::SharedString;

pub(crate) use mumble_tauri_lib::engine_api::server_settings::{
    ServerSetting, ServerSettingsSnapshot,
};

/// What the server said to the pages of its administration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AdminNews {
    /// The settings an operator may change: read
    /// [`super::Engine::server_settings`] again.
    Settings,
    /// Asking for the settings, or saving them, did not go out: why.
    SettingsRefused(SharedString),
}
