//! A server's own emotes, as a view that is not a web page manages them:
//! whether the server keeps any, the set with each picture as its bytes,
//! and adding and removing one.
//!
//! Two kinds of server keep them. One running the file-server plugin
//! announces its set when a client connects, and takes changes over the
//! plugin's HTTP side; one that keeps them itself says its set when asked,
//! and takes changes over the connection. Which one this is follows from
//! whether the plugin said how it is reached.

use std::path::PathBuf;

use super::{EngineHandle, LiveryArt};

/// The port a file server's HTTP side listens on, where the server names
/// no address of its own.
const FILE_SERVER_PORT: u16 = 64739;

/// How long the question of whether a server keeps emotes may take.
const ASKING: std::time::Duration = std::time::Duration::from_secs(5);

/// One of the server's emotes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerEmote {
    /// What it is typed as, between colons.
    pub shortcode: String,
    /// The emoji shown where its picture cannot be.
    pub alias_emoji: String,
    /// What it means, where the server says.
    pub description: String,
    /// Its picture, where it could be read.
    pub picture: Option<LiveryArt>,
}

/// An emote to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEmote {
    /// What it will be typed as.
    pub shortcode: String,
    /// The emoji shown where its picture cannot be.
    pub alias_emoji: String,
    /// What it means; empty for nothing.
    pub description: String,
    /// The picture, on disk.
    pub path: PathBuf,
    /// `image/png`, `image/jpeg`, `image/gif`, `image/webp` or
    /// `image/svg+xml`.
    pub mime_type: String,
}

impl EngineHandle {
    /// Where the server's file side is reached over HTTP: where the server
    /// says, where its plugin says, or its own host on the usual port.
    fn file_server_address(&self) -> Option<String> {
        let over = self.state.server_config().fancy_rest_api_url;
        if let Some(over) = over.filter(|over| !over.trim().is_empty()) {
            return Some(over.trim_end_matches('/').to_owned());
        }
        if let Some(plugin) = self.plugin_files() {
            return Some(plugin.base_url);
        }
        let session = self.sessions().into_iter().find(|session| session.active)?;
        // `localhost` may resolve to the IPv6 loopback first, which a file
        // server in a container often does not answer on.
        let host = if session.host == "localhost" {
            "127.0.0.1"
        } else {
            &session.host
        };
        Some(format!("http://{host}:{FILE_SERVER_PORT}"))
    }

    /// Whether the server on screen keeps emotes of its own, as its file
    /// side's capabilities say. A server that cannot be asked keeps none.
    pub async fn custom_emotes_supported(&self) -> bool {
        let Some(base) = self.file_server_address() else {
            return false;
        };
        let Ok(client) = reqwest::Client::builder().timeout(ASKING).build() else {
            return false;
        };
        let Ok(answer) = client.get(format!("{base}/capabilities")).send().await else {
            return false;
        };
        if !answer.status().is_success() {
            return false;
        }
        let Ok(said) = answer.json::<serde_json::Value>().await else {
            return false;
        };
        said.pointer("/features/custom_emotes")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    }

    /// The server's emotes.
    ///
    /// # Errors
    ///
    /// When the server keeps them itself and did not say them.
    pub async fn server_emotes(&self) -> Result<Vec<ServerEmote>, String> {
        if self.plugin_files().is_some() {
            return Ok(self.announced_emotes());
        }
        let kept = self.state.canon_emotes().await?;
        let client = reqwest::Client::builder()
            .timeout(ASKING)
            .build()
            .map_err(|error| format!("could not read the pictures: {error}"))?;
        let mut emotes = Vec::with_capacity(kept.len());
        for emote in kept {
            let picture = fetch_picture(&client, &emote.url).await;
            emotes.push(ServerEmote {
                shortcode: emote.shortcode,
                alias_emoji: emote.alias_emoji,
                description: emote.description,
                picture,
            });
        }
        Ok(emotes)
    }

    /// The set the plugin announced when this client connected.
    fn announced_emotes(&self) -> Vec<ServerEmote> {
        let Some(told) = self
            .state
            .get_plugin_broadcasts()
            .into_iter()
            .rev()
            .find(|told| told.data_id == "fancy-server-emotes")
        else {
            return Vec::new();
        };
        let Ok(said) = serde_json::from_slice::<serde_json::Value>(&told.data) else {
            return Vec::new();
        };
        let text = |emote: &serde_json::Value, name: &str| {
            emote
                .get(name)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        said.get("emotes")
            .and_then(serde_json::Value::as_array)
            .map(|emotes| {
                emotes
                    .iter()
                    .map(|emote| ServerEmote {
                        shortcode: text(emote, "shortcode"),
                        alias_emoji: text(emote, "alias_emoji"),
                        description: text(emote, "description"),
                        picture: super::livery::art(Some(&text(emote, "image_data_url"))),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Add `emote`, or replace the one of its shortcode.
    ///
    /// # Errors
    ///
    /// The server's refusal, which is where a session without the right to
    /// manage emotes lands, or why the picture did not go up.
    pub async fn add_server_emote(&self, emote: NewEmote) -> Result<(), String> {
        if let Some(plugin) = self.plugin_files() {
            let description = Some(emote.description).filter(|said| !said.is_empty());
            return self
                .state
                .add_custom_emote(crate::state::AddEmoteRequest {
                    base_url: plugin.base_url,
                    session_jwt: plugin.session_jwt,
                    shortcode: emote.shortcode,
                    alias_emoji: emote.alias_emoji,
                    description,
                    file_path: emote.path,
                    mime_type: emote.mime_type,
                })
                .await
                .map(drop);
        }
        self.state
            .add_canon_emote(
                emote.shortcode,
                emote.alias_emoji,
                emote.description,
                emote.path.to_string_lossy().into_owned(),
            )
            .await
            .map(drop)
    }

    /// Remove the emote `shortcode`.
    ///
    /// # Errors
    ///
    /// As [`Self::add_server_emote`].
    pub async fn remove_server_emote(&self, shortcode: String) -> Result<(), String> {
        if let Some(plugin) = self.plugin_files() {
            return self
                .state
                .remove_custom_emote(crate::state::RemoveEmoteRequest {
                    base_url: plugin.base_url,
                    session_jwt: plugin.session_jwt,
                    shortcode,
                })
                .await;
        }
        self.state.remove_canon_emote(shortcode).await.map(drop)
    }
}

/// The picture at `url`, which needs no signature.
async fn fetch_picture(client: &reqwest::Client, url: &str) -> Option<LiveryArt> {
    let answer = client.get(url).send().await.ok()?;
    if !answer.status().is_success() {
        return None;
    }
    let content_type = answer
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("image/png")
        .to_owned();
    let bytes = answer.bytes().await.ok()?.to_vec();
    Some(LiveryArt {
        content_type,
        bytes,
    })
}
