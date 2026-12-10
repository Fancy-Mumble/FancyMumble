//! The Marketplace page's state: the search, what it found, the pictures
//! fetched for it, what the server already runs, and the plugin whose own
//! page is open. The web UI's `MarketplaceAdmin` and
//! `MarketplacePluginPage`.
//!
//! The marketplace is asked from here, over the web; the server is asked
//! only to install, and to say what it runs and which plugin interface it
//! was built for, which is what marks a plugin that cannot run there.
//! Installing pins the SHA-256 of the manifest read here, so the server
//! installs those bytes and not whatever the address serves by then.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext as _, Context, Entity, SharedString, Subscription};

use super::super::Shell;
use super::super::text_input::{InputEvent, TextInput};
use crate::embed::{Fetch, Fetched, PICTURE_MOST};
use crate::engine::{AdminPlugin, AdminPlugins, PluginAck, PluginTask};
use crate::marketplace::{self, Plugin};
use crate::words::t;

/// How long the search waits for typing to stop.
pub(in crate::ui) const SEARCH_SETTLES: Duration = Duration::from_millis(300);

/// A picture the marketplace named, as far as it has come.
#[derive(Clone)]
pub(in crate::ui) enum Shown {
    Waiting,
    Got(Arc<gpui::Image>),
    /// It could not be had: what stands for it is shown instead.
    Missing,
}

/// The page of one plugin.
pub(in crate::ui) struct Detail {
    pub id: String,
    pub plugin: Option<Plugin>,
    /// Its README, read.
    pub readme: Option<Arc<crate::page::Page>>,
    pub loading: bool,
    pub error: Option<SharedString>,
    pub installing: bool,
    pub ack: Option<PluginAck>,
}

/// The page's state.
pub(in crate::ui) struct Market {
    pub search: Entity<TextInput>,
    _watch: Subscription,
    /// What the search was last asked for.
    pub query: String,
    /// Which typing the settling search waits on.
    typed: u64,
    /// The marketplace asked.
    pub base: String,
    pub results: Vec<Plugin>,
    pub loading: bool,
    pub error: Option<SharedString>,
    /// The plugin an install waits on.
    pub installing: Option<String>,
    /// How the last install went.
    pub ack: Option<PluginAck>,
    /// What the server runs.
    pub installed: Vec<AdminPlugin>,
    /// The plugin interface the server was built against, once it said.
    pub host_abi: Option<u32>,
    pub pictures: HashMap<String, Shown>,
    pub detail: Option<Detail>,
    /// Which asking of the marketplace an answer is for.
    asked: u64,
    fetch: Arc<dyn Fetch>,
}

impl Market {
    /// Whether the marketplace's plugin `id` is on the server already.
    pub(in crate::ui) fn installed(&self, id: &str) -> bool {
        self.installed
            .iter()
            .any(|plugin| plugin.marketplace_id.as_deref() == Some(id))
    }

    /// The picture at `url`, where one was named and asked for.
    pub(in crate::ui) fn picture(&self, url: Option<&String>) -> Option<&Shown> {
        self.pictures.get(url?)
    }

    /// The server listed what it runs.
    fn take_installed(&mut self, list: AdminPlugins) -> bool {
        self.installed = list.plugins;
        let changed = self.host_abi != list.host_abi_version;
        self.host_abi = list.host_abi_version;
        changed
    }

    /// Put away the topmost thing open: a plugin's own page.
    pub(super) fn dismiss(&mut self) -> bool {
        self.detail.take().is_some()
    }
}

/// The words said where a plugin is built for another plugin interface.
pub(in crate::ui) fn incompatible_words() -> SharedString {
    t!(
        "This plugin targets a different plugin API version than the server and cannot be installed."
    )
}

impl Shell {
    pub(super) fn market_mut(&mut self) -> Option<&mut Market> {
        self.panels.admin_page.as_mut()?.market.as_mut()
    }

    #[cfg(test)]
    pub(in crate::ui) fn market(&self) -> Option<&Market> {
        self.panels.admin_page.as_ref()?.market.as_ref()
    }

