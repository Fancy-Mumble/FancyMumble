//! The Marketplace page, as the web UI's: what the marketplace lists, which
//! of it the server runs or cannot run, installing with the manifest
//! pinned, the search, and a plugin's own page.

use std::sync::{Arc, Mutex};

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::embeds::Embeds;
use super::tests::{click, shell};
use crate::demo::DemoEngine;
use crate::embed::{Fetch, Fetched};
use crate::engine::PluginTask;

const API: &str = "https://plugins.fancy-mumble.com/api/v1";
const MANIFEST: &str = "https://plugins.fancy-mumble.com/m/alpha.json";
const ICON: &str = "https://plugins.fancy-mumble.com/uploads/alpha.png";

/// What the table answers for the addresses that begin with it.
type Answer = (String, Result<Vec<u8>, String>);

/// Fetches from a table of answers, each for the addresses it begins, and
/// keeps what it was asked for.
#[derive(Default)]
struct Table {
    answers: Mutex<Vec<Answer>>,
    asked: Mutex<Vec<String>>,
}

impl Table {
    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("the list").clone()
    }

    fn answer(&self, begins: &str, answer: Result<Vec<u8>, String>) {
        self.answers
            .lock()
            .expect("the answers")
            .insert(0, (begins.to_owned(), answer));
    }
}

impl Fetch for Table {
    fn fetch(&self, url: &str, _: usize) -> async_channel::Receiver<Fetched> {
        self.asked.lock().expect("the list").push(url.to_owned());
        let answer = self
            .answers
            .lock()
            .expect("the answers")
            .iter()
            .find(|(begins, _)| url.starts_with(begins.as_str()))
            .map_or_else(|| Err("not here".to_owned()), |(_, answer)| answer.clone());
        let (tell, told) = async_channel::bounded(1);
        let _ = tell.try_send(answer);
        told
    }
}

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::new(8, 8)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("a picture");
    bytes
}

/// What the marketplace lists: one to install, one the server runs, one
/// built for another plugin interface.
fn index() -> Vec<u8> {
    format!(
        r#"{{"plugins":[
        {{"id":"alpha","name":"Alpha","version":"1.0.0","description":"Does alpha things.","author":"Ann","icon_url":"/uploads/alpha.png","manifest_url":"{MANIFEST}","downloads":12,"rating":4.4,"official":true,"capabilities":["slash_commands"],"abi_version":3,"compatible":true}},
        {{"id":"fancy-live-doc","name":"Live doc","version":"1.2.0","manifest_url":"{MANIFEST}"}},
        {{"id":"old","name":"Old","version":"0.1.0","manifest_url":"{MANIFEST}","abi_version":2,"compatible":false}}
        ],"total":3,"page":1,"per_page":20}}"#
    )
    .into_bytes()
}

/// Alpha's own page.
fn alpha() -> Vec<u8> {
    format!(
        r##"{{"id":"alpha","name":"Alpha","version":"1.0.0","manifest_url":"{MANIFEST}","rating":4.4,"rating_histogram":[0,0,1,2,7],
        "readme":"# Alpha\n\nIt does **alpha** things.","ini_snippet":"[alpha]\nkey = 1","license":"MIT","source_url":"https://example.com/alpha",
        "versions":[{{"version":"1.0.0","released_at":"2026-11-01T10:00:00Z","abi_version":3,"compatible":true}},{{"version":"0.9.0","yanked":true}}]}}"##
    )
    .into_bytes()
}

/// A shell on the Marketplace page, fetching from a table that knows the
/// marketplace.
fn market_page(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    Arc<DemoEngine>,
    Arc<Table>,
    &mut VisualTestContext,
) {
    let (shell, engine, cx) = shell(cx);
    let table = Arc::new(Table::default());
    table.answer(&format!("{API}/plugins?"), Ok(index()));
    table.answer(&format!("{API}/plugins/alpha"), Ok(alpha()));
    table.answer(MANIFEST, Ok(b"{\"name\":\"alpha\"}".to_vec()));
    table.answer(ICON, Ok(png()));
    let fetch: Arc<dyn Fetch> = table.clone();
    shell.update(cx, |shell, _| {
        shell.panels.embeds = Embeds::fetching_with(fetch)
    });
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-marketplace");
    (shell, engine, table, cx)
}

