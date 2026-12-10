//! The Audit log page's state: the search, the entries it found, the live
//! tail, the entry open, and the hash chain's last check. The web UI's
//! `AuditAdmin` and `auditStore`.
//!
//! The search is the web client's: simple-mode text read by
//! [`crate::audit_query`], or SQL sent as it is where the server allows.
//! Every answer carries the id it was asked with, and only the last asking
//! is listened to, so a slow answer never paints over a newer one.

use gpui::{AppContext as _, Context, Entity, SharedString, Subscription};

use super::super::Shell;
use super::super::text_input::{InputEvent, TextInput};
use crate::audit_query::{self, Filters};
use crate::engine::{AuditEntry, AuditFacts, AuditPage, AuditQuery};
use crate::words::t;

/// How many entries a page asks for: the web UI's `AUDIT_PAGE_LIMIT`.
pub(in crate::ui) const PAGE_LIMIT: u32 = 200;

/// The most entries kept: the web UI's `MAX_ENTRIES`.
const MOST_KEPT: usize = 5_000;

/// The categories every server records, offered whatever has been seen:
/// the web UI's `KNOWN_CATEGORIES`.
pub(in crate::ui) const KNOWN_CATEGORIES: [&str; 19] = [
    "audit.ban",
    "audit.kick",
    "audit.mute_deafen_suppress",
    "audit.move",
    "audit.acl",
    "audit.channel",
    "audit.register",
    "audit.config",
    "audit.profile",
    "audit.plugin_admin",
    "audit.plugin_action",
    "audit.pchat_moderation",
    "audit.access",
    "signal.report",
    "signal.mute",
    "signal.block",
    "signal.hide",
    "signal.deafen_from",
    "signal.raw_edges",
];

/// Which half of the page is on show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Half {
    Results,
    Config,
}

/// How the last check of the hash chain went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::ui) struct Chain {
    pub verifying: bool,
    pub ok: Option<bool>,
    pub height: Option<u64>,
    pub error: Option<String>,
}

/// The page's state.
pub(in crate::ui) struct Audit {
    pub half: Half,
    pub search: Entity<TextInput>,
    _watch: Subscription,
    /// What the text says, as pills would: the last that read.
    pub filters: Filters,
    pub entries: Vec<AuditEntry>,
    pub has_more: bool,
    next_before_id: Option<u64>,
    pub loading: bool,
    pub loading_more: bool,
    /// Why the search could not be read.
    pub parse_error: Option<SharedString>,
    /// Why the server could not answer it.
    pub error: Option<SharedString>,
    pub live: bool,
    /// The last query sent, which an answer must carry the id of.
    last: Option<AuditQuery>,
    verify_id: Option<String>,
    pub chain: Chain,
    pub facts: Option<AuditFacts>,
    /// The entry open, by id.
    pub open: Option<u64>,
    asked: u64,
}

impl Audit {
    /// Put away the entry open. Says whether there was one.
    pub(super) fn dismiss(&mut self) -> bool {
        self.open.take().is_some()
    }

    /// Whether what is typed goes to the server as SQL: only where it
    /// allows that.
    pub(in crate::ui) fn sql_mode(&self, typed: &str) -> bool {
        self.facts.is_some_and(|facts| facts.advanced_sql_available) && audit_query::is_sql(typed)
    }

    /// The entry open.
    pub(in crate::ui) fn opened(&self) -> Option<&AuditEntry> {
        let id = self.open?;
        self.entries.iter().find(|entry| entry.id == id)
    }

    fn stamp(&mut self) -> String {
        self.asked += 1;
        format!("gpui-audit-{}", self.asked)
    }

    /// Take a page, when it answers the last query asked.
    fn take(&mut self, page: AuditPage) {
        if self.verify_id.is_some() && page.query_id == self.verify_id {
            self.verify_id = None;
            self.chain = Chain {
                verifying: false,
                ok: Some(page.error.is_none() && page.chain_ok.unwrap_or(false)),
                height: page.chain_height,
                error: page.error.or(page.chain_error),
            };
            return;
        }
        let Some(last) = self.last.as_ref() else {
            return;
        };
        if page.query_id != last.query_id {
            return;
        }
        let appending = last.before_id.is_some();
        self.loading = false;
        self.loading_more = false;
        if let Some(error) = page.error {
            self.error = Some(error.into());
            return;
        }
        if appending {
            self.entries.extend(page.entries);
        } else {
            self.entries = page.entries;
        }
        self.entries.truncate(MOST_KEPT);
        self.has_more = page.has_more;
        self.next_before_id = page.next_before_id;
        self.error = None;
    }

