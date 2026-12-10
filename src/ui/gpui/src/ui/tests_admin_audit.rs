//! The Audit log page, as the web UI's `AuditAdmin`: an unfiltered list to
//! begin with, the simple search and SQL, quick filters that write the
//! search, more pages, the live tail, an entry opened, and the hash chain.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::admin_pages::AdminPage;
use super::tests::{click, shell};
use crate::demo::DemoEngine;
use crate::engine::{AdminNews, AuditEntry, AuditPage, AuditQuery};

fn audit_page(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    std::sync::Arc<DemoEngine>,
    &mut VisualTestContext,
) {
    let (shell, engine, cx) = shell(cx);
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-auditLog");
    (shell, engine, cx)
}

fn asked(engine: &DemoEngine) -> Vec<AuditQuery> {
    engine.admin_desk(|desk| desk.audit.asked.clone())
}

fn ids(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<u64> {
    shell.read_with(cx, |shell, _| {
        shell
            .audit_page()
            .expect("the Audit log page")
            .entries
            .iter()
            .map(|entry| entry.id)
            .collect()
    })
}

/// Type `text` into the search and press Enter.
fn search(cx: &mut VisualTestContext, text: &str) {
    click(cx, "input-category = \"ban\" and ts > now-7d");
    cx.simulate_input(text);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[gpui::test]
fn the_page_opens_on_every_entry_newest_first(cx: &mut TestAppContext) {
    let (shell, engine, cx) = audit_page(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.admin_page()),
        Some(AdminPage::AuditLog)
    );
    let first = asked(&engine).first().cloned().expect("asked");
    assert_eq!(first.limit, Some(200));
    assert_eq!(first.subscribe, Some(false));
    assert!(first.query_id.is_some());
    assert!(first.categories.is_empty() && first.severity.is_none());
    assert_eq!(ids(&shell, cx), [5, 4, 3, 2, 1]);
    assert!(cx.debug_bounds("audit-entries").is_some());
    assert!(cx.debug_bounds("audit-more").is_none(), "nothing more");
}

#[gpui::test]
fn a_simple_search_is_lowered_and_sql_goes_as_it_is(cx: &mut TestAppContext) {
    let (shell, engine, cx) = audit_page(cx);
    search(cx, "severity = warning");
    assert_eq!(
        asked(&engine)
            .last()
            .and_then(|query| query.severity.clone()),
        Some("warning".to_owned())
    );
    assert_eq!(ids(&shell, cx), [2]);
    shell.update(cx, |shell, cx| {
        shell.run_audit_search("category ~ ban and actor = Ada".to_owned(), cx);
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("audit-error").is_some(),
        "Ada is not connected, so her name means nobody"
    );
    shell.read_with(cx, |shell, _| {
        assert_eq!(
            shell
                .audit_page()
                .and_then(|page| page.parse_error.clone())
                .as_deref(),
            Some("Unknown actor \"Ada\" - use a numeric user id")
        );
    });
    shell.update(cx, |shell, cx| {
        shell.run_audit_search("category ~ ban and actor = 4".to_owned(), cx);
    });
    cx.run_until_parked();
    let last = asked(&engine).last().cloned().expect("asked");
    assert_eq!(last.categories, ["audit.ban"], "widened to what it names");
    assert_eq!(last.actor_user_id, Some(4));
    assert_eq!(ids(&shell, cx), [3]);
    shell.update(cx, |shell, cx| {
        shell.run_audit_search("SELECT * FROM audit_entries".to_owned(), cx);
    });
    cx.run_until_parked();
    assert_eq!(
        asked(&engine).last().and_then(|query| query.sql.clone()),
        Some("SELECT * FROM audit_entries".to_owned())
    );
}

#[gpui::test]
fn a_quick_filter_writes_the_search_and_runs_it(cx: &mut TestAppContext) {
    let (shell, engine, cx) = audit_page(cx);
    shell.update(cx, |shell, cx| {
        shell.audit_quick_filter(|filters| filters.severity = "critical".to_owned(), cx);
    });
    cx.run_until_parked();
    assert_eq!(
        asked(&engine)
            .last()
            .and_then(|query| query.severity.clone()),
        Some("critical".to_owned())
    );
    let text = shell.read_with(cx, |shell, cx| {
        shell
            .audit_page()
            .expect("page")
            .search
            .read(cx)
            .text()
            .to_owned()
    });
    assert_eq!(text, "severity = critical");
    assert_eq!(ids(&shell, cx), [3]);
    assert!(cx.debug_bounds("audit-quick-filters").is_some());
}

#[gpui::test]
fn more_is_asked_before_the_last_and_added_under_it(cx: &mut TestAppContext) {
    let (shell, engine, cx) = audit_page(cx);
    let last_id = asked(&engine)
        .last()
        .and_then(|query| query.query_id.clone());
    let entry = |id: u64| AuditEntry {
        id,
        category: "audit.kick".to_owned(),
        severity: "info".to_owned(),
        source: "server".to_owned(),
        ..AuditEntry::default()
    };
    shell.update(cx, |shell, cx| {
        shell.admin_news(
            AdminNews::AuditPage(AuditPage {
                query_id: last_id,
                entries: vec![entry(20), entry(19)],
                has_more: true,
                next_before_id: Some(19),
                ..AuditPage::default()
            }),
            cx,
        );
    });
    cx.run_until_parked();
    click(cx, "audit-more");
    let more = asked(&engine).last().cloned().expect("asked");
    assert_eq!(more.before_id, Some(19));
    assert_eq!(more.subscribe, Some(false));
    assert_eq!(ids(&shell, cx), [20, 19, 5, 4, 3, 2, 1], "added under");
    // An answer to a query nobody waits on any more is not listened to.
    shell.update(cx, |shell, cx| {
        shell.admin_news(
            AdminNews::AuditPage(AuditPage {
                query_id: Some("stale".to_owned()),
                entries: vec![entry(99)],
                ..AuditPage::default()
            }),
            cx,
        );
    });
    assert_eq!(ids(&shell, cx), [20, 19, 5, 4, 3, 2, 1]);
}

#[gpui::test]
fn the_live_tail_adds_new_entries_on_top_while_it_is_on(cx: &mut TestAppContext) {
    let (shell, engine, cx) = audit_page(cx);
    let tell = |shell: &Entity<Shell>, cx: &mut VisualTestContext, id: u64| {
        shell.update(cx, |shell, cx| {
            shell.admin_news(
                AdminNews::AuditEntry(AuditEntry {
                    id,
                    ..AuditEntry::default()
                }),
                cx,
            );
        });
    };
    tell(&shell, cx, 6);
    assert_eq!(ids(&shell, cx)[0], 5, "not while it is off");
    click(cx, "audit-live");
    assert_eq!(
        asked(&engine).last().and_then(|query| query.subscribe),
        Some(true)
    );
    tell(&shell, cx, 6);
    tell(&shell, cx, 6);
    assert_eq!(ids(&shell, cx), [6, 5, 4, 3, 2, 1], "once");
}

#[gpui::test]
fn an_entry_opens_with_all_it_records(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = audit_page(cx);
    click(cx, "audit-open-0");
    assert!(cx.debug_bounds("audit-detail").is_some());
    shell.read_with(cx, |shell, _| {
        let page = shell.audit_page().expect("page");
        assert_eq!(page.opened().map(|entry| entry.id), Some(5));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("audit-detail").is_none());
}

#[gpui::test]
fn the_hash_chain_is_checked_on_the_configuration_half(cx: &mut TestAppContext) {
    let (shell, engine, cx) = audit_page(cx);
    click(cx, "audit-half-1");
    click(cx, "audit-verify");
    assert_eq!(
        asked(&engine).last().and_then(|query| query.verify_chain),
        Some(true)
    );
    assert!(cx.debug_bounds("audit-chain-status").is_some());
    shell.read_with(cx, |shell, _| {
        let chain = &shell.audit_page().expect("page").chain;
        assert_eq!(chain.ok, Some(true));
        assert_eq!(chain.height, Some(5));
    });
    // The check's answer is not a page of results.
    assert_eq!(ids(&shell, cx), [5, 4, 3, 2, 1]);
}

#[gpui::test]
fn the_audit_log_is_offered_only_by_a_server_that_keeps_one(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine.admin_desk(|desk| {
        desk.facts.fancy_version = Some(crate::engine::fancy_version(0, 4, 1));
    });
    cx.simulate_keystrokes("ctrl-,");
    cx.run_until_parked();
    assert!(cx.debug_bounds("admin-auditLog").is_none());
    shell.update(cx, |shell, cx| {
        shell.open_admin_page(AdminPage::AuditLog, cx)
    });
    shell.read_with(cx, |shell, _| assert_eq!(shell.admin_page(), None));
    assert!(asked(&engine).is_empty());
}
