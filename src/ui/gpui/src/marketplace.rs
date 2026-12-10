//! The plugin marketplace (plugins.fancy-mumble.com), as the web client's
//! Marketplace pages read it: where its API is, what it answers, where its
//! pictures are, and the colours a plugin without a banner is shown in.
//!
//! The API is the one `doc/marketplace-api.md` describes and the web
//! client's `fetch_marketplace_index` and `fetch_marketplace_plugin` ask.
//! Nothing here fetches: the page fetches through [`crate::embed::Fetch`],
//! and hands what came back to [`index`] or [`plugin`].

use gpui::Hsla;
use serde::Deserialize;

/// The marketplace's API, unless something else is chosen. Its origin
/// also serves the store's own pages and the pictures it names by path.
pub(crate) const PROD_BASE: &str = "https://plugins.fancy-mumble.com/api/v1";

/// A marketplace on this computer, for whoever works on one: offered with
/// the production one to a developer, as the web client offers them.
pub(crate) const LOCAL_BASE: &str = "http://localhost/api/v1";

/// The most an answer of the API may be, in bytes.
pub(crate) const ANSWER_MOST: usize = 4 << 20;

/// The most a manifest may be, in bytes, when it is read to be pinned.
pub(crate) const MANIFEST_MOST: usize = 1 << 20;

/// The API asked: `FANCY_MARKETPLACE_BASE` where it is set, as the engine
/// reads it, else the production one.
#[must_use]
pub(crate) fn default_base() -> String {
    std::env::var("FANCY_MARKETPLACE_BASE")
        .ok()
        .filter(|base| !base.trim().is_empty())
        .map_or_else(
            || PROD_BASE.to_owned(),
            |base| base.trim_end_matches('/').to_owned(),
        )
}

/// One released version of a plugin.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Version {
    pub version: String,
    #[serde(default)]
    pub released_at: Option<String>,
    #[serde(default)]
    pub yanked: bool,
    #[serde(default)]
    pub min_server_version: Option<String>,
    #[serde(default)]
    pub min_fancy_server_version: Option<String>,
    #[serde(default)]
    pub changelog: Option<String>,
    /// The plugin interface this release is built for.
    #[serde(default)]
    pub abi_version: Option<u32>,
    /// Whether that is the server's, where the marketplace was told it.
    #[serde(default)]
    pub compatible: Option<bool>,
}

/// One plugin, as listed and as its own page has it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct Plugin {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub banner_url: Option<String>,
    #[serde(default)]
    pub gallery: Vec<String>,
    #[serde(default)]
    pub manifest_url: Option<String>,
    #[serde(default)]
    pub downloads: Option<u64>,
    #[serde(default)]
    pub rating: Option<f32>,
    #[serde(default)]
    pub rating_count: Option<u64>,
    /// How many gave one star, two, ... five; empty where not told.
    #[serde(default)]
    pub rating_histogram: Vec<u64>,
    #[serde(default)]
    pub official: bool,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Markdown.
    #[serde(default)]
    pub readme: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub source_url: Option<String>,
    /// The server settings it reads, as an `.ini` snippet.
    #[serde(default)]
    pub ini_snippet: Option<String>,
    #[serde(default)]
    pub versions: Vec<Version>,
    /// The plugin interface its latest release is built for.
    #[serde(default)]
    pub abi_version: Option<u32>,
    /// Whether that is the server's, where the marketplace was told it.
    #[serde(default)]
    pub compatible: Option<bool>,
}

impl Plugin {
    /// Whether the marketplace said it cannot run on the server.
    #[must_use]
    pub(crate) fn incompatible(&self) -> bool {
        self.compatible == Some(false)
    }

    /// What its colours and initial are taken from.
    #[must_use]
    pub(crate) fn seed(&self) -> &str {
        if self.id.is_empty() {
            &self.name
        } else {
            &self.id
        }
    }

    /// The letter shown where it has no icon.
    #[must_use]
    pub(crate) fn initial(&self) -> String {
        self.name
            .chars()
            .next()
            .map(char::to_uppercase)
            .map_or_else(String::new, String::from_iter)
    }

    /// Everybody's stars, where the marketplace counted them: the five
    /// counts, one star first.
    #[must_use]
    pub(crate) fn histogram(&self) -> Option<&[u64]> {
        (self.rating_histogram.len() == 5).then_some(self.rating_histogram.as_slice())
    }