fn names(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        let market = shell.market().expect("the Marketplace page");
        market
            .results
            .iter()
            .map(|plugin| plugin.name.clone())
            .collect()
    })
}

#[gpui::test]
fn the_marketplace_lists_what_it_has_and_marks_what_the_server_runs(cx: &mut TestAppContext) {
    let (shell, engine, table, cx) = market_page(cx);
    assert_eq!(names(&shell, cx), ["Alpha", "Live doc", "Old"]);
    // The server said which plugin interface it was built for, and the
    // marketplace was asked again with it.
    let searches: Vec<String> = table
        .asked()
        .into_iter()
        .filter(|url| url.starts_with(&format!("{API}/plugins?")))
        .collect();
    assert_eq!(
        searches.last().map(String::as_str),
        Some(format!("{API}/plugins?query=&page=1&server_abi_version=3").as_str())
    );
    assert!(engine.admin_desk(|desk| desk.asked.contains(&PluginTask::List)));
    // The icon named by path is fetched from the marketplace's host.
    assert!(table.asked().contains(&ICON.to_owned()));
    shell.read_with(cx, |shell, _| {
        let market = shell.market().expect("the page");
        assert!(market.installed("fancy-live-doc"));
        assert!(!market.installed("alpha"));
    });
    for card in 0..3 {
        assert!(
            cx.debug_bounds(Box::leak(format!("market-plugin-{card}").into_boxed_str()))
                .is_some()
        );
    }
    assert!(cx.debug_bounds("marketplace-unsupported").is_none());
}

#[gpui::test]
fn installing_pins_the_manifest_read_and_says_how_it_went(cx: &mut TestAppContext) {
    let (shell, engine, table, cx) = market_page(cx);
    click(cx, "market-install-0");
    assert!(
        table.asked().contains(&MANIFEST.to_owned()),
        "the manifest is read"
    );
    let installs: Vec<PluginTask> = engine.admin_desk(|desk| {
        desk.asked
            .iter()
            .filter(|task| matches!(task, PluginTask::Install { .. }))
            .cloned()
            .collect()
    });
    assert_eq!(
        installs,
        [PluginTask::Install {
            marketplace_id: "alpha".to_owned(),
            version: Some("1.0.0".to_owned()),
            manifest_url: MANIFEST.to_owned(),
            expected_sha256: Some(crate::marketplace::sha256_hex(b"{\"name\":\"alpha\"}")),
        }]
    );
    assert!(cx.debug_bounds("marketplace-ack").is_some(), "said");
    shell.read_with(cx, |shell, _| {
        let market = shell.market().expect("the page");
        assert!(market.ack.as_ref().is_some_and(|ack| ack.ok));
        assert_eq!(market.installing, None);
        assert!(
            market.installed("alpha"),
            "what the server runs is read again"
        );
    });
}

#[gpui::test]
fn what_cannot_be_installed_is_not_offered(cx: &mut TestAppContext) {
    let (shell, engine, _table, cx) = market_page(cx);
    // Built for another plugin interface, and already there.
    click(cx, "market-install-2");
    click(cx, "market-install-1");
    assert!(!engine.admin_desk(|desk| {
        desk.asked
            .iter()
            .any(|task| matches!(task, PluginTask::Install { .. }))
    }));
    // Asked anyway, the page says why not.
    shell.update(cx, |shell, cx| shell.install_market_plugin("old", cx));
    shell.read_with(cx, |shell, _| {
        let error = shell.market().and_then(|market| market.error.clone());
        assert_eq!(error, Some(super::admin_pages::market_incompatible_words()));
    });
}

