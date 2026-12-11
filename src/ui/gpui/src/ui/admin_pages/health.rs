//! The Server health page's state: the server's own picture of itself, as
//! its health collector last saw it, asked again every few seconds for as
//! long as the page is open.
//!
//! What it holds is the last answer and nothing older: the server keeps the
//! hour of history itself and sends it with every answer, so the page keeps
//! no series of its own and lets go of it all when it closes.

use std::rc::{Rc, Weak};
use std::time::Duration;

use gpui::{Context, SharedString};

use super::super::Shell;
use crate::engine::ServerHealth;

/// How often the page asks, unless the server says it looks less often.
pub(in crate::ui) const ASK_EVERY: Duration = Duration::from_secs(5);

/// The least time between asks, whatever the server says.
const ASK_AT_MOST_EVERY: Duration = Duration::from_secs(2);

/// The Server health page.
pub(in crate::ui) struct HealthPage {
    /// The last good answer.
    pub health: Option<ServerHealth>,
    /// When the last good answer arrived, in ms since the epoch.
    pub read_at_ms: Option<u64>,
    /// Why the last ask failed; cleared by the next good one.
    pub error: Option<SharedString>,
    /// An ask is out: another is not sent on top of it.
    pub asking: bool,
    /// Dropped with the page, which ends its polling.
    _alive: Rc<()>,
}

impl HealthPage {
    /// How long to wait before asking again.
    fn every(&self) -> Duration {
        self.health
            .as_ref()
            .map_or(ASK_EVERY, |health| {
                Duration::from_millis(health.interval_ms)
            })
            .max(ASK_AT_MOST_EVERY)
    }
}

impl Shell {
    pub(in crate::ui) fn health_page(&self) -> Option<&HealthPage> {
        self.panels.admin_page.as_ref()?.health.as_ref()
    }

    pub(in crate::ui) fn health_page_mut(&mut self) -> Option<&mut HealthPage> {
        self.panels.admin_page.as_mut()?.health.as_mut()
    }

    pub(super) fn open_health(&mut self, cx: &mut Context<Self>) {
        let alive = Rc::new(());
        let token = Rc::downgrade(&alive);
        if let Some(open) = self.panels.admin_page.as_mut() {
            open.health = Some(HealthPage {
                health: None,
                read_at_ms: None,
                error: None,
                asking: false,
                _alive: alive,
            });
        }
        self.ask_health(cx);
        self.poll_health(token, cx);
    }

    /// Ask again on the page's own beat, for as long as it is open.
    fn poll_health(&mut self, alive: Weak<()>, cx: &mut Context<Self>) {
        cx.spawn(async move |shell, cx| {
            loop {
                let Ok(every) =
                    shell.update(cx, |shell, _| shell.health_page().map(HealthPage::every))
                else {
                    break;
                };
                let Some(every) = every else { break };
                cx.background_executor().timer(every).await;
                if alive.upgrade().is_none() {
                    break;
                }
                if shell.update(cx, Shell::ask_health).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Ask how the server is, unless an ask is already out.
    ///
    /// Not drawn again for the ask, only for the answer: a poll that drew
    /// twice cost twice the paint for nothing anybody could see.
    pub(super) fn ask_health(&mut self, _: &mut Context<Self>) {
        let Some(page) = self.health_page_mut() else {
            return;
        };
        if page.asking {
            return;
        }
        page.asking = true;
        self.engine.server_health();
    }

    /// The server answered.
    pub(super) fn health_news(&mut self, answer: Result<ServerHealth, SharedString>) {
        let Some(page) = self.health_page_mut() else {
            return;
        };
        page.asking = false;
        match answer {
            Ok(health) => {
                page.read_at_ms = Some(now_ms());
                page.health = Some(health);
                page.error = None;
            }
            // The last good picture stays, marked as old by its time.
            Err(error) => page.error = Some(error),
        }
    }
}

pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}
