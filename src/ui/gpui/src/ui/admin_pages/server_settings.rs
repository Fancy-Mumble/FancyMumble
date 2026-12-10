//! The Server settings page's state: the settings an operator may change
//! while the server runs, as the server said them, and what was changed
//! since. The web UI's `ServerSettingsAdmin` and its store.
//!
//! The form is the server's: each setting says how it is edited, so a
//! setting a server adds shows up without a new client. Only what changed
//! goes back, and a password only when something was typed: the server
//! never says one, and an empty box sent back would clear it.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext as _, Context, Entity, SharedString, Subscription};

use super::super::Shell;
use super::super::text_input::{InputEvent, TextInput};
use crate::engine::{ServerSetting, ServerSettingsSnapshot};
use crate::page::Page;
use crate::words::t;

/// How long the server gets to say its settings, or to say them again
/// after a save, before its silence is the answer: a server without them,
/// or one that will not say them to this user, says nothing at all.
pub(in crate::ui) const ANSWER: Duration = Duration::from_secs(3);

/// How a setting is edited, from the type the server gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Kind {
    /// One line of text; also what a type this client does not know is.
    Line,
    /// Several lines, in a fixed-width face: a plugin's configuration.
    Code,
    /// Markup: its source, or what it looks like.
    Html,
    Switch,
    Number,
    /// One of the values the server lists.
    Choice,
    Country,
    /// A secret, never said back.
    Password,
}

impl Kind {
    /// How `setting` is edited. A server that says only "several lines"
    /// for the one setting that has always been markup (the welcome text,
    /// the message of the day) still gets it edited as markup.
    pub(in crate::ui) fn of(setting: &ServerSetting) -> Self {
        if rich_text(setting) {
            return Self::Html;
        }
        match setting.r#type.as_str() {
            "text" => Self::Code,
            "html" => Self::Html,
            "bool" => Self::Switch,
            "int" => Self::Number,
            "enum" => Self::Choice,
            "country" => Self::Country,
            "password" => Self::Password,
            _ => Self::Line,
        }
    }

    /// Whether it is typed into a field.
    fn typed(self) -> bool {
        matches!(
            self,
            Self::Line | Self::Code | Self::Html | Self::Number | Self::Password
        )
    }
}

/// Whether `setting` is markup: the server said so, or it is several lines
/// named like the welcome text (`serverSettingKinds.ts`).
fn rich_text(setting: &ServerSetting) -> bool {
    match setting.r#type.as_str() {
        "html" => true,
        "text" => {
            let named = format!("{} {}", setting.key, setting.label).to_lowercase();
            named.contains("welcome") || named.contains("motd")
        }
        _ => false,
    }
}

/// Whether `written` can stand in a number's field while it is typed: a
/// sign and digits, or nothing yet.
pub(super) fn numberish(written: &str) -> bool {
    let digits = written.strip_prefix('-').unwrap_or(written);
    digits.chars().all(|c| c.is_ascii_digit())
}

/// What a setting holds as the server said it.
pub(in crate::ui) fn original(setting: &ServerSetting) -> &str {
    setting.value.as_deref().unwrap_or_default()
}

/// The page's state.
pub(in crate::ui) struct SettingsPage {
    /// The settings as the server last said them.
    pub snapshot: Option<ServerSettingsSnapshot>,
    /// Whether the server has had its time to answer: until then the page
    /// says it is loading, after it that the settings are not there.
    pub loaded: bool,
    /// Why asking or saving did not go out.
    pub error: Option<SharedString>,
    /// Whether a save went out and the settings have not come back yet.
    pub busy: bool,
    /// Whether the last save was taken.
    pub saved: bool,
    /// What was changed, by key, as it is written now.
    pub edits: BTreeMap<String, String>,
    /// The fields of the settings that are typed, by key.
    pub fields: Vec<(String, Entity<TextInput>)>,
    /// The markup shown as it will look, by key, rather than as source.
    pub previews: HashMap<String, Option<Arc<Page>>>,
    /// Counts the waits for the server: a wait that is not the last one
    /// ends nothing.
    turn: u64,
    _watch: Vec<Subscription>,
}

impl SettingsPage {
    fn new() -> Self {
        Self {
            snapshot: None,
            loaded: false,
            error: None,
            busy: false,
            saved: false,
            edits: BTreeMap::new(),
            fields: Vec::new(),
            previews: HashMap::new(),
            turn: 0,
            _watch: Vec::new(),
        }
    }

    /// What `setting` holds as it is shown: as changed, else as the server
    /// said it.
    pub(in crate::ui) fn value_of<'a>(&'a self, setting: &'a ServerSetting) -> &'a str {
        self.edits
            .get(&setting.key)
            .map_or_else(|| original(setting), String::as_str)
    }

    /// The field `key` is typed into.
    pub(in crate::ui) fn field(&self, key: &str) -> Option<&Entity<TextInput>> {
        self.fields
            .iter()
            .find(|(held, _)| held == key)
            .map(|(_, field)| field)
    }

