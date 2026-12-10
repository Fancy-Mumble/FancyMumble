//! The real engine's side of the pages of the administration that are not
//! lists of people: what goes to the server, and what is said when it does
//! not go.

use std::sync::Arc;

use mumble_tauri_lib::engine_api::invites::InvitesAnswer;

use super::{RealEngine, Shared};
use crate::engine::{AdminNews, EngineEvent, InviteRefusal, InvitesNews};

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

impl Shared {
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
