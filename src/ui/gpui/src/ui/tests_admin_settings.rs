//! The Server settings page of the administration: the form the server
//! describes, what changed going back, and what the page says while the
//! server is silent.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::admin_pages::AdminPage;
use super::tests::{click, shell};
use crate::demo::DemoEngine;
use crate::rights::{Right, Rights};

/// The settings, on the Server settings page, as a click on its entry
/// opens them.
fn settings_page(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    std::sync::Arc<DemoEngine>,
    &mut VisualTestContext,
) {
    let (shell, engine, cx) = shell(cx);
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-serverSettings");
    (shell, engine, cx)
}

/// What the server keeps for the setting `key`.
fn kept(engine: &DemoEngine, key: &str) -> Option<String> {
    engine
        .server_admin()
        .settings
        .settings
        .iter()
        .find(|setting| setting.key == key)
        .and_then(|setting| setting.value.clone())
}

/// How many settings are waiting to be saved.
fn waiting(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |shell, _| {
        shell.settings_page().expect("the page").changed().len()
    })
}

#[gpui::test]
fn the_settings_are_asked_for_and_drawn_as_the_server_describes_them(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = settings_page(cx);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.admin_page(), Some(AdminPage::ServerSettings));
        let page = shell.settings_page().expect("the page");
        assert!(page.snapshot.is_some(), "the server answered");
        let groups: Vec<&str> = page.groups().into_iter().map(|(group, _)| group).collect();
        assert_eq!(
            groups,
            [
                "General",
                "Limits",
                "Voice",
                "Access",
                "Plugin: fancy-live-doc"
            ]
        );
    });
    for control in [
        "setting-registername",
        "setting-welcome_text",
        "setting-registerlocation",
        "setting-users",
        "setting-allowhtml",
        "setting-codec",
        "setting-serverpassword",
        "setting-plugin.fancy-live-doc.rules",
    ] {
        assert!(cx.debug_bounds(control).is_some(), "{control}");
    }
    // Nothing changed: nothing to save.
    assert_eq!(waiting(&shell, cx), 0);
    assert!(cx.debug_bounds("settings-saved").is_none());
}

#[gpui::test]
fn only_what_changed_is_saved_and_the_servers_answer_replaces_it(cx: &mut TestAppContext) {
    let (shell, engine, cx) = settings_page(cx);
    click(cx, "setting-registername");
    cx.simulate_keystrokes("ctrl-a R o c k s");
    click(cx, "setting-allowhtml");
    assert_eq!(waiting(&shell, cx), 2);
    // Typed back as it was is no change.
    click(cx, "setting-allowhtml");
    assert_eq!(waiting(&shell, cx), 1);
    click(cx, "settings-save");
    assert_eq!(kept(&engine, "registername").as_deref(), Some("Rocks"));
    assert_eq!(kept(&engine, "allowhtml").as_deref(), Some("true"));
    shell.read_with(cx, |shell, _| {
        let page = shell.settings_page().expect("the page");
        assert!(!page.busy);
        assert!(page.edits.is_empty(), "the new revision outdates them");
        assert_eq!(page.snapshot.as_ref().map(|held| held.revision), Some(2));
    });
    assert!(cx.debug_bounds("settings-saved").is_some());
}

#[gpui::test]
fn a_password_goes_only_once_something_is_typed(cx: &mut TestAppContext) {
    let (shell, engine, cx) = settings_page(cx);
    click(cx, "setting-serverpassword");
    cx.simulate_keystrokes("x backspace");
    assert_eq!(waiting(&shell, cx), 0, "an empty box leaves it as it is");
    cx.simulate_keystrokes("s e s a m e");
    click(cx, "settings-save");
    assert_eq!(
        engine.server_admin().secrets,
        [("serverpassword".to_owned(), "sesame".to_owned())]
    );
    assert_eq!(kept(&engine, "serverpassword"), None, "never said back");
}

#[gpui::test]
fn a_number_takes_digits_and_a_choice_and_a_country_are_chosen(cx: &mut TestAppContext) {
    let (shell, engine, cx) = settings_page(cx);
    click(cx, "setting-users");
    cx.simulate_keystrokes("ctrl-a 2 x 5");
    shell.read_with(cx, |shell, _| {
        let page = shell.settings_page().expect("the page");
        assert_eq!(page.edits.get("users").map(String::as_str), Some("25"));
    });
    click(cx, "setting-codec");
    click(cx, "setting-codec-1");
    click(cx, "setting-registerlocation");
    // "-", then the countries by name: Afghanistan, Åland, Albania.
    click(cx, "setting-registerlocation-3");
    click(cx, "settings-save");
    assert_eq!(kept(&engine, "users").as_deref(), Some("25"));
    assert_eq!(kept(&engine, "codec").as_deref(), Some("celt"));
    assert_eq!(kept(&engine, "registerlocation").as_deref(), Some("al"));
}

#[gpui::test]
fn markup_is_written_as_source_and_shown_as_it_will_look(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = settings_page(cx);
    click(cx, "setting-welcome_text-preview");
    assert!(cx.debug_bounds("setting-welcome_text-shown").is_some());
    shell.read_with(cx, |shell, _| {
        let page = shell.settings_page().expect("the page");
        let read = page.previews.get("welcome_text").expect("previewing");
        assert!(
            read.as_ref()
                .is_some_and(|read| read.plain().contains("Be kind"))
        );
    });
    click(cx, "setting-welcome_text-source");
    assert!(cx.debug_bounds("setting-welcome_text-shown").is_none());
    assert!(cx.debug_bounds("setting-welcome_text").is_some());
}

#[gpui::test]
fn a_silent_server_is_said_to_have_no_settings_once_it_had_its_time(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine.server_admin().silent = true;
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-serverSettings");
    shell.read_with(cx, |shell, _| {
        assert!(!shell.settings_page().expect("the page").loaded, "loading");
    });
    cx.executor()
        .advance_clock(super::admin_pages::SETTINGS_ANSWER);
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let page = shell.settings_page().expect("the page");
        assert!(page.loaded && page.snapshot.is_none());
    });
}

#[gpui::test]
fn the_settings_are_offered_only_to_who_may_write_the_roots_rules(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine.alter_channel(0, |channel| {
        channel.rights = Rights::only(&[Right::REGISTER, Right::BAN]);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-,");
    assert!(cx.debug_bounds("admin-serverSettings").is_none());
    shell.update(cx, |shell, cx| {
        shell.open_admin_page(AdminPage::ServerSettings, cx);
    });
    shell.read_with(cx, |shell, _| {
        assert_ne!(shell.admin_page(), Some(AdminPage::ServerSettings))
    });
}