    /// How many rated it.
    #[must_use]
    pub(crate) fn ratings(&self) -> u64 {
        self.histogram()
            .map_or(self.rating_count.unwrap_or(0), |counts| counts.iter().sum())
    }
}

/// A page of the search.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct Index {
    pub plugins: Vec<Plugin>,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub per_page: u32,
}

/// Where the search for `query` is, page `page` (from 1), telling the
/// marketplace the server's plugin interface where it is known.
#[must_use]
pub(crate) fn index_url(base: &str, query: &str, page: u32, abi: Option<u32>) -> String {
    let abi = abi.map_or_else(String::new, |abi| format!("&server_abi_version={abi}"));
    format!("{base}/plugins?query={}&page={page}{abi}", encoded(query))
}

/// Where the plugin `id` is described.
#[must_use]
pub(crate) fn plugin_url(base: &str, id: &str, abi: Option<u32>) -> String {
    let abi = abi.map_or_else(String::new, |abi| format!("?server_abi_version={abi}"));
    format!("{base}/plugins/{}{abi}", encoded(id))
}

/// `text` as one component of an address.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The origin of `base`, `https://host[:port]`.
fn origin(base: &str) -> Option<String> {
    let parsed = url::Url::parse(base).ok()?;
    let origin = parsed.origin();
    origin.is_tuple().then(|| origin.ascii_serialization())
}

/// Where the picture `url` the API named is: an address of its own as it
/// is, where it is one a picture may be fetched from, and a path on the
/// marketplace's own host.
#[must_use]
pub(crate) fn picture_url(url: Option<&str>, base: &str) -> Option<String> {
    let cleaned = url?.trim();
    if cleaned.is_empty() {
        return None;
    }
    let has_scheme = cleaned.split_once(':').is_some_and(|(scheme, _)| {
        scheme
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    });
    if has_scheme || cleaned.starts_with("//") {
        let lower = cleaned.to_ascii_lowercase();
        return (lower.starts_with("https:") || lower.starts_with("http:"))
            .then(|| cleaned.to_owned());
    }
    let origin = origin(base)?;
    let slash = if cleaned.starts_with('/') { "" } else { "/" };
    Some(format!("{origin}{slash}{cleaned}"))
}

/// The store's own page of the plugin `id`, on the API's host.
#[must_use]
pub(crate) fn store_url(base: &str, id: &str) -> Option<String> {
    Some(format!("{}/plugins/{}", origin(base)?, encoded(id)))
}