    /// Make the page, search the marketplace, and ask the server what it
    /// runs where it can say.
    pub(super) fn open_market(&mut self, cx: &mut Context<Self>) {
        let search = cx.new(|cx| TextInput::new(t!("Search marketplace..."), cx));
        let watch = cx.subscribe(&search, |shell, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                let typed = field.read(cx).text().trim().to_owned();
                shell.market_typed(typed, cx);
            }
        });
        let fetch = self.panels.embeds.fetcher();
        if let Some(open) = self.panels.admin_page.as_mut() {
            open.market = Some(Market {
                search,
                _watch: watch,
                query: String::new(),
                typed: 0,
                base: marketplace::default_base(),
                results: Vec::new(),
                loading: false,
                error: None,
                installing: None,
                ack: None,
                installed: Vec::new(),
                host_abi: None,
                pictures: HashMap::new(),
                detail: None,
                asked: 0,
                fetch,
            });
        }
        if self.plugin_admin_supported() {
            self.engine.plugin_admin(PluginTask::List);
        }
        self.search_market(cx);
    }

    /// Something was typed: search for it once typing stops.
    fn market_typed(&mut self, typed: String, cx: &mut Context<Self>) {
        let Some(market) = self.market_mut() else {
            return;
        };
        market.typed += 1;
        let waits_on = market.typed;
        cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(SEARCH_SETTLES).await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(market) = shell.market_mut() else {
                    return;
                };
                if market.typed == waits_on && market.query != typed {
                    market.query = typed;
                    shell.search_market(cx);
                }
            });
        })
        .detach();
    }

    /// Ask the marketplace for what matches the search.
    pub(super) fn search_market(&mut self, cx: &mut Context<Self>) {
        let Some(market) = self.market_mut() else {
            return;
        };
        market.loading = true;
        market.error = None;
        market.asked += 1;
        let asked = market.asked;
        let url = marketplace::index_url(&market.base, &market.query, 1, market.host_abi);
        let told = market.fetch.fetch(&url, marketplace::ANSWER_MOST);
        cx.spawn(async move |shell, cx| {
            let fetched = received(told).await;
            let _ = shell.update(cx, |shell, cx| shell.market_answered(asked, fetched, cx));
        })
        .detach();
        cx.notify();
    }

    /// The marketplace answered the search asked `asked`th.
    fn market_answered(&mut self, asked: u64, fetched: Fetched, cx: &mut Context<Self>) {
        let Some(market) = self.market_mut().filter(|market| market.asked == asked) else {
            return;
        };
        market.loading = false;
        match fetched
            .map_err(|error| marketplace::failed(&error))
            .and_then(|bytes| marketplace::index(&bytes))
        {
            Ok(index) => market.results = index.plugins,
            Err(error) => market.error = Some(error.into()),
        }
        let icons: Vec<String> = market
            .results
            .iter()
            .filter_map(|plugin| marketplace::picture_url(plugin.icon_url.as_deref(), &market.base))
            .collect();
        self.fetch_market_pictures(icons, cx);
        cx.notify();
    }

    /// Fetch each picture of `urls` not fetched yet.
    fn fetch_market_pictures(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        let Some(market) = self.market_mut() else {
            return;
        };
        for url in urls {
            if market.pictures.contains_key(&url) {
                continue;
            }
            let _ = market.pictures.insert(url.clone(), Shown::Waiting);
            let told = market.fetch.fetch(&url, PICTURE_MOST);
            cx.spawn(async move |shell, cx| {
                let shown = received(told)
                    .await
                    .ok()
                    .and_then(picture)
                    .map_or(Shown::Missing, Shown::Got);
                let _ = shell.update(cx, |shell, cx| shell.market_picture_landed(url, shown, cx));
            })
            .detach();
        }
    }

    /// The picture at `url` came, or could not be had.
    fn market_picture_landed(&mut self, url: String, shown: Shown, cx: &mut Context<Self>) {
        if let Some(market) = self.market_mut() {
            let _ = market.pictures.insert(url, shown);
            cx.notify();
        }
    }

    /// Choose the marketplace to ask, as a developer may.
    pub(super) fn choose_market_base(&mut self, base: &str, cx: &mut Context<Self>) {
        let Some(market) = self.market_mut() else {
            return;
        };
        if market.base == base {
            return;
        }
        base.clone_into(&mut market.base);
        market.pictures.clear();
        self.search_market(cx);
    }

    /// Open the page of the marketplace's plugin `id`, and fetch it.
    pub(in crate::ui) fn open_market_plugin(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(market) = self.market_mut() else {
            return;
        };
        let url = marketplace::plugin_url(&market.base, &id, market.host_abi);
        market.detail = Some(Detail {
            id,
            plugin: None,
            readme: None,
            loading: true,
            error: None,
            installing: false,
            ack: None,
        });
        let told = market.fetch.fetch(&url, marketplace::ANSWER_MOST);
        if self.plugin_admin_supported() {
            self.engine.plugin_admin(PluginTask::List);
        }
        cx.spawn(async move |shell, cx| {
            let fetched = received(told).await;
            let _ = shell.update(cx, |shell, cx| {
                shell.market_plugin_answered(&url, fetched, cx)
            });
        })
        .detach();
        cx.notify();
    }

    /// The marketplace described the plugin asked at `url`.
    fn market_plugin_answered(&mut self, url: &str, fetched: Fetched, cx: &mut Context<Self>) {
        let Some(market) = self.market_mut() else {
            return;
        };
        let base = market.base.clone();
        let abi = market.host_abi;
        let Some(detail) = market
            .detail
            .as_mut()
            .filter(|detail| marketplace::plugin_url(&base, &detail.id, abi) == url)
        else {
            return;
        };
        detail.loading = false;
        let plugin = match fetched
            .map_err(|error| marketplace::failed(&error))
            .and_then(|bytes| marketplace::plugin(&bytes))
        {
            Ok(plugin) => plugin,
            Err(error) => {
                detail.error = Some(error.into());
                cx.notify();
                return;
            }
        };
        detail.readme = plugin
            .readme
            .as_deref()
            .filter(|readme| !readme.trim().is_empty())
            .map(|readme| Arc::new(crate::page::Page::read(&crate::markdown::html(readme))));
        let pictures = [plugin.icon_url.as_deref(), plugin.banner_url.as_deref()]
            .into_iter()
            .chain(plugin.gallery.iter().map(|url| Some(url.as_str())))
            .filter_map(|url| marketplace::picture_url(url, &base))
            .collect();
        detail.plugin = Some(plugin);
        self.fetch_market_pictures(pictures, cx);
        cx.notify();
    }

    /// Back from a plugin's own page to the list.
    pub(super) fn close_market_plugin(&mut self, cx: &mut Context<Self>) {
        if let Some(market) = self.market_mut() {
            market.detail = None;
        }
        cx.notify();
    }

    /// Have the server install the marketplace's plugin `id`: the one on
    /// its own page if that is open, else the one listed. Says on the page
    /// why not, where it cannot be.
    pub(in crate::ui) fn install_market_plugin(&mut self, id: &str, cx: &mut Context<Self>) {
        let supported = self.plugin_admin_supported();
        let Some(market) = self.market_mut() else {
            return;
        };
        let on_page = market.detail.as_ref().is_some_and(|detail| detail.id == id);
        let plugin = if on_page {
            market
                .detail
                .as_ref()
                .and_then(|detail| detail.plugin.clone())
        } else {
            market
                .results
                .iter()
                .find(|plugin| plugin.id == id)
                .cloned()
        };
        let Some(plugin) = plugin else {
            return;
        };
        let refusal = if !supported {
            Some(t!(
                "Installing plugins requires Fancy Mumble server version 0.4.0 or later."
            ))
        } else if plugin.incompatible() {
            Some(incompatible_words())
        } else if plugin.manifest_url.is_none() {
            Some(t!("Plugin is missing a manifest URL."))
        } else {
            None
        };
        let error = if on_page {
            market.detail.as_mut().map(|detail| &mut detail.error)
        } else {
            Some(&mut market.error)
        };
        if let Some(refusal) = refusal {
            if let Some(error) = error {
                *error = Some(refusal);
            }
            cx.notify();
            return;
        }
        if let Some(detail) = market.detail.as_mut().filter(|_| on_page) {
            detail.installing = true;
            detail.ack = None;
        } else {
            market.installing = Some(plugin.id.clone());
            market.ack = None;
        }
        let manifest_url = plugin.manifest_url.clone().unwrap_or_default();
        let told = market
            .fetch
            .fetch(&manifest_url, marketplace::MANIFEST_MOST);
        cx.spawn(async move |shell, cx| {
            // The pin hardens the install; it is not a condition of it.
            let pinned = received(told)
                .await
                .ok()
                .map(|bytes| marketplace::sha256_hex(&bytes));
            let _ = shell.update(cx, |shell, cx| {
                shell.engine.plugin_admin(PluginTask::Install {
                    marketplace_id: plugin.id,
                    version: Some(plugin.version),
                    manifest_url,
                    expected_sha256: pinned,
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The server listed what it runs: the marketplace marks what is
    /// installed, and searches again where it learned the server's plugin
    /// interface only now.
    pub(super) fn market_took_installed(&mut self, list: &AdminPlugins, cx: &mut Context<Self>) {
        let Some(market) = self.market_mut() else {
            return;
        };
        if market.take_installed(list.clone()) {
            self.search_market(cx);
        }
    }

    /// The server answered an install: said on the page that asked, and
    /// what it runs is read again after one that went in.
    pub(super) fn market_acked(&mut self, ack: &PluginAck) -> bool {
        if ack.verb.as_deref() != Some("install") {
            return false;
        }
        let Some(market) = self.market_mut() else {
            return false;
        };
        if let Some(detail) = market.detail.as_mut().filter(|detail| detail.installing) {
            detail.installing = false;
            detail.ack = Some(ack.clone());
        } else {
            market.installing = None;
            market.ack = Some(ack.clone());
        }
        if ack.ok {
            self.engine.plugin_admin(PluginTask::List);
        }
        true
    }
}

/// What came of a fetch, or that nothing did.
async fn received(told: async_channel::Receiver<Fetched>) -> Fetched {
    told.recv()
        .await
        .unwrap_or_else(|_| Err("nothing fetched it".to_owned()))
}

/// `bytes` as a picture to show: one of the usual formats, or an SVG drawn
/// once.
fn picture(bytes: Vec<u8>) -> Option<Arc<gpui::Image>> {
    let svg = bytes
        .iter()
        .find(|byte| !byte.is_ascii_whitespace())
        .is_some_and(|&first| first == b'<');
    if svg {
        let (png, _) = crate::page::raster_svg(&bytes, Some(128.0))?;
        return Some(Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Png,
            png,
        )));
    }
    crate::picture::picture(bytes).map(Arc::new)
}
