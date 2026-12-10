//! The pages that look after the server itself, as the web UI's: its
//! plugins, the marketplace they come from, its file server and its audit
//! log. Each is offered to who the server would let use it, and changes
//! the server through the engine with the page following what it answers.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::admin_pages::AdminPage;
use super::tests::{click, shell};
use crate::demo::DemoEngine;
use crate::engine::PluginTask;
use crate::rights::{Right, Rights};

/// The settings, on the page `page`, as a click on its entry opens them.
fn on_page<'a>(
    page: &'static str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<Shell>,
    std::sync::Arc<DemoEngine>,
    &'a mut VisualTestContext,
) {
    let (shell, engine, cx) = shell(cx);
    cx.simulate_keystrokes("ctrl-,");
    click(cx, page);
    (shell, engine, cx)
}

/// The names of the server's plugins the page lists, in order.
fn plugins_listed(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        shell
            .plugins_page()
            .expect("the Server plugins page")
            .list
            .iter()
            .map(|plugin| plugin.name.clone())
            .collect()
    })
}

#[gpui::test]
fn the_servers_plugins_are_listed_with_what_stands_out_about_each(cx: &mut TestAppContext) {
    let (shell, engine, cx) = on_page("admin-serverPlugins", cx);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.admin_page(), Some(AdminPage::ServerPlugins));
        let page = shell.plugins_page().expect("the page");
        assert!(!page.loading);
        assert_eq!(page.dir.as_deref(), Some("/var/lib/fancy/plugins"));
    });
    assert_eq!(
        plugins_listed(&shell, cx),
        [
            "fancy-file-server",
            "fancy-live-doc",
            "fancy-calendar",
            "old-greeter"
        ]
    );
    assert_eq!(
        engine.admin_desk(|desk| desk.asked.clone()),
        [PluginTask::List]
    );
    for card in 0..4 {
        assert!(
            cx.debug_bounds(Box::leak(format!("plugin-{card}").into_boxed_str()))
                .is_some()
        );
    }
    // What comes with the server cannot be removed; the rest can.
    assert!(cx.debug_bounds("plugin-uninstall-0").is_none());
    assert!(cx.debug_bounds("plugin-uninstall-1").is_some());
    // Only what is switched on can be reloaded.
    assert!(cx.debug_bounds("plugin-reload-2").is_some());
    assert!(cx.debug_bounds("plugin-reload-3").is_none());
}

#[gpui::test]
fn a_plugin_is_switched_off_and_the_list_follows_the_servers_answer(cx: &mut TestAppContext) {
    let (shell, engine, cx) = on_page("admin-serverPlugins", cx);
    click(cx, "plugin-toggle-1");
    assert_eq!(
        engine.admin_desk(|desk| desk.asked.clone())[1..],
        [
            PluginTask::Enable {
                name: "fancy-live-doc".to_owned(),
                enabled: false,
            },
            PluginTask::List,
        ],
        "read again once the server said yes"
    );
    shell.read_with(cx, |shell, _| {
        let page = shell.plugins_page().expect("the page");
        assert_eq!(page.busy, None);
        assert!(!page.plugin("fancy-live-doc").expect("listed").enabled);
    });
    assert!(
        cx.debug_bounds("plugin-reload-1").is_none(),
        "off: nothing to reload"
    );
    click(cx, "plugin-reload-2");
    assert!(
        engine.admin_desk(|desk| desk.asked.contains(&PluginTask::Reload {
            name: "fancy-calendar".to_owned()
        }))
    );
}

#[gpui::test]
fn a_plugin_the_server_could_not_load_cannot_be_switched(cx: &mut TestAppContext) {
    let (shell, engine, cx) = on_page("admin-serverPlugins", cx);
    click(cx, "plugin-toggle-3");
    assert_eq!(
        engine.admin_desk(|desk| desk.asked.len()),
        1,
        "nothing asked"
    );
    shell.update(cx, |shell, cx| shell.toggle_plugin("old-greeter", cx));
    assert_eq!(
        engine.admin_desk(|desk| desk.asked.len()),
        1,
        "not even by hand"
    );
}

#[gpui::test]
fn a_plugin_is_removed_only_once_the_question_is_answered(cx: &mut TestAppContext) {
    let (shell, engine, cx) = on_page("admin-serverPlugins", cx);
    click(cx, "plugin-uninstall-2");
    assert!(
        cx.debug_bounds("plugin-uninstall-dialog").is_some(),
        "asked first"
    );
    click(cx, "plugin-uninstall-cancel");
    assert!(cx.debug_bounds("plugin-uninstall-dialog").is_none());
    assert_eq!(
        engine.admin_desk(|desk| desk.asked.len()),
        1,
        "nothing removed"
    );
    // Escape puts the question away too.
    click(cx, "plugin-uninstall-2");
    shell.update(cx, Shell::dismiss);
    assert!(cx.debug_bounds("plugin-uninstall-dialog").is_none());
    click(cx, "plugin-uninstall-2");
    click(cx, "plugin-uninstall-confirm");
    assert_eq!(
        plugins_listed(&shell, cx),
        ["fancy-file-server", "fancy-live-doc", "old-greeter"]
    );
}

#[gpui::test]
fn a_refusal_is_said_on_the_page(cx: &mut TestAppContext) {
    let (shell, engine, cx) = on_page("admin-serverPlugins", cx);
    engine.admin_desk(|desk| desk.refuse_next = Some("permission denied".to_owned()));
    click(cx, "plugin-toggle-0");
    shell.read_with(cx, |shell, _| {
        let page = shell.plugins_page().expect("the page");
        assert_eq!(page.error.as_deref(), Some("permission denied"));
        assert!(page.plugin("fancy-file-server").expect("listed").enabled);
    });
    assert!(cx.debug_bounds("plugins-error").is_some());
    // Reading the list again clears it.
    click(cx, "plugins-refresh");
    assert!(cx.debug_bounds("plugins-error").is_none());
}

#[gpui::test]
fn a_server_that_never_answers_is_said_to_after_a_while(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine.admin_desk(|desk| desk.silent = true);
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-serverPlugins");
    assert!(cx.debug_bounds("plugins-empty").is_some(), "loading");
    shell.read_with(cx, |shell, _| {
        assert!(shell.plugins_page().expect("page").loading)
    });
    cx.executor()
        .advance_clock(super::admin_pages::PLUGINS_LOAD_TIMEOUT);
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let page = shell.plugins_page().expect("page");
        assert!(!page.loading);
        assert!(page.error.is_some());
    });
}

#[gpui::test]
fn a_server_too_old_for_it_is_told_so_and_asked_nothing(cx: &mut TestAppContext) {
    let (_shell, engine, cx) = shell(cx);
    engine
        .admin_desk(|desk| desk.facts.fancy_version = Some(crate::engine::fancy_version(0, 3, 9)));
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-serverPlugins");
    assert!(cx.debug_bounds("plugins-unsupported").is_some());
    assert!(engine.admin_desk(|desk| desk.asked.is_empty()));
}

#[gpui::test]
fn the_plugins_are_offered_only_to_who_may_write_the_roots_rules(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine.alter_channel(0, |channel| {
        channel.rights = Rights::only(&[Right::REGISTER, Right::BAN]);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-,");
    assert!(cx.debug_bounds("admin-serverPlugins").is_none());
    shell.update(cx, |shell, cx| {
        shell.open_admin_page(AdminPage::ServerPlugins, cx)
    });
    shell.read_with(cx, |shell, _| assert_eq!(shell.admin_page(), None));
}
