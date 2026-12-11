//! What the demo server says of looking after it: the plugins it holds,
//! which its administrator can switch, reload, install and remove, its file
//! store, and its audit log.

use crate::engine::{AdminNews, AdminPlugin, AdminPlugins, PluginAck, PluginTask, ServerFacts};

/// The plugin interface the demo server's host was built against.
pub(crate) const HOST_ABI: u32 = 3;

/// The server's plugins, and how a test has it answer.
#[derive(Debug)]
pub(crate) struct Desk {
    pub plugins: Vec<AdminPlugin>,
    /// What the server says of itself.
    pub facts: ServerFacts,
    /// Whether it answers at all: a test of a server that never does.
    pub silent: bool,
    /// What it refuses the next action with, once.
    pub refuse_next: Option<String>,
    /// Every task asked, in order.
    pub asked: Vec<PluginTask>,
    /// Its file store.
    pub store: super::file_store::Store,
    /// Its audit log.
    pub audit: super::audit_log::Log,
    /// How it is.
    pub health: super::server_health::Health,
}

impl Desk {
    pub(crate) fn seeded() -> Self {
        let plugin = |name: &str, version: &str| AdminPlugin {
            name: name.to_owned(),
            version: version.to_owned(),
            enabled: true,
            loaded: true,
            path: Some(format!(
                "/var/lib/fancy/plugins/lib{}.so",
                name.replace('-', "_")
            )),
            ..AdminPlugin::default()
        };
        Self {
            plugins: vec![
                AdminPlugin {
                    builtin: true,
                    path: None,
                    ..plugin("fancy-file-server", "0.4.2")
                },
                AdminPlugin {
                    marketplace_id: Some("fancy-live-doc".to_owned()),
                    installed_at: Some(1_760_000_000),
                    ..plugin("fancy-live-doc", "1.2.0")
                },
                AdminPlugin {
                    loaded: false,
                    ..plugin("fancy-calendar", "0.9.1")
                },
                AdminPlugin {
                    enabled: false,
                    loaded: false,
                    load_error: Some("built for plugin API v2, the server runs v3".to_owned()),
                    ..plugin("old-greeter", "0.1.0")
                },
            ],
            facts: ServerFacts {
                fancy_version: Some(crate::engine::fancy_version(0, 4, 2)),
                fancy_protocol: None,
            },
            silent: false,
            refuse_next: None,
            asked: Vec::new(),
            store: super::file_store::Store::seeded(),
            audit: super::audit_log::Log::seeded(),
            health: super::server_health::Health::seeded(),
        }
    }

    /// The list, as the server sends it.
    pub(crate) fn listed(&self) -> AdminPlugins {
        AdminPlugins {
            plugins: self.plugins.clone(),
            plugins_dir: Some("/var/lib/fancy/plugins".to_owned()),
            host_abi_version: Some(HOST_ABI),
        }
    }

    /// Do `task`, and say what the server would answer, if anything.
    pub(crate) fn answer(&mut self, task: PluginTask) -> Option<AdminNews> {
        let news = self.news(&task);
        self.asked.push(task);
        news
    }

    /// What the server would answer `task`.
    fn news(&mut self, task: &PluginTask) -> Option<AdminNews> {
        if self.silent {
            return None;
        }
        if *task == PluginTask::List {
            return Some(AdminNews::Plugins(self.listed()));
        }
        let (name, verb) = self.apply(task);
        let refused = self.refuse_next.take();
        Some(AdminNews::PluginAck(PluginAck {
            plugin_name: Some(name),
            ok: refused.is_none(),
            error: refused,
            verb: Some(verb.to_owned()),
        }))
    }

    /// What `task` changes, unless it is refused; the plugin it names and
    /// the server's word for it.
    fn apply(&mut self, task: &PluginTask) -> (String, &'static str) {
        let refused = self.refuse_next.is_some();
        match task {
            PluginTask::List => (String::new(), ""),
            PluginTask::Enable { name, enabled } => {
                if !refused
                    && let Some(plugin) = self.plugins.iter_mut().find(|one| one.name == *name)
                {
                    plugin.enabled = *enabled;
                    plugin.loaded = *enabled;
                }
                (name.clone(), "set_enabled")
            }
            PluginTask::Reload { name } => {
                if !refused
                    && let Some(plugin) = self.plugins.iter_mut().find(|one| one.name == *name)
                {
                    plugin.loaded = true;
                }
                (name.clone(), "set_enabled")
            }
            PluginTask::Install {
                marketplace_id,
                version,
                ..
            } => {
                if !refused {
                    self.plugins.push(AdminPlugin {
                        name: marketplace_id.clone(),
                        version: version.clone().unwrap_or_default(),
                        enabled: true,
                        loaded: true,
                        marketplace_id: Some(marketplace_id.clone()),
                        ..AdminPlugin::default()
                    });
                }
                (marketplace_id.clone(), "install")
            }
            PluginTask::Uninstall { name } => {
                if !refused {
                    self.plugins.retain(|one| one.name != *name);
                }
                (name.clone(), "uninstall")
            }
        }
    }
}
