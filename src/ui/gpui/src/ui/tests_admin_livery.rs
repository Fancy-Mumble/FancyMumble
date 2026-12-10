//! The Livery page of the administration: the server's name, line,
//! greeting, chips and colours, changed and sent as only what differs, and
//! the card a connecting client sees, painted as it will be.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::admin_pages::AdminPage;
use super::tests::{click, shell};
use crate::demo::DemoEngine;
use crate::livery::{Rgb, TagTone};
use crate::rights::{Right, Rights};

/// The settings, on the Livery page, as a click on its entry opens them;
/// the server on screen wears the demo's made-up livery when `worn`.
fn livery_page(
    cx: &mut TestAppContext,
    worn: bool,
) -> (
    Entity<Shell>,
    std::sync::Arc<DemoEngine>,
    &mut VisualTestContext,
) {
    let (shell, engine, cx) = shell(cx);
    if worn {
        engine.liveries(|liveries| {
            liveries.live = Some((
                "magical.rocks:64738".to_owned(),
                crate::demo::livery::made_up(),
            ));
        });
    }
    // Tall enough that the colours, at the foot of the page, are on screen.
    cx.simulate_resize(gpui::size(gpui::px(1400.0), gpui::px(1800.0)));
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-livery");
    (shell, engine, cx)
}

/// The livery the demo server holds now.
fn held(engine: &DemoEngine) -> std::sync::Arc<crate::livery::Livery> {
    engine
        .liveries(|liveries| liveries.live.clone())
        .expect("a livery")
        .1
}

#[gpui::test]
fn the_servers_livery_is_shown_with_its_card(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = livery_page(cx, true);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.admin_page(), Some(AdminPage::Livery));
        let page = shell.livery_page().expect("the Livery page");
        assert_eq!(page.draft.name, "Kumo Lounge");
        assert_eq!(page.draft.tags.len(), 4);
        assert_eq!(page.version, 4);
        assert!(!page.dirty());
    });
    assert!(cx.debug_bounds("livery-preview").is_some());
    assert!(cx.debug_bounds("livery-admin-banner").is_some());
    assert!(
        cx.debug_bounds("livery-add-tag").is_none(),
        "four chips are all a server keeps"
    );
}

#[gpui::test]
fn only_what_changed_is_sent_and_the_servers_push_is_shown(cx: &mut TestAppContext) {
    let (shell, engine, cx) = livery_page(cx, true);
    click(cx, "livery-name");
    cx.simulate_keystrokes("ctrl-a R o c k s");
    shell.read_with(cx, |shell, _| {
        assert!(shell.livery_page().expect("the page").dirty());
    });
    click(cx, "livery-save");
    let livery = held(&engine);
    assert_eq!(livery.name.as_deref(), Some("Rocks"));
    assert_eq!(
        livery.tagline.as_deref(),
        Some("Clouds, tea and late-night voice chat"),
        "what was not changed stays"
    );
    shell.read_with(cx, |shell, _| {
        let page = shell.livery_page().expect("the page");
        assert_eq!(page.version, 5, "the server's push is read");
        assert!(!page.dirty());
    });
}

#[gpui::test]
fn a_chip_is_added_toned_and_taken_away(cx: &mut TestAppContext) {
    let (shell, engine, cx) = livery_page(cx, false);
    click(cx, "livery-add-tag");
    click(cx, "livery-tag-0-label");
    cx.simulate_keystrokes("E U");
    click(cx, "livery-tag-0-ACCENT");
    click(cx, "livery-save");
    let tags = held(&engine).tags.clone();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].label.as_ref(), "EU");
    assert_eq!(tags[0].tone, TagTone::Accent);
    click(cx, "livery-tag-remove-0");
    shell.read_with(cx, |shell, _| {
        assert!(shell.livery_page().expect("the page").draft.tags.is_empty());
    });
}

#[gpui::test]
fn a_dim_accent_is_kept_but_said_to_be_lightened(cx: &mut TestAppContext) {
    let (shell, engine, cx) = livery_page(cx, false);
    click(cx, "livery-colours");
    shell.read_with(cx, |shell, _| {
        let page = shell.livery_page().expect("the page");
        assert_eq!(
            page.draft.dark.accent, "#41b4f9",
            "the stock accent to begin from"
        );
    });
    click(cx, "livery-dark-accent");
    click(cx, "livery-hex-accent");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("#202020");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let page = shell.livery_page().expect("the page");
        assert_eq!(page.open, Some(super::admin_pages::LiverySlot::Accent));
        assert_eq!(page.draft.dark.accent, "#202020");
    });
    assert!(cx.debug_bounds("livery-clamped").is_some());
    click(cx, "livery-save");
    let dark = held(&engine).dark.expect("dark colours");
    assert_eq!(
        dark.accent,
        Some(Rgb([0x20, 0x20, 0x20])),
        "stored as written"
    );
    // Off clears every colour.
    click(cx, "livery-colours");
    shell.read_with(cx, |shell, _| {
        let page = shell.livery_page().expect("the page");
        assert!(!page.draft.coloured());
        assert!(page.open.is_none());
    });
}

#[gpui::test]
fn a_change_that_does_not_go_out_says_why(cx: &mut TestAppContext) {
    let (_shell, engine, cx) = livery_page(cx, false);
    engine.server_admin().livery_refused = Some("Not connected".to_owned());
    click(cx, "livery-tagline");
    cx.simulate_keystrokes("h i");
    click(cx, "livery-save");
    assert!(cx.debug_bounds("livery-error").is_some());
}

#[gpui::test]
fn the_livery_is_offered_only_to_who_may_write_the_roots_rules(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine.alter_channel(0, |channel| {
        channel.rights = Rights::only(&[Right::REGISTER, Right::BAN]);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-,");
    assert!(cx.debug_bounds("admin-livery").is_none());
    shell.update(cx, |shell, cx| {
        shell.open_admin_page(AdminPage::Livery, cx);
    });
    shell.read_with(cx, |shell, _| {
        assert_ne!(shell.admin_page(), Some(AdminPage::Livery));
    });
}
