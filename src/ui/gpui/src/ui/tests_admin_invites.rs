//! The Invites page of the administration: every open invite, revoked
//! from its row, and what the page says where the server has none.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::admin_pages::AdminPage;
use super::tests::{click, shell};
use crate::demo::DemoEngine;
use crate::rights::{Right, Rights};

/// The settings, on the Invites page. Its entry is the column's last, below
/// the foot of the test's window, so the page is opened as the entry opens
/// it rather than by a click.
fn invites_page(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    std::sync::Arc<DemoEngine>,
    &mut VisualTestContext,
) {
    let (shell, engine, cx) = shell(cx);
    cx.simulate_keystrokes("ctrl-,");
    assert!(cx.debug_bounds("admin-invites").is_some(), "the entry is listed");
    shell.update(cx, |shell, cx| shell.open_admin_page(AdminPage::Invites, cx));
    cx.run_until_parked();
    (shell, engine, cx)
}

/// The codes the page lists, top to bottom.
fn codes(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        let page = shell.invites_page().expect("the Invites page");
        page.invites
            .iter()
            .map(|invite| invite.code.clone())
            .collect()
    })
}

#[gpui::test]
fn everybodys_invites_are_listed_with_where_they_lead(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = invites_page(cx);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.admin_page(), Some(AdminPage::Invites));
        assert_eq!(shell.invite_channel(0).as_ref(), "Default landing");
        assert!(!shell.invites_page().expect("the page").loading);
    });
    assert_eq!(codes(&shell, cx), ["k7Qm2xRb", "Fa93LpZe", "u2Vn8sKd"]);
    assert!(cx.debug_bounds("invite-revoke-1").is_some());
    assert!(cx.debug_bounds("invites-empty").is_none());
}

#[gpui::test]
fn an_invite_is_revoked_from_its_row_and_refresh_reads_the_list_again(cx: &mut TestAppContext) {
    let (shell, engine, cx) = invites_page(cx);
    click(cx, "invite-revoke-1");
    assert_eq!(codes(&shell, cx), ["k7Qm2xRb", "u2Vn8sKd"]);
    assert_eq!(engine.server_admin().invites.len(), 2, "gone on the server");
    // One made elsewhere meanwhile is listed once the list is read again.
    engine.server_admin().invites.clear();
    click(cx, "invites-refresh");
    assert!(codes(&shell, cx).is_empty());
    assert!(cx.debug_bounds("invites-empty").is_some());
}

#[gpui::test]
fn a_server_with_invites_off_says_where_to_switch_them_on(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine.server_admin().invites_off = true;
    cx.simulate_keystrokes("ctrl-,");
    shell.update(cx, |shell, cx| shell.open_admin_page(AdminPage::Invites, cx));
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let notice = shell.invites_page().expect("the page").notice.clone();
        assert!(
            notice.is_some_and(|notice| notice.contains("Server settings")),
            "points to the settings"
        );
    });
    assert!(cx.debug_bounds("invites-empty").is_some());
}

#[gpui::test]
fn a_server_that_never_answers_is_said_to_have_no_invite_links(cx: &mut TestAppContext) {
    let (shell, engine, cx) = invites_page(cx);
    // A server that predates invites answers nothing at all.
    engine.server_admin().invites_silent = true;
    click(cx, "invites-refresh");
    shell.read_with(cx, |shell, _| {
        assert!(shell.invites_page().expect("the page").loading);
    });
    cx.executor()
        .advance_clock(super::admin_pages::INVITES_DEADLINE);
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let page = shell.invites_page().expect("the page");
        assert!(!page.loading && page.invites.is_empty());
        assert!(
            page.notice
                .as_ref()
                .is_some_and(|notice| notice.contains("does not support"))
        );
    });
}

#[gpui::test]
fn invites_are_offered_only_to_who_may_write_the_roots_rules(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine.alter_channel(0, |channel| {
        channel.rights = Rights::only(&[Right::REGISTER, Right::BAN]);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-,");
    assert!(cx.debug_bounds("admin-invites").is_none());
    shell.update(cx, |shell, cx| {
        shell.open_admin_page(AdminPage::Invites, cx)
    });
    shell.read_with(cx, |shell, _| {
        assert_ne!(shell.admin_page(), Some(AdminPage::Invites));
    });
}
