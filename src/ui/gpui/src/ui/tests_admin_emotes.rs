//! The Emotes page of the administration: the server's own emotes, one
//! added from the form and one deleted after the dialog asks, and the page
//! offered only where the server keeps emotes and the user may manage them.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::admin_pages::AdminPage;
use super::tests::{click, shell};
use crate::demo::DemoEngine;
use crate::rights::{Right, Rights};

/// The settings, on the Emotes page, as a click on its entry opens them.
fn emotes_page(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    std::sync::Arc<DemoEngine>,
    &mut VisualTestContext,
) {
    let (shell, engine, cx) = shell(cx);
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-emotes");
    (shell, engine, cx)
}

/// The shortcodes the page lists, in order.
fn listed(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        shell
            .emotes_page()
            .and_then(|page| page.emotes.as_ref())
            .map(|emotes| {
                emotes
                    .iter()
                    .map(|emote| emote.shortcode.to_string())
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// Have the form hold the picture at `path`, as the system's dialog would.
fn choose(shell: &Entity<Shell>, path: &std::path::Path, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        if let Some(page) = shell.emotes_page_mut() {
            page.file = Some(path.to_owned());
        }
        cx.notify();
    });
    cx.run_until_parked();
}

/// What the sentence under the form says, if anything.
fn status(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Option<super::admin_pages::EmoteStatus> {
    shell.read_with(cx, |shell, _| {
        shell.emotes_page().and_then(|page| page.status.clone())
    })
}

#[gpui::test]
fn the_servers_emotes_are_listed(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = emotes_page(cx);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.admin_page(), Some(AdminPage::Emotes));
    });
    assert_eq!(listed(&shell, cx), ["partyRock", "cozyTea"]);
    assert!(cx.debug_bounds("emote-delete-cozyTea").is_some());
    assert!(cx.debug_bounds("emotes-empty").is_none());
}

#[gpui::test]
fn an_emote_is_deleted_once_the_dialog_is_answered(cx: &mut TestAppContext) {
    let (shell, engine, cx) = emotes_page(cx);
    click(cx, "emote-delete-partyRock");
    assert!(cx.debug_bounds("emote-delete-confirm").is_some());
    click(cx, "emote-delete-cancel");
    assert_eq!(
        engine.server_admin().emotes.len(),
        2,
        "kept when not confirmed"
    );
    click(cx, "emote-delete-partyRock");
    click(cx, "emote-delete-confirm");
    assert_eq!(listed(&shell, cx), ["cozyTea"]);
    assert!(matches!(
        status(&shell, cx),
        Some(super::admin_pages::EmoteStatus::Ok(said)) if said.contains(":partyRock:")
    ));
}

#[gpui::test]
fn the_form_says_what_is_missing_before_anything_goes(cx: &mut TestAppContext) {
    let (shell, engine, cx) = emotes_page(cx);
    click(cx, "emote-add");
    assert!(
        cx.debug_bounds("emote-status-failed").is_some(),
        "no picture"
    );
    choose(&shell, std::path::Path::new("clip.mp4"), cx);
    click(cx, "emote-add");
    assert!(matches!(
        status(&shell, cx),
        Some(super::admin_pages::EmoteStatus::Failed(said)) if said.contains("Unsupported")
    ));
    choose(&shell, std::path::Path::new("wave.png"), cx);
    click(cx, "emote-add");
    assert!(matches!(
        status(&shell, cx),
        Some(super::admin_pages::EmoteStatus::Failed(said)) if said.contains("required")
    ));
    assert_eq!(engine.server_admin().emotes.len(), 2, "nothing went");
}

#[gpui::test]
fn an_emote_is_added_and_the_form_is_emptied(cx: &mut TestAppContext) {
    let (shell, engine, cx) = emotes_page(cx);
    choose(&shell, std::path::Path::new("wave.png"), cx);
    click(cx, "emote-shortcode");
    cx.simulate_keystrokes("w a v e");
    click(cx, "emote-alias");
    cx.simulate_input("👋");
    cx.run_until_parked();
    click(cx, "emote-add");
    assert_eq!(listed(&shell, cx), ["partyRock", "cozyTea", "wave"]);
    assert_eq!(engine.server_admin().emotes[2].alias_emoji.as_ref(), "👋");
    shell.read_with(cx, |shell, cx| {
        let page = shell.emotes_page().expect("the page");
        assert!(!page.submitting);
        assert!(page.file.is_none());
        assert!(page.shortcode.read(cx).text().is_empty());
    });
    assert!(cx.debug_bounds("emote-status-ok").is_some());
}

#[gpui::test]
fn a_refusal_is_said(cx: &mut TestAppContext) {
    let (shell, engine, cx) = emotes_page(cx);
    engine.server_admin().emotes_refused = Some("403 - not allowed".to_owned());
    choose(&shell, std::path::Path::new("wave.gif"), cx);
    click(cx, "emote-shortcode");
    cx.simulate_keystrokes("w");
    click(cx, "emote-alias");
    cx.simulate_keystrokes("x");
    click(cx, "emote-add");
    assert!(matches!(
        status(&shell, cx),
        Some(super::admin_pages::EmoteStatus::Failed(said)) if said.contains("403")
    ));
}

#[gpui::test]
fn emotes_are_offered_only_where_the_server_keeps_them_to_who_may_manage_them(
    cx: &mut TestAppContext,
) {
    let (shell, engine, cx) = shell(cx);
    engine.server_admin().emotes_kept = false;
    cx.simulate_keystrokes("ctrl-,");
    assert!(
        cx.debug_bounds("admin-emotes").is_none(),
        "a server without them"
    );
    engine.server_admin().emotes_kept = true;
    engine.alter_channel(0, |channel| {
        channel.rights = Rights::only(&[Right::WRITE, Right::REGISTER]);
    });
    cx.run_until_parked();
    shell.update(cx, |shell, cx| {
        shell.open_admin_page(AdminPage::Emotes, cx);
    });
    shell.read_with(cx, |shell, _| {
        assert_ne!(shell.admin_page(), Some(AdminPage::Emotes));
    });
}