    /// A new entry, for the live tail: newest first, never twice.
    fn tail(&mut self, entry: AuditEntry) {
        if !self.live || self.entries.iter().any(|kept| kept.id == entry.id) {
            return;
        }
        self.entries.insert(0, entry);
        self.entries.truncate(MOST_KEPT);
    }
}

impl Shell {
    pub(in crate::ui) fn audit_page(&self) -> Option<&Audit> {
        self.panels.admin_page.as_ref()?.audit.as_ref()
    }

    pub(in crate::ui) fn audit_page_mut(&mut self) -> Option<&mut Audit> {
        self.panels.admin_page.as_mut()?.audit.as_mut()
    }

    /// Whether the server keeps an audit log this client can read.
    pub(in crate::ui) fn audit_log_supported(&self) -> bool {
        crate::engine::audit_log_supported(self.engine.server_facts())
    }

    /// Make the page, and open it on an unfiltered list rather than an
    /// empty table waiting for a click.
    pub(super) fn open_audit(&mut self, cx: &mut Context<Self>) {
        let search = cx.new(|cx| TextInput::new(t!("category = \"ban\" and ts > now-7d"), cx));
        let watch = cx.subscribe(&search, |shell, field, event: &InputEvent, cx| {
            if let InputEvent::Submitted(_) = event {
                let typed = field.read(cx).text().to_owned();
                shell.run_audit_search(typed, cx);
            }
        });
        let facts = self.engine.audit_facts();
        if let Some(open) = self.panels.admin_page.as_mut() {
            open.audit = Some(Audit {
                half: Half::Results,
                search,
                _watch: watch,
                filters: Filters::default(),
                entries: Vec::new(),
                has_more: false,
                next_before_id: None,
                loading: false,
                loading_more: false,
                parse_error: None,
                error: None,
                live: false,
                last: None,
                verify_id: None,
                chain: Chain::default(),
                facts,
                open: None,
                asked: 0,
            });
        }
        self.run_audit_filters(&Filters::default(), cx);
    }

    /// Show one half of the page.
    pub(super) fn audit_half(&mut self, half: Half, cx: &mut Context<Self>) {
        if let Some(page) = self.audit_page_mut() {
            page.half = half;
        }
        cx.notify();
    }

    /// Search as `typed` says: SQL as it is where the server takes it, else
    /// the text read into filters. Text that cannot be read leaves the
    /// filters as they stood, as the web UI does.
    pub(in crate::ui) fn run_audit_search(&mut self, typed: String, cx: &mut Context<Self>) {
        let Some(page) = self.audit_page_mut() else {
            return;
        };
        page.half = Half::Results;
        page.open = None;
        if page.sql_mode(&typed) {
            page.parse_error = None;
            let query = AuditQuery {
                sql: Some(typed),
                ..AuditQuery::default()
            };
            self.send_audit_query(query, cx);
            return;
        }
        let filters = match audit_query::parse(&typed) {
            Ok(filters) => {
                page.filters = filters.clone();
                filters
            }
            Err(_) => page.filters.clone(),
        };
        self.run_audit_filters(&filters, cx);
    }

    /// A quick filter changed: write the canonical text for the filters
    /// into the search, and search by them at once.
    pub(in crate::ui) fn audit_quick_filter(
        &mut self,
        change: impl FnOnce(&mut Filters),
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.audit_page_mut() else {
            return;
        };
        change(&mut page.filters);
        let filters = page.filters.clone();
        let text = audit_query::serialize(&filters);
        page.search.update(cx, |field, cx| {
            field.set_text(text);
            cx.notify();
        });
        self.run_audit_filters(&filters, cx);
    }

