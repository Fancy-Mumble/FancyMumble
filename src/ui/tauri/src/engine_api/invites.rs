//! The server's invites, for a view that is not the web page: what the web
//! client's `invite_list` and `invite_revoke` commands do, for the
//! administration's Invites page.
//!
//! Each request names itself with an id its caller chooses, and the answer
//! ([`super::EngineEvent::Invites`]) carries the same id. A server without
//! invites never answers, so a caller waits only so long.

use mumble_protocol::proto::fancy::invites::{InviteListQuery, InviteRevoke, invites_envelope};

use super::EngineHandle;
use crate::state::{InvitePayload, InvitesPayload};

/// One open invite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteInfo {
    /// What the link carries.
    pub code: String,
    /// The channel it lets into; 0 for none in particular.
    pub channel_id: u32,
    /// When it was made, in Unix epoch milliseconds.
    pub created_ms: u64,
    /// When it stops working, in Unix epoch milliseconds; 0 for never.
    pub expires_ms: u64,
    /// How many it lets in; 0 for any number.
    pub max_uses: u32,
    /// How many it has let in.
    pub uses: u32,
    /// Who made it.
    pub creator: String,
    /// Whether the local user made it.
    pub mine: bool,
}

impl From<InvitePayload> for InviteInfo {
    fn from(invite: InvitePayload) -> Self {
        Self {
            code: invite.code,
            channel_id: invite.channel_id,
            created_ms: invite.created_ms,
            expires_ms: invite.expires_ms,
            max_uses: invite.max_uses,
            uses: invite.uses,
            creator: invite.creator,
            mine: invite.mine,
        }
    }
}

/// Why the server refused a request about invites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteRefusal {
    /// The server has invites switched off.
    Unavailable,
    /// The user may not do that.
    Permission,
    /// The request was not one the server could read.
    Invalid,
    /// There is no such invite.
    NotFound,
    /// The user has as many open invites as they may.
    Limit,
    /// Anything else.
    Other,
}

impl InviteRefusal {
    fn named(reason: &str) -> Self {
        match reason {
            "unavailable" => Self::Unavailable,
            "permission" => Self::Permission,
            "invalid" => Self::Invalid,
            "notFound" => Self::NotFound,
            "limit" => Self::Limit,
            _ => Self::Other,
        }
    }
}

/// What the server answered a request about invites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvitesAnswer {
    /// The invites asked for with [`EngineHandle::list_invites`].
    Listed {
        /// The request answered.
        request_id: String,
        /// The invites, the user's own or everybody's.
        invites: Vec<InviteInfo>,
    },
    /// An invite was revoked.
    Revoked {
        /// The request answered.
        request_id: String,
        /// The invite revoked.
        code: String,
    },
    /// The server would not.
    Refused {
        /// The request answered.
        request_id: String,
        /// Why not.
        reason: InviteRefusal,
        /// Why not, written for a person.
        detail: String,
    },
}

impl InvitesAnswer {
    /// The answer as this API says it; `None` for those it has no use for
    /// yet (what this user may do, an invite made).
    pub(super) fn of(payload: InvitesPayload) -> Option<Self> {
        Some(match payload {
            InvitesPayload::List {
                request_id,
                invites,
            } => Self::Listed {
                request_id,
                invites: invites.into_iter().map(InviteInfo::from).collect(),
            },
            InvitesPayload::Revoked { request_id, code } => Self::Revoked { request_id, code },
            InvitesPayload::Refused {
                request_id,
                reason,
                detail,
            } => Self::Refused {
                request_id,
                reason: InviteRefusal::named(reason),
                detail,
            },
            InvitesPayload::Support { .. } | InvitesPayload::Created { .. } => return None,
        })
    }
}

impl EngineHandle {
    /// Ask for the local user's own invites, or for everybody's
    /// (`everyone`, for an administrator), under `request_id`.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn list_invites(&self, request_id: String, everyone: bool) -> Result<(), String> {
        self.state
            .send_invites(invites_envelope::Body::ListQuery(InviteListQuery {
                request_id,
                everyone,
            }))
            .await
    }

    /// Revoke the invite `code`, under `request_id`.
    ///
    /// # Errors
    ///
    /// When not connected.
    pub async fn revoke_invite(&self, request_id: String, code: String) -> Result<(), String> {
        self.state
            .send_invites(invites_envelope::Body::Revoke(InviteRevoke {
                request_id,
                code,
            }))
            .await
    }
}
