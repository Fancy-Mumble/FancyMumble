//! What the demo server keeps for the pages of its administration that are
//! not lists of people: its settings, said only when asked, as Starling
//! says them; its open invites; whether a change to its livery goes; and
//! its emotes.

use crate::engine::{InviteInfo, ServerEmote, ServerSetting, ServerSettingsSnapshot};

/// What the demo server keeps.
#[derive(Debug)]
pub(crate) struct ServerAdmin {
    /// Its settings; said only once asked for.
    pub settings: ServerSettingsSnapshot,
    /// Whether they were asked for: until then the view has none.
    pub settings_said: bool,
    /// Whether it says nothing when asked, as a server without them does.
    pub silent: bool,
    /// What the passwords among them were last set to; never said back.
    pub secrets: Vec<(String, String)>,
    /// The open invites.
    pub invites: Vec<InviteInfo>,
    /// Whether invites are switched off, as the server's settings may have
    /// them.
    pub invites_off: bool,
    /// Whether it says nothing about invites, as a server from before them.
    pub invites_silent: bool,
    /// Why a change to the livery does not go out, where a test says one
    /// does not.
    pub livery_refused: Option<String>,
    /// Whether it keeps emotes of its own.
    pub emotes_kept: bool,
    /// Its emotes.
    pub emotes: Vec<ServerEmote>,
    /// Why a change to its emotes is refused, where a test says one is.
    pub emotes_refused: Option<String>,
}

/// One of the demo server's emotes; none has a picture.
fn emote(shortcode: &str, alias_emoji: &str, description: &str) -> ServerEmote {
    ServerEmote {
        shortcode: shortcode.to_owned().into(),
        alias_emoji: alias_emoji.to_owned().into(),
        description: description.to_owned().into(),
        picture: None,
    }
}

/// One of the demo server's invites.
fn invite(code: &str, channel_id: u32, creator: &str, max_uses: u32, uses: u32) -> InviteInfo {
    InviteInfo {
        code: code.to_owned(),
        channel_id,
        created_ms: 1_780_000_000_000,
        expires_ms: 0,
        max_uses,
        uses,
        creator: creator.to_owned(),
        mine: creator == "Alex",
    }
}

/// One setting of the demo server's.
fn setting(key: &str, kind: &str, group: &str, label: &str, value: Option<&str>) -> ServerSetting {
    ServerSetting {
        key: key.to_owned(),
        r#type: kind.to_owned(),
        group: group.to_owned(),
        label: label.to_owned(),
        value: value.map(str::to_owned),
        options: Vec::new(),
        secret: false,
        help: None,
    }
}

impl ServerAdmin {
    pub(crate) fn seeded() -> Self {
        let settings = vec![
            ServerSetting {
                help: Some("Shown in the server list and on the connect screen.".to_owned()),
                ..setting(
                    "registername",
                    "string",
                    "General",
                    "Server name",
                    Some("Magical Rocks"),
                )
            },
            setting(
                "welcome_text",
                "html",
                "General",
                "Welcome text",
                Some("<p>Welcome to <b>Magical Rocks</b>. Be kind.</p>"),
            ),
            setting(
                "registerlocation",
                "country",
                "General",
                "Register country",
                Some("de"),
            ),
            ServerSetting {
                help: Some("0 for no limit.".to_owned()),
                ..setting("users", "int", "Limits", "Maximum users", Some("100"))
            },
            setting(
                "allowhtml",
                "bool",
                "Limits",
                "Allow HTML in messages",
                Some("true"),
            ),
            ServerSetting {
                options: vec!["opus".to_owned(), "celt".to_owned()],
                ..setting("codec", "enum", "Voice", "Codec", Some("opus"))
            },
            ServerSetting {
                secret: true,
                ..setting(
                    "serverpassword",
                    "password",
                    "Access",
                    "Server password",
                    None,
                )
            },
            setting(
                "plugin.fancy-live-doc.rules",
                "text",
                "Plugin: fancy-live-doc",
                "Rules",
                Some("max_docs = 8\n"),
            ),
        ];
        Self {
            settings: ServerSettingsSnapshot {
                settings,
                revision: 1,
            },
            settings_said: false,
            silent: false,
            secrets: Vec::new(),
            invites: vec![
                invite("k7Qm2xRb", 0, "Alex", 0, 3),
                InviteInfo {
                    expires_ms: 1_790_000_000_000,
                    ..invite("Fa93LpZe", 1, "Wren", 10, 4)
                },
                invite("u2Vn8sKd", 2, "Rin", 1, 0),
            ],
            invites_off: false,
            invites_silent: false,
            livery_refused: None,
            emotes_kept: true,
            emotes: vec![
                emote("partyRock", "🎉", "When the raid goes well"),
                emote("cozyTea", "🍵", ""),
            ],
            emotes_refused: None,
        }
    }

    /// Take `changed` as the server does: each by its key, a secret kept
    /// and never said back; the revision moves on.
    pub(crate) fn save_settings(&mut self, changed: Vec<ServerSetting>) {
        for change in changed {
            let Some(held) = self
                .settings
                .settings
                .iter_mut()
                .find(|held| held.key == change.key)
            else {
                continue;
            };
            if held.secret {
                self.secrets
                    .push((change.key, change.value.unwrap_or_default()));
            } else {
                held.value = change.value;
            }
        }
        self.settings.revision += 1;
    }
}