/// `message` with every address in it cut to its origin: which host could
/// not be reached is what helps, and the rest may carry a token.
#[must_use]
pub(crate) fn origins_only(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(at) = [rest.find("http://"), rest.find("https://")]
        .into_iter()
        .flatten()
        .min()
    {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| c.is_whitespace() || c == ')')
            .unwrap_or(tail.len());
        let address = &tail[..end];
        out.push_str(&origin(address).unwrap_or_else(|| address.to_owned()));
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// The search's answer.
///
/// # Errors
///
/// When it is not the API's JSON.
pub(crate) fn index(bytes: &[u8]) -> Result<Index, String> {
    serde_json::from_slice(bytes)
        .map_err(|error| format!("Failed to parse marketplace response: {error}"))
}

/// A plugin's page, as the API answers.
///
/// # Errors
///
/// When it is not the API's JSON.
pub(crate) fn plugin(bytes: &[u8]) -> Result<Plugin, String> {
    serde_json::from_slice(bytes)
        .map_err(|error| format!("Failed to parse marketplace response: {error}"))
}

/// Why a request of the API failed, as the page says it.
#[must_use]
pub(crate) fn failed(error: &str) -> String {
    origins_only(&format!("Marketplace request failed: {error}"))
}

/// The SHA-256 of `bytes`, in lower-case hexadecimal: how a manifest is
/// pinned.
#[must_use]
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// The two colours of the slant a plugin without a banner or an icon is
/// shown in, from `seed`: the web store's `bannerGradient`, so a plugin
/// has the same colours there and here.
#[must_use]
pub(crate) fn banner_colours(seed: &str) -> (Hsla, Hsla) {
    let mut hash: i32 = 0;
    for unit in seed.encode_utf16() {
        hash = (hash << 5).wrapping_sub(hash).wrapping_add(i32::from(unit));
    }
    let hash = hash.unsigned_abs();
    let hue = hash % 360;
    let hue2 = (hue + 40 + hash % 60) % 360;
    (hsl(hue, 0.70, 0.45), hsl(hue2, 0.70, 0.35))
}

/// A colour by its hue in degrees (below 360), saturation and lightness.
fn hsl(hue: u32, saturation: f32, lightness: f32) -> Hsla {
    let degrees = f32::from(u16::try_from(hue).unwrap_or_default());
    gpui::hsla(degrees / 360.0, saturation, lightness, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_api_is_asked_as_the_engine_asks_it() {
        assert_eq!(
            index_url(PROD_BASE, "live doc", 1, Some(3)),
            "https://plugins.fancy-mumble.com/api/v1/plugins?query=live%20doc&page=1&server_abi_version=3"
        );
        assert_eq!(
            index_url(LOCAL_BASE, "", 2, None),
            "http://localhost/api/v1/plugins?query=&page=2"
        );
        assert_eq!(
            plugin_url(PROD_BASE, "a/b", Some(3)),
            "https://plugins.fancy-mumble.com/api/v1/plugins/a%2Fb?server_abi_version=3"
        );
    }

    #[test]
    fn a_picture_named_by_path_is_on_the_marketplaces_host() {
        let at = |url| picture_url(Some(url), PROD_BASE);
        assert_eq!(
            at("/uploads/x.png").as_deref(),
            Some("https://plugins.fancy-mumble.com/uploads/x.png")
        );
        assert_eq!(
            at("uploads/x.png").as_deref(),
            Some("https://plugins.fancy-mumble.com/uploads/x.png")
        );
        assert_eq!(
            picture_url(Some("/i.png"), LOCAL_BASE).as_deref(),
            Some("http://localhost/i.png")
        );
        assert_eq!(
            at("https://cdn.example/i.png").as_deref(),
            Some("https://cdn.example/i.png")
        );
        // Nothing that is not the web, and nothing without a scheme of its
        // own, as the web client's `safeImageUrl`.
        assert_eq!(at("javascript:alert(1)"), None);
        assert_eq!(at("//cdn.example/i.png"), None);
        assert_eq!(at("  "), None);
        assert_eq!(picture_url(None, PROD_BASE), None);
    }

    #[test]
    fn the_store_page_is_on_the_apis_host() {
        assert_eq!(
            store_url(PROD_BASE, "fancy-live-doc").as_deref(),
            Some("https://plugins.fancy-mumble.com/plugins/fancy-live-doc")
        );
    }

    #[test]
    fn an_error_names_the_host_and_not_the_address() {
        assert_eq!(
            failed(
                "error sending request for url (https://plugins.fancy-mumble.com/api/v1/plugins?query=x&token=s)"
            ),
            "Marketplace request failed: error sending request for url (https://plugins.fancy-mumble.com)"
        );
        assert_eq!(origins_only("no address here"), "no address here");
    }

    #[test]
    fn the_banner_has_the_web_stores_colours() {
        // `bannerGradient("fancy-live-doc")` in the web store is
        // `hsl(259 70% 45%)` to `hsl(318 70% 35%)`.
        let (from, to) = banner_colours("fancy-live-doc");
        assert!((from.h - 259.0 / 360.0).abs() < 1e-6, "{from:?}");
        assert!((to.h - 318.0 / 360.0).abs() < 1e-6, "{to:?}");
        assert!((from.l - 0.45).abs() < 1e-6 && (to.l - 0.35).abs() < 1e-6);
        assert_eq!(
            banner_colours("x"),
            banner_colours("x"),
            "the same each time"
        );
    }

    #[test]
    fn the_answers_are_read_with_what_older_entries_leave_out() {
        let json = br#"{"plugins":[{"id":"a","name":"Alpha","version":"1.0.0","compatible":false,"rating_histogram":[0,0,1,2,7]}],"total":1,"page":1,"per_page":20}"#;
        let index = index(json).expect("the index");
        let alpha = &index.plugins[0];
        assert!(alpha.incompatible());
        assert_eq!(alpha.ratings(), 10);
        assert_eq!(alpha.initial(), "A");
        assert!(alpha.capabilities.is_empty());
        assert!(plugin(b"not json").is_err());
    }

    #[test]
    fn a_manifest_is_pinned_by_its_sha256() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