    /// Search by `filters`.
    fn run_audit_filters(&mut self, filters: &Filters, cx: &mut Context<Self>) {
        let users = self.snapshot.users.clone();
        let resolve = |name: &str| {
            let lower = name.to_lowercase();
            users
                .iter()
                .find(|user| user.name.to_lowercase() == lower)
                .and_then(|user| user.account)
        };
        let Some(page) = self.audit_page_mut() else {
            return;
        };
        page.open = None;
        let mut known: Vec<&str> = KNOWN_CATEGORIES.to_vec();
        for entry in &page.entries {
            if !entry.category.is_empty() && !known.contains(&entry.category.as_str()) {
                known.push(&entry.category);
            }
        }
        let lowered = audit_query::lower(filters, resolve, Some(PAGE_LIMIT), &known, now_ms());
        match lowered {
            Ok(query) => {
                page.parse_error = None;
                self.send_audit_query(query, cx);
            }
            Err(why) => {
                page.parse_error = Some(why.0.into());
                cx.notify();
            }
        }
    }

    /// Send `query` as the last one asked: a fresh page, with the live
    /// tail as it is set.
    fn send_audit_query(&mut self, mut query: AuditQuery, cx: &mut Context<Self>) {
        let Some(page) = self.audit_page_mut() else {
            return;
        };
        query.query_id = Some(page.stamp());
        query.limit = query.limit.or(Some(PAGE_LIMIT));
        query.subscribe = Some(page.live);
        query.before_id = None;
        page.loading = true;
        page.error = None;
        page.last = Some(query.clone());
        self.engine.audit_query(query);
        cx.notify();
    }

    /// Ask for the page after the last.
    pub(super) fn audit_load_more(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.audit_page_mut() else {
            return;
        };
        let (Some(last), Some(before)) = (page.last.clone(), page.next_before_id) else {
            return;
        };
        if !page.has_more || page.loading_more {
            return;
        }
        let query = AuditQuery {
            query_id: Some(page.stamp()),
            before_id: Some(before),
            subscribe: Some(false),
            ..last
        };
        page.loading_more = true;
        page.last = Some(query.clone());
        self.engine.audit_query(query);
        cx.notify();
    }

    /// Turn the live tail on or off, asking the last query again with it.
    pub(super) fn audit_set_live(&mut self, live: bool, cx: &mut Context<Self>) {
        let Some(page) = self.audit_page_mut() else {
            return;
        };
        page.live = live;
        let Some(last) = page.last.clone() else {
            return cx.notify();
        };
        let query = AuditQuery {
            query_id: Some(page.stamp()),
            before_id: None,
            subscribe: Some(live),
            ..last
        };
        page.loading = true;
        page.last = Some(query.clone());
        self.engine.audit_query(query);
        cx.notify();
    }

    /// Have the server check its hash chain.
    pub(super) fn audit_verify_chain(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.audit_page_mut() else {
            return;
        };
        let id = page.stamp();
        page.verify_id = Some(id.clone());
        page.chain.verifying = true;
        self.engine.audit_query(AuditQuery {
            query_id: Some(id),
            limit: Some(1),
            verify_chain: Some(true),
            ..AuditQuery::default()
        });
        cx.notify();
    }

    /// Open the entry `id`, or close it.
    pub(super) fn audit_open(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        if let Some(page) = self.audit_page_mut() {
            page.open = id;
        }
        cx.notify();
    }

    /// A page of the log arrived.
    pub(super) fn audit_took_page(&mut self, page: AuditPage) {
        if let Some(audit) = self.audit_page_mut() {
            audit.take(page);
        }
    }

    /// A new entry, for the live tail.
    pub(super) fn audit_took_entry(&mut self, entry: AuditEntry) {
        if let Some(audit) = self.audit_page_mut() {
            audit.tail(entry);
        }
    }

    /// What the server says of its log changed; an older word is stale.
    pub(super) fn audit_took_facts(&mut self, facts: AuditFacts) {
        if let Some(audit) = self.audit_page_mut()
            && audit
                .facts
                .is_none_or(|known| facts.revision >= known.revision)
        {
            audit.facts = Some(facts);
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}
