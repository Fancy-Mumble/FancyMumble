//! What the server's operator changes from the pages of the administration
//! that are not lists of people: its settings and its invites, as this
//! view hears of them.

use gpui::SharedString;

pub(crate) use mumble_tauri_lib::engine_api::invites::{InviteInfo, InviteRefusal};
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
    /// The server answered a request about invites.
    Invites(InvitesNews),
}

/// What the server answered a request about invites, named as it was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InvitesNews {
    /// The invites asked for with [`super::Engine::list_invites`].
    Listed {
        request: SharedString,
        invites: Vec<InviteInfo>,
    },
    /// The invite `code` was revoked.
    Revoked {
        request: SharedString,
        code: SharedString,
    },
    /// The server would not; `detail` is written for a person.
    Refused {
        request: SharedString,
        reason: InviteRefusal,
        detail: SharedString,
    },
}
