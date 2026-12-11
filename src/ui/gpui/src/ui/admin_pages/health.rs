//! The Server health page's state: the server's own picture of itself, as
//! its health collector last saw it, asked again every few seconds for as
//! long as the page is open, and the order its services are listed in.
//!
//! What it holds is the last answer and nothing older: the server keeps the
//! hour of history itself and sends it with every answer, so the page keeps
//! no series of its own and lets go of it all when it closes.

use std::rc::{Rc, Weak};
use std::time::Duration;

use gpui::{Context, SharedString};

use super::super::Shell;
use super::super::kit::table::{Direction, Widths};
use crate::engine::ServerHealth;

/// How often the page asks, unless the server says it looks less often.
pub(in crate::ui) const ASK_EVERY: Duration = Duration::from_secs(5);

/// The least time between asks, whatever the server says.
const ASK_AT_MOST_EVERY: Duration = Duration::from_secs(2);

/// What the services can be put in order by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum SortKey {
    State,
    Service,
    Check,
    Load,
}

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
    /// The order the services are listed in, and which way it runs.
    pub sort: (SortKey, Direction),
    /// The services of the last answer, as indices into it, in that order.
    pub order: Vec<usize>,
    /// The table's columns, measured over the last answer.
    pub widths: Widths,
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

    /// Put the services in the page's order: the troubled first, to begin
    /// with.
    fn reorder(&mut self) {
        let Some(health) = &self.health else {
            self.order.clear();
            return;
        };
        let services = &health.services;
        let mut order: Vec<usize> = (0..services.len()).collect();
        let (key, direction) = self.sort;
        order.sort_by(|one, other| {
            let (one, other) = (&services[*one], &services[*other]);
            let by = match key {
                SortKey::State => super::health_view::severity(one.state)
                    .cmp(&super::health_view::severity(other.state)),
                SortKey::Service => one.service.cmp(&other.service),
                SortKey::Check => one.latency_us.cmp(&other.latency_us),
                SortKey::Load => super::health_view::fullness(&one.load)
                    .total_cmp(&super::health_view::fullness(&other.load)),
            };
            let by = if direction == Direction::Down {
                by.reverse()
            } else {
                by
            };
            by.then_with(|| one.service.cmp(&other.service))
        });
        self.order = order;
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
                sort: (SortKey::State, Direction::Down),
                order: Vec::new(),
                widths: Widths::default(),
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
    pub(super) fn health_news(
        &mut self,
        answer: Result<ServerHealth, SharedString>,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.health_page_mut() else {
            return;
        };
        page.asking = false;
        match answer {
            Ok(health) => {
                page.read_at_ms = Some(now_ms());
                page.health = Some(health);
                page.error = None;
                page.reorder();
                self.measure_health(cx);
            }
            // The last good picture stays, marked as old by its time.
            Err(error) => page.error = Some(error),
        }
    }

    /// Put the services in order by `key`: the other way when they already
    /// are, else the way that column runs first.
    pub(super) fn sort_health(&mut self, key: SortKey, cx: &mut Context<Self>) {
        let Some(page) = self.health_page_mut() else {
            return;
        };
        page.sort = if page.sort.0 == key {
            (key, page.sort.1.turned())
        } else {
            (
                key,
                // Names A to Z; the worst state, slowest check and fullest
                // queue first.
                if key == SortKey::Service {
                    Direction::Up
                } else {
                    Direction::Down
                },
            )
        };
        page.reorder();
        cx.notify();
    }

    /// Measure the table's columns over the last answer.
    fn measure_health(&mut self, cx: &mut Context<Self>) {
        let theme = crate::theme::ActiveTheme::get(cx);
        let Some(page) = self.health_page() else {
            return;
        };
        let widths = super::health_view::widths(page, &theme, cx);
        if let Some(page) = self.health_page_mut() {
            page.widths = widths;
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
