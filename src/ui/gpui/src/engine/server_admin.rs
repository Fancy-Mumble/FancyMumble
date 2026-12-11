//! What the server's operator changes from the pages of the administration
//! that are not lists of people: its settings and its invites, as this
//! view hears of them, the changes to its livery, and its emotes; and what
//! the server said to all of them (`AdminNews`).

use gpui::SharedString;

pub(crate) use mumble_tauri_lib::engine_api::invites::{InviteInfo, InviteRefusal};
pub(crate) use mumble_tauri_lib::engine_api::server_health::{
    HealthGate, HealthLoad, HealthSample, HealthState, ServerHealth, ServiceHealth, StaleBeat,
};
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
    /// A change to the livery did not go out: why. One that did is heard
    /// of as [`super::EngineEvent::LiveryChanged`].
    LiveryRefused(SharedString),
    /// What came of a request about the server's emotes.
    Emotes(EmotesNews),
    /// Its plugins, as listed.
    Plugins(super::AdminPlugins),
    /// How a request about a plugin went.
    PluginAck(super::PluginAck),
    /// What its file store answered.
    Files(super::FileNews),
    /// A page of its audit log, in answer to a query.
    AuditPage(super::AuditPage),
    /// A new entry of its audit log, for a live tail.
    AuditEntry(super::AuditEntry),
    /// What it says of its audit log changed.
    AuditFacts(super::AuditFacts),
    /// How it is, or why that could not be read.
    Health(Result<ServerHealth, SharedString>),
}

pub(crate) use mumble_tauri_lib::engine_api::emotes::NewEmote;

/// One of the server's emotes, its picture read.
#[derive(Debug, Clone)]
pub(crate) struct ServerEmote {
    pub shortcode: SharedString,
    pub alias_emoji: SharedString,
    pub description: SharedString,
    pub picture: Option<std::sync::Arc<gpui::Image>>,
}

/// The same emote: the same words, and the very same picture.
impl PartialEq for ServerEmote {
    fn eq(&self, other: &Self) -> bool {
        let same_picture = match (&self.picture, &other.picture) {
            (Some(one), Some(other)) => std::sync::Arc::ptr_eq(one, other),
            (None, None) => true,
            _ => false,
        };
        self.shortcode == other.shortcode
            && self.alias_emoji == other.alias_emoji
            && self.description == other.description
            && same_picture
    }
}

impl Eq for ServerEmote {}

/// What came of a request about the server's emotes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EmotesNews {
    /// The set, as asked for with [`super::Engine::list_server_emotes`].
    Listed(Vec<ServerEmote>),
    /// The set could not be read: why.
    Unlisted(SharedString),
    /// The emote of this shortcode was added.
    Added(SharedString),
    /// The emote of this shortcode was removed.
    Removed(SharedString),
    /// Adding (`adding`) or removing one did not happen: why.
    Failed { adding: bool, detail: SharedString },
}

/// A change to the livery of the server the engine has open: each part
/// that is `Some` is written, an empty one cleared; the rest stays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LiveryEdit {
    pub name: Option<String>,
    pub tagline: Option<String>,
    pub motd: Option<String>,
    /// Where the banner is cut around, in percent down.
    pub focus_y: Option<u8>,
    /// All the chips, as written: a link here is not held to `https://`,
    /// the server judges it.
    pub tags: Option<Vec<crate::livery::Tag>>,
    /// All of a mode's colours; an empty palette clears them.
    pub dark: Option<crate::livery::Palette>,
    pub light: Option<crate::livery::Palette>,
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