    /// The settings changed, as they go to the server. A secret counts as
    /// changed only once something was typed into it.
    pub(in crate::ui) fn changed(&self) -> Vec<ServerSetting> {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Vec::new();
        };
        snapshot
            .settings
            .iter()
            .filter_map(|setting| {
                let value = self.edits.get(&setting.key)?;
                let changed = if setting.secret {
                    !value.is_empty()
                } else {
                    value != original(setting)
                };
                changed.then(|| ServerSetting {
                    value: Some(value.clone()),
                    ..setting.clone()
                })
            })
            .collect()
    }

    /// The settings in their groups, in the order the server gave them.
    pub(in crate::ui) fn groups(&self) -> Vec<(&str, Vec<&ServerSetting>)> {
        let mut groups: Vec<(&str, Vec<&ServerSetting>)> = Vec::new();
        for setting in self.snapshot.iter().flat_map(|snapshot| &snapshot.settings) {
            match groups.iter_mut().find(|(group, _)| *group == setting.group) {
                Some((_, held)) => held.push(setting),
                None => groups.push((&setting.group, vec![setting])),
            }
        }
        groups
    }

    /// Put away what is open over the page: nothing is.
    pub(super) fn dismiss(&mut self) -> bool {
        false
    }
}

impl Shell {
    pub(in crate::ui) fn settings_page(&self) -> Option<&SettingsPage> {
        self.panels.admin_page.as_ref()?.settings.as_ref()
    }

    fn settings_page_mut(&mut self) -> Option<&mut SettingsPage> {
        self.panels.admin_page.as_mut()?.settings.as_mut()
    }