#[gpui::test]
fn the_search_asks_again_once_typing_stops(cx: &mut TestAppContext) {
    let (_shell, _engine, table, cx) = market_page(cx);
    let before = table.asked().len();
    click(cx, "input-Search marketplace...");
    cx.simulate_keystrokes("l i v e");
    assert_eq!(table.asked().len(), before, "not while typing");
    cx.executor()
        .advance_clock(super::admin_pages::MARKET_SEARCH_SETTLES);
    cx.run_until_parked();
    assert_eq!(
        table.asked().last().map(String::as_str),
        Some(format!("{API}/plugins?query=live&page=1&server_abi_version=3").as_str())
    );
}

#[gpui::test]
fn a_marketplace_that_cannot_be_reached_is_said_by_its_host(cx: &mut TestAppContext) {
    let (shell, _engine, table, cx) = market_page(cx);
    table.answer(
        &format!("{API}/plugins?"),
        Err(format!(
            "error sending request for url ({API}/plugins?query=&token=x)"
        )),
    );
    click(cx, "marketplace-refresh");
    assert!(cx.debug_bounds("marketplace-error").is_some());
    shell.read_with(cx, |shell, _| {
        let error = shell
            .market()
            .and_then(|market| market.error.clone())
            .expect("said");
        assert!(!error.contains("token"), "{error}");
        assert!(
            error.contains("https://plugins.fancy-mumble.com"),
            "{error}"
        );
    });
}

#[gpui::test]
fn a_plugins_own_page_shows_what_the_marketplace_says_of_it(cx: &mut TestAppContext) {
    let (shell, _engine, table, cx) = market_page(cx);
    click(cx, "market-plugin-name-0");
    assert!(
        table
            .asked()
            .contains(&format!("{API}/plugins/alpha?server_abi_version=3"))
    );
    shell.read_with(cx, |shell, _| {
        let detail = shell
            .market()
            .and_then(|market| market.detail.as_ref())
            .expect("its page");
        assert!(!detail.loading);
        assert_eq!(
            detail.plugin.as_ref().map(|plugin| plugin.versions.len()),
            Some(2)
        );
        assert!(
            detail
                .readme
                .as_ref()
                .is_some_and(|readme| !readme.is_empty())
        );
    });
    for part in [
        "marketplace-readme",
        "marketplace-versions",
        "marketplace-ini",
        "marketplace-plugin-install",
    ] {
        assert!(cx.debug_bounds(part).is_some(), "{part}");
    }
    click(cx, "marketplace-back");
    shell.read_with(cx, |shell, _| {
        assert!(shell.market().is_some_and(|market| market.detail.is_none()));
    });
    // Escape goes back too.
    click(cx, "market-plugin-name-0");
    shell.update(cx, Shell::dismiss);
    shell.read_with(cx, |shell, _| {
        assert!(shell.market().is_some_and(|market| market.detail.is_none()));
        assert!(shell.panels.settings.open);
    });
}

#[gpui::test]
fn a_server_too_old_to_install_on_is_told_so(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine
        .admin_desk(|desk| desk.facts.fancy_version = Some(crate::engine::fancy_version(0, 3, 0)));
    let table = Arc::new(Table::default());
    table.answer(&format!("{API}/plugins?"), Ok(index()));
    let fetch: Arc<dyn Fetch> = table.clone();
    shell.update(cx, |shell, _| {
        shell.panels.embeds = Embeds::fetching_with(fetch)
    });
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-marketplace");
    assert!(cx.debug_bounds("marketplace-unsupported").is_some());
    assert_eq!(names(&shell, cx).len(), 3, "the marketplace is still shown");
    assert!(
        engine.admin_desk(|desk| desk.asked.is_empty()),
        "the server is asked nothing"
    );
}
