//! The real engine's side of the pages of the administration that are not
//! lists of people: what goes to the server, and what is said when it does
//! not go.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use mumble_tauri_lib::engine_api::emotes as api_emotes;
use mumble_tauri_lib::engine_api::invites::InvitesAnswer;
use mumble_tauri_lib::engine_api::{LiveryChange, LiveryColours, LiveryTagInfo};

use super::{RealEngine, Shared};
use crate::engine::{
    AdminNews, EmotesNews, EngineEvent, InviteRefusal, InvitesNews, LiveryEdit, ServerEmote,
};
use crate::livery::Palette;

impl RealEngine {
    /// Run `command` on the engine's runtime; when it fails, tell the page
    /// that asked, as `refused` words it.
    pub(super) fn admin_spawn(
        &self,
        command: impl Future<Output = Result<(), String>> + Send + 'static,
        refused: impl FnOnce(gpui::SharedString) -> AdminNews + Send + 'static,
    ) {
        let shared = Arc::clone(&self.shared);
        drop(self.runtime.spawn(async move {
            if let Err(reason) = command.await {
                shared.tell(EngineEvent::ServerAdmin(refused(reason.into())));
            }
        }));
    }
}

impl RealEngine {
    /// Ask for the server's emotes, and say what came back.
    pub(super) fn ask_server_emotes(&self) {
        let shared = Arc::clone(&self.shared);
        drop(
            self.runtime
                .spawn(async move { shared.say_server_emotes().await }),
        );
    }

    /// Add or remove an emote by `change`, then say the set as it stands.
    pub(super) fn change_server_emotes(
        &self,
        adding: bool,
        shortcode: gpui::SharedString,
        change: impl Future<Output = Result<(), String>> + Send + 'static,
    ) {
        let shared = Arc::clone(&self.shared);
        drop(self.runtime.spawn(async move {
            let news = match change.await {
                Ok(()) if adding => EmotesNews::Added(shortcode),
                Ok(()) => EmotesNews::Removed(shortcode),
                Err(detail) => EmotesNews::Failed {
                    adding,
                    detail: detail.into(),
                },
            };
            let changed = !matches!(news, EmotesNews::Failed { .. });
            shared.tell(EngineEvent::ServerAdmin(AdminNews::Emotes(news)));
            if changed {
                shared.say_server_emotes().await;
            }
        }));
    }
}

/// An emote as the view keeps it, its picture read.
fn emote_of(emote: api_emotes::ServerEmote) -> ServerEmote {
    let picture = emote.picture.and_then(|art| {
        if art.content_type.contains("svg") {
            Some(gpui::Image::from_bytes(gpui::ImageFormat::Svg, art.bytes))
        } else {
            crate::picture::picture(art.bytes)
        }
    });
    ServerEmote {
        shortcode: emote.shortcode.into(),
        alias_emoji: emote.alias_emoji.into(),
        description: emote.description.into(),
        picture: picture.map(Arc::new),
    }
}

/// A request about invites that did not go out, answered as the server
/// would have refused it.
pub(super) fn unsent(
    request: gpui::SharedString,
) -> impl FnOnce(gpui::SharedString) -> AdminNews + Send + 'static {
    move |detail| {
        AdminNews::Invites(InvitesNews::Refused {
            request,
            reason: InviteRefusal::Other,
            detail,
        })
    }
}

/// `edit` as the engine takes it.
pub(super) fn livery_change(edit: LiveryEdit) -> LiveryChange {
    let colours = |palette: Palette| LiveryColours {
        accent: palette.accent.map(|colour| colour.to_string()),
        surface: palette.surface.map(|colour| colour.to_string()),
        aura_from: palette.aura_from.map(|colour| colour.to_string()),
        aura_to: palette.aura_to.map(|colour| colour.to_string()),
    };
    LiveryChange {
        display_name: edit.name,
        tagline: edit.tagline,
        motd: edit.motd,
        banner_focus_y: edit.focus_y.map(u32::from),
        tags: edit.tags.map(|tags| {
            tags.into_iter()
                .map(|tag| LiveryTagInfo {
                    label: tag.label.to_string(),
                    tone: tag.tone.name().to_owned(),
                    href: tag.href.map(|href| href.to_string()),
                })
                .collect()
        }),
        dark: edit.dark.map(colours),
        light: edit.light.map(colours),
    }
}

impl Shared {
    /// Learn whether the server on screen keeps emotes of its own, and
    /// have the view look again: the page for them is offered only then.
    pub(super) fn ask_custom_emotes(self: &Arc<Self>, runtime: &tokio::runtime::Handle) {
        let shared = Arc::clone(self);
        drop(runtime.spawn(async move {
            let kept = shared.engine.custom_emotes_supported().await;
            shared.custom_emotes.store(kept, Ordering::Relaxed);
            shared.tell(EngineEvent::StateChanged);
        }));
    }

    /// Read the server's emotes, and say them.
    async fn say_server_emotes(&self) {
        let news = match self.engine.server_emotes().await {
            Ok(emotes) => EmotesNews::Listed(emotes.into_iter().map(emote_of).collect()),
            Err(reason) => EmotesNews::Unlisted(reason.into()),
        };
        self.tell(EngineEvent::ServerAdmin(AdminNews::Emotes(news)));
    }

    /// Pass the server's answer about invites on.
    pub(super) fn forward_invites(&self, answer: InvitesAnswer) {
        let news = match answer {
            InvitesAnswer::Listed {
                request_id,
                invites,
            } => InvitesNews::Listed {
                request: request_id.into(),
                invites,
            },
            InvitesAnswer::Revoked { request_id, code } => InvitesNews::Revoked {
                request: request_id.into(),
                code: code.into(),
            },
            InvitesAnswer::Refused {
                request_id,
                reason,
                detail,
            } => InvitesNews::Refused {
                request: request_id.into(),
                reason,
                detail: detail.into(),
            },
        };
        self.tell(EngineEvent::ServerAdmin(AdminNews::Invites(news)));
    }
}