    /// Make the page with the settings the engine holds, or ask the server
    /// for them and give it its time to answer.
    pub(super) fn open_server_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.panels.admin_page.as_mut() {
            open.settings = Some(SettingsPage::new());
        }
        self.take_server_settings(cx);
        if self
            .settings_page()
            .is_some_and(|page| page.snapshot.is_none())
        {
            self.engine.request_server_settings();
            self.wait_for_settings(cx);
        }
    }

    /// Once the server has had its time, end the wait that is the last one:
    /// a page still loading says the settings are not there, and a save
    /// not answered counts as taken, as the web UI's does once its save is
    /// sent.
    fn wait_for_settings(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        page.turn += 1;
        let turn = page.turn;
        cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(ANSWER).await;
            let _ = shell.update(cx, |shell, cx| {
                let Some(page) = shell.settings_page_mut().filter(|page| page.turn == turn) else {
                    return;
                };
                page.loaded = true;
                if page.busy {
                    page.busy = false;
                    page.saved = true;
                    page.edits.clear();
                    shell.fill_setting_fields(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The server said its settings, or `refused` says why asking or
    /// saving did not go out.
    pub(super) fn server_settings_news(
        &mut self,
        refused: Option<&SharedString>,
        cx: &mut Context<Self>,
    ) {
        match refused {
            None => self.take_server_settings(cx),
            Some(reason) => {
                if let Some(page) = self.settings_page_mut() {
                    page.error = Some(reason.clone());
                    page.busy = false;
                    page.loaded = true;
                }
            }
        }
        cx.notify();
    }

    /// Read the settings the engine holds. A new revision of them (the
    /// server's answer to a save, or another operator's change) outdates
    /// whatever was typed against the old one.
    fn take_server_settings(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.engine.server_settings() else {
            return;
        };
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let renewed = page.snapshot.as_ref().map(|held| held.revision) != Some(snapshot.revision);
        page.snapshot = Some(snapshot);
        page.loaded = true;
        if page.busy {
            page.busy = false;
            page.saved = true;
        }
        if renewed {
            page.edits.clear();
            page.previews.clear();
            self.make_setting_fields(cx);
        }
    }

    /// A field for each setting that is typed, holding what it holds.
    fn make_setting_fields(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.settings_page().and_then(|page| page.snapshot.clone()) else {
            return;
        };
        let mut watch = Vec::new();
        let fields = snapshot
            .settings
            .iter()
            .filter(|setting| Kind::of(setting).typed())
            .map(|setting| {
                let kind = Kind::of(setting);
                let field = cx.new(|cx| {
                    // The server never says a password back: an empty box
                    // leaves it as it is, and says so.
                    let placeholder = if setting.secret {
                        t!("•••••••• (unchanged)")
                    } else {
                        SharedString::default()
                    };
                    let mut input = TextInput::new(placeholder, cx);
                    input = match kind {
                        Kind::Password => input.obscured(),
                        Kind::Code | Kind::Html => input.multiline(),
                        _ => input,
                    };
                    input.set_text(original(setting));
                    input
                });
                let key = setting.key.clone();
                watch.push(cx.subscribe(&field, move |shell, field, event, cx| {
                    if matches!(event, InputEvent::Changed) {
                        shell.typed_setting(&key, kind, &field, cx);
                    }
                }));
                (setting.key.clone(), field)
            })
            .collect();
        if let Some(page) = self.settings_page_mut() {
            page.fields = fields;
            page._watch = watch;
        }
    }

    /// Write into each field what its setting holds now.
    fn fill_setting_fields(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.settings_page() else {
            return;
        };
        let Some(snapshot) = page.snapshot.as_ref() else {
            return;
        };
        for (key, field) in &page.fields {
            let value = snapshot
                .settings
                .iter()
                .find(|setting| &setting.key == key)
                .map(original)
                .unwrap_or_default()
                .to_owned();
            field.update(cx, |input, _| input.set_text(value));
        }
    }

    /// Something was typed into the field of the setting `key`. A number's
    /// field takes only what can become one.
    fn typed_setting(
        &mut self,
        key: &str,
        kind: Kind,
        field: &Entity<TextInput>,
        cx: &mut Context<Self>,
    ) {
        let written = field.read(cx).text().to_owned();
        if kind == Kind::Number && !numberish(&written) {
            let was = self
                .settings_page()
                .and_then(|page| {
                    let setting = page
                        .snapshot
                        .as_ref()?
                        .settings
                        .iter()
                        .find(|s| s.key == key)?;
                    Some(page.value_of(setting).to_owned())
                })
                .unwrap_or_default();
            field.update(cx, |input, _| input.set_text(was));
            cx.notify();
            return;
        }
        self.edit_setting(key, written, cx);
    }

    /// The setting `key` is now `value`.
    pub(super) fn edit_setting(&mut self, key: &str, value: String, cx: &mut Context<Self>) {
        if let Some(page) = self.settings_page_mut() {
            let _ = page.edits.insert(key.to_owned(), value);
        }
        cx.notify();
    }

    /// Show the markup of `key` as it will look, or as its source again.
    pub(super) fn preview_setting(&mut self, key: &str, preview: bool, cx: &mut Context<Self>) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        if !preview {
            let _ = page.previews.remove(key);
            cx.notify();
            return;
        }
        let Some(html) = page
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.settings.iter().find(|s| s.key == key))
            .map(|setting| page.value_of(setting).to_owned())
        else {
            return;
        };
        let _ = page.previews.insert(key.to_owned(), None);
        let key = key.to_owned();
        self.read_page(html.into(), cx, move |shell, read, _| {
            if let Some(slot) = shell
                .settings_page_mut()
                .and_then(|page| page.previews.get_mut(&key))
            {
                *slot = Some(read);
            }
        });
        cx.notify();
    }

    /// Send what changed; the server says the settings again once it has
    /// taken them.
    pub(super) fn save_server_settings_page(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.settings_page_mut() else {
            return;
        };
        let changed = page.changed();
        if page.busy || changed.is_empty() {
            return;
        }
        page.error = None;
        page.saved = false;
        page.busy = true;
        self.engine.save_server_settings(changed);
        self.wait_for_settings(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(key: &str, kind: &str, label: &str) -> ServerSetting {
        ServerSetting {
            key: key.to_owned(),
            r#type: kind.to_owned(),
            label: label.to_owned(),
            ..ServerSetting::default()
        }
    }

    #[test]
    fn a_setting_is_edited_as_its_type_says_and_an_unknown_one_as_a_line() {
        assert_eq!(Kind::of(&setting("users", "int", "")), Kind::Number);
        assert_eq!(Kind::of(&setting("x", "colour", "")), Kind::Line);
        assert_eq!(Kind::of(&setting("rules", "text", "Rules")), Kind::Code);
        // The welcome text, said to be only several lines, is markup.
        assert_eq!(Kind::of(&setting("welcometext", "text", "")), Kind::Html);
        assert_eq!(Kind::of(&setting("x", "text", "MOTD")), Kind::Html);
        // A line named so is still a line.
        assert_eq!(Kind::of(&setting("welcome", "string", "")), Kind::Line);
    }

    #[test]
    fn a_number_field_takes_a_sign_and_digits() {
        assert!(numberish(""));
        assert!(numberish("-"));
        assert!(numberish("120"));
        assert!(numberish("-3"));
        assert!(!numberish("1e3"));
        assert!(!numberish("12a"));
    }

    #[test]
    fn only_what_changed_goes_and_a_secret_only_once_typed() {
        let mut page = SettingsPage::new();
        page.snapshot = Some(ServerSettingsSnapshot {
            settings: vec![
                ServerSetting {
                    value: Some("Rocks".to_owned()),
                    ..setting("name", "string", "")
                },
                ServerSetting {
                    secret: true,
                    ..setting("password", "password", "")
                },
            ],
            revision: 1,
        });
        let _ = page.edits.insert("name".to_owned(), "Rocks".to_owned());
        let _ = page.edits.insert("password".to_owned(), String::new());
        assert!(page.changed().is_empty(), "typed back as it was");
        let _ = page
            .edits
            .insert("password".to_owned(), "hunter2".to_owned());
        let changed = page.changed();
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].value.as_deref(), Some("hunter2"));
    }
}
