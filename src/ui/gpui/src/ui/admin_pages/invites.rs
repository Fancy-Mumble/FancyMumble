//! The Invites page's state: every open invite on the server, and the one
//! thing to do with each, revoke it. The web UI's `InvitesAdmin`.
//!
//! Only listing and revoking: an invite is made where the person invited
//! matters, a channel's menu, and the rules for them are rows of the
//! server's settings. Each request is named, and its answer carries the
//! name; a server without invites never answers, so each is waited for
//! only so long.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::{Context, SharedString};

use super::super::Shell;
use super::super::kit::table::{Cell, Widths};
use crate::engine::{InviteInfo, InviteRefusal, InvitesNews};
use crate::theme::Theme;
use crate::words::t;

/// How long a request gets before its silence is the answer.
pub(in crate::ui) const DEADLINE: Duration = Duration::from_secs(5);

/// A name for a request no other has.
fn request_name() -> SharedString {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    format!("gpui-inv-{}", COUNT.fetch_add(1, Ordering::Relaxed)).into()
}

/// The page's state.
pub(in crate::ui) struct InvitesPage {
    pub invites: Vec<InviteInfo>,
    pub loading: bool,
    /// What the table says in place of rows: why there are none.
    pub notice: Option<SharedString>,
    pub widths: Widths,
    /// The listing waited for.
    asked: Option<SharedString>,
    /// The revocations waited for.
    revoking: Vec<SharedString>,
}

impl InvitesPage {
    /// Put away what is open over the page: nothing is.
    pub(super) fn dismiss(&mut self) -> bool {
        false
    }
}

/// When `at_ms` is, as a date and a time of day, the date as the reader
/// chose to have dates written.
pub(super) fn when(at_ms: u64) -> SharedString {
    let Some(at) = i64::try_from(at_ms)
        .ok()
        .and_then(chrono::DateTime::from_timestamp_millis)
    else {
        return SharedString::default();
    };
    let local = at.with_timezone(&chrono::Local);
    let date = crate::formats::current()
        .date
        .write(local.date_naive(), crate::words::spoken());
    format!("{date} {}", local.format("%H:%M")).into()
}

/// The cells of `invite`'s row, as the table measures them; `channel` is
/// what the channel it lets into is called.
pub(super) fn cells(invite: &InviteInfo, channel: SharedString) -> Vec<Cell> {
    let expires = if invite.expires_ms == 0 {
        t!("Never expires")
    } else {
        when(invite.expires_ms)
    };
    let uses = if invite.max_uses == 0 {
        t!("Used by {{uses}}", uses = invite.uses)
    } else {
        t!(
            "{{uses}} of {{max}} used",
            uses = invite.uses,
            max = invite.max_uses
        )
    };
    vec![
        Cell::Text(invite.code.clone().into()),
        Cell::Text(channel),
        Cell::Text(invite.creator.clone().into()),
        Cell::Text(expires),
        Cell::Text(uses),
        Cell::Text(t!("Revoke")),
    ]
}

impl Shell {
    pub(in crate::ui) fn invites_page(&self) -> Option<&InvitesPage> {
        self.panels.admin_page.as_ref()?.invites.as_ref()
    }

    fn invites_page_mut(&mut self) -> Option<&mut InvitesPage> {
        self.panels.admin_page.as_mut()?.invites.as_mut()
    }

    /// What the channel `id` is called on the Invites page: none in
    /// particular is where a newcomer lands.
    pub(in crate::ui) fn invite_channel(&self, id: u32) -> SharedString {
        if id == 0 {
            return t!("Default landing");
        }
        self.snapshot
            .channels
            .iter()
            .find(|channel| channel.id == id)
            .map_or_else(|| format!("#{id}").into(), |channel| channel.name.clone())
    }

    /// Make the page and ask for the invites.
    pub(super) fn open_invites(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.panels.admin_page.as_mut() {
            open.invites = Some(InvitesPage {
                invites: Vec::new(),
                loading: false,
                notice: None,
                widths: Widths::default(),
                asked: None,
                revoking: Vec::new(),
            });
        }
        self.refresh_invites(cx);
    }

    /// Ask for everybody's invites again, and give the server its time.
    pub(super) fn refresh_invites(&mut self, cx: &mut Context<Self>) {
        let request = request_name();
        let Some(page) = self.invites_page_mut() else {
            return;
        };
        page.loading = true;
        page.asked = Some(request.clone());
        self.engine.list_invites(request.clone(), true);
        cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(DEADLINE).await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(page) = shell
                    .invites_page_mut()
                    .filter(|page| page.asked.as_ref() == Some(&request))
                else {
                    return;
                };
                page.asked = None;
                page.loading = false;
                page.invites.clear();
                page.notice = Some(t!("This server does not support invite links."));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Revoke the invite `code`; it leaves the list once the server says
    /// it is gone.
    pub(super) fn revoke_invite(&mut self, code: SharedString, cx: &mut Context<Self>) {
        let request = request_name();
        let Some(page) = self.invites_page_mut() else {
            return;
        };
        page.revoking.push(request.clone());
        self.engine.revoke_invite(request.clone(), code);
        cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(DEADLINE).await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(page) = shell.invites_page_mut() else {
                    return;
                };
                let Some(at) = page.revoking.iter().position(|held| *held == request) else {
                    return;
                };
                drop(page.revoking.remove(at));
                page.notice = Some(t!("the server did not answer"));
                cx.notify();
            });
        })
        .detach();
    }

    /// What the server answered a request of the page's.
    pub(super) fn invites_news(&mut self, news: &InvitesNews, cx: &mut Context<Self>) {
        let theme = crate::theme::ActiveTheme::get(cx);
        let Some(page) = self.invites_page_mut() else {
            return;
        };
        match news {
            InvitesNews::Listed { request, invites } => {
                if page.asked.as_ref() != Some(request) {
                    return;
                }
                page.asked = None;
                page.loading = false;
                page.notice = None;
                page.invites.clone_from(invites);
            }
            InvitesNews::Revoked { request, code } => {
                page.revoking.retain(|held| held != request);
                page.invites.retain(|invite| invite.code != code.as_ref());
            }
            InvitesNews::Refused {
                request,
                reason,
                detail,
            } => {
                if page.asked.as_ref() == Some(request) {
                    page.asked = None;
                    page.loading = false;
                    page.invites.clear();
                    page.notice = Some(if *reason == InviteRefusal::Unavailable {
                        t!(
                            "Invites are switched off. Turn them on under Server settings → Invites."
                        )
                    } else {
                        detail.clone()
                    });
                } else if let Some(at) = page.revoking.iter().position(|held| held == request) {
                    drop(page.revoking.remove(at));
                    page.notice = Some(detail.clone());
                } else {
                    return;
                }
            }
        }
        self.measure_invites(&theme, cx);
        cx.notify();
    }

    /// Share the table's width out by what its columns hold now.
    fn measure_invites(&mut self, theme: &Theme, cx: &Context<Self>) {
        let Some(page) = self.invites_page() else {
            return;
        };
        let rows: Vec<Vec<Cell>> = page
            .invites
            .iter()
            .map(|invite| cells(invite, self.invite_channel(invite.channel_id)))
            .collect();
        let widths = Widths::measure(&super::invites_view::columns(), rows, theme, cx);
        if let Some(page) = self.invites_page_mut() {
            page.widths = widths;
        }
    }
}
