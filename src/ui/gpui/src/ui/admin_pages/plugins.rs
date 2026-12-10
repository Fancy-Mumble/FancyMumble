//! The Server plugins page's state: the plugins the server runs, the one an
//! action waits on, and why the last one failed. The web UI's
//! `ServerPluginsAdmin`.
//!
//! Not the client's own plugins: everything here installs, switches or
//! removes code on the server, and every action is answered later, so the
//! page marks the plugin it waits on rather than waiting itself.

use std::time::Duration;

use gpui::{Context, SharedString};

use super::super::Shell;
use crate::engine::{AdminPlugin, AdminPlugins, PluginAck, PluginTask};
use crate::words::t;

/// How long the list is waited for before the page says the server did not
/// answer.
pub(in crate::ui) const LOAD_TIMEOUT: Duration = Duration::from_secs(10);

/// The page's state.
pub(in crate::ui) struct Plugins {
    /// The plugins, as the server last listed them.
    pub list: Vec<AdminPlugin>,
    /// Where the server keeps them, where it said.
    pub dir: Option<String>,
    /// Whether the list was asked for and has not come.
    pub loading: bool,
    /// The plugin an action waits on.
    pub busy: Option<String>,
    /// Why the last request failed, while that is said.
    pub error: Option<SharedString>,
    /// The plugin whose removal is being asked about.
    pub uninstalling: Option<String>,
    /// Which asking of the list the timeout running is for.
    asked: u64,
}

impl Plugins {
    /// The list arrived.
    pub(super) fn take(&mut self, list: AdminPlugins) {
        self.list = list.plugins;
        self.dir = list.plugins_dir;
        self.loading = false;
    }

    /// An action was answered. Says whether the list is to be read again,
    /// which it is after every success.
    pub(super) fn acked(&mut self, ack: &PluginAck) -> bool {
        self.busy = None;
        if ack.ok {
            self.error = None;
            return true;
        }
        // A list that could not be asked for is not coming.
        if ack.verb.is_none() {
            self.loading = false;
        }
        self.error = Some(
            ack.error
                .clone()
                .map_or_else(|| t!("Unknown error"), SharedString::from),
        );
        false
    }

    /// Put away the question whether to remove a plugin.
    pub(super) fn dismiss(&mut self) -> bool {
        self.uninstalling.take().is_some()
    }

    /// The plugin called `name`.
    pub(in crate::ui) fn plugin(&self, name: &str) -> Option<&AdminPlugin> {
        self.list.iter().find(|plugin| plugin.name == name)
    }
}

impl Shell {
    pub(super) fn plugins_page_mut(&mut self) -> Option<&mut Plugins> {
        self.panels.admin_page.as_mut()?.plugins.as_mut()
    }

    pub(in crate::ui) fn plugins_page(&self) -> Option<&Plugins> {
        self.panels.admin_page.as_ref()?.plugins.as_ref()
    }

    /// Whether the server's plugins can be looked after from here at all.
    pub(in crate::ui) fn plugin_admin_supported(&self) -> bool {
        crate::engine::plugin_admin_supported(self.engine.server_facts())
    }

    /// Make the page and ask for the list, where the server can answer.
    pub(super) fn open_server_plugins(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.panels.admin_page.as_mut() {
            open.plugins = Some(Plugins {
                list: Vec::new(),
                dir: None,
                loading: false,
                busy: None,
                error: None,
                uninstalling: None,
                asked: 0,
            });
        }
        if self.plugin_admin_supported() {
            self.refresh_plugins(cx);
        }
    }

    /// Ask the server for its plugins again, and give it a while to answer.
    pub(super) fn refresh_plugins(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.plugins_page_mut() else {
            return;
        };
        page.loading = true;
        page.error = None;
        page.asked += 1;
        let asked = page.asked;
        self.engine.plugin_admin(PluginTask::List);
        cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(LOAD_TIMEOUT).await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(page) = shell.plugins_page_mut() else {
                    return;
                };
                if page.loading && page.asked == asked {
                    page.loading = false;
                    page.error = Some(t!(
                        "No response from server. The server may not support the plugin admin API."
                    ));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Ask `task` of the plugin `name`, marking it busy until the server
    /// answers.
    fn plugin_task(&mut self, name: &str, task: PluginTask, cx: &mut Context<Self>) {
        let Some(page) = self.plugins_page_mut() else {
            return;
        };
        page.busy = Some(name.to_owned());
        page.error = None;
        self.engine.plugin_admin(task);
        cx.notify();
    }

    /// Switch the plugin `name` on or off. One the server could not load
    /// has nothing to switch.
    pub(in crate::ui) fn toggle_plugin(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(plugin) = self.plugins_page().and_then(|page| page.plugin(name)) else {
            return;
        };
        if plugin.load_error.is_some() {
            return;
        }
        let task = PluginTask::Enable {
            name: name.to_owned(),
            enabled: !plugin.enabled,
        };
        self.plugin_task(name, task, cx);
    }

    /// Switch the plugin `name` off and on again, which applies its
    /// settings without a restart of the server.
    pub(super) fn reload_plugin(&mut self, name: &str, cx: &mut Context<Self>) {
        let task = PluginTask::Reload {
            name: name.to_owned(),
        };
        self.plugin_task(name, task, cx);
    }

    /// Ask whether to remove the plugin `name`, or stop asking.
    pub(super) fn ask_uninstall_plugin(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if let Some(page) = self.plugins_page_mut() {
            page.uninstalling = name;
        }
        cx.notify();
    }

    /// The question was answered: remove the plugin it was about.
    pub(super) fn confirm_uninstall_plugin(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self
            .plugins_page_mut()
            .and_then(|page| page.uninstalling.take())
        else {
            return;
        };
        let task = PluginTask::Uninstall { name: name.clone() };
        self.plugin_task(&name, task, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Plugins {
        Plugins {
            list: Vec::new(),
            dir: None,
            loading: true,
            busy: Some("x".to_owned()),
            error: None,
            uninstalling: None,
            asked: 1,
        }
    }

    #[test]
    fn a_success_reads_the_list_again_and_a_refusal_is_said() {
        let mut plugins = page();
        let ok = PluginAck {
            ok: true,
            ..PluginAck::default()
        };
        assert!(plugins.acked(&ok));
        assert_eq!(plugins.busy, None);
        plugins.busy = Some("x".to_owned());
        let refused = PluginAck {
            ok: false,
            error: Some("no".to_owned()),
            verb: Some("set_enabled".to_owned()),
            ..PluginAck::default()
        };
        assert!(!plugins.acked(&refused));
        assert_eq!(plugins.error.as_deref(), Some("no"));
        assert!(plugins.loading, "an action's refusal is not the list's");
        // A refusal without words still says something, and one of the
        // list ends the wait for it.
        let unsaid = PluginAck::default();
        assert!(!plugins.acked(&unsaid));
        assert_eq!(plugins.error.as_deref(), Some("Unknown error"));
        assert!(!plugins.loading);
    }
}
