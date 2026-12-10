//! How the servers on the rail are arranged: in groups the user names, and
//! narrowed by a search. Both only on the widened rail; the narrow one
//! shows the arrangement, favourites first and each group joined by a line.

use std::collections::BTreeMap;

use gpui::{AppContext, Context, Entity, Subscription, Window};

use super::Shell;
use super::menu::{Command, Item};
use super::text_input::{InputEvent, TextInput};

/// What is being named in the field at the top of the widened rail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Naming {
    /// A new group, for the server at this `host:port`.
    New(String),
    /// The group of this name, to be called something else.
    Rename(String),
}

/// A change to the arrangement, from a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Change {
    /// Put the server at this `host:port` in a group, or in none.
    Group(String, Option<String>),
    /// Name a new group for the server at this `host:port`.
    NewGroup(String),
    /// Give a group another name.
    Rename(String),
    /// Take every server out of a group, and so end it.
    Ungroup(String),
}

pub(super) struct Arrange {
    /// The group each server is in, by `host:port`.
    pub groups: BTreeMap<String, String>,
    /// The order the servers were dragged into, by `host:port`; those not
    /// in it follow, as they come.
    pub order: Vec<String>,
    /// What the widened rail is narrowed to.
    pub search: Entity<TextInput>,
    /// The field a group is named in, and what it names, while it is open.
    pub name: Entity<TextInput>,
    pub naming: Option<Naming>,
}

impl Arrange {
    /// As kept, with its fields, and what the shell does when they are
    /// written in.
    pub(super) fn new(
        groups: BTreeMap<String, String>,
        order: Vec<String>,
        cx: &mut Context<Shell>,
    ) -> (Self, [Subscription; 2]) {
        let search = cx.new(|cx| TextInput::new("Search servers", cx));
        let name = cx.new(|cx| TextInput::new("Group name", cx));
        let subscriptions = [
            cx.subscribe(&search, |_, _, _, cx| cx.notify()),
            cx.subscribe(&name, |shell, _, event, cx| match event {
                InputEvent::Submitted(text) => shell.name_group(text, cx),
                _ => cx.notify(),
            }),
        ];
        (
            Self {
                groups,
                order,
                search,
                name,
                naming: None,
            },
            subscriptions,
        )
    }

    /// The group the server at `key` is in.
    pub(super) fn group_of(&self, key: &str) -> Option<&str> {
        self.groups.get(key).map(String::as_str)
    }

    /// Where the server at `key` comes in the dragged order: those never
    /// dragged after every one that was.
    pub(super) fn rank(&self, key: &str) -> usize {
        self.order
            .iter()
            .position(|kept| kept == key)
            .unwrap_or(usize::MAX)
    }

    /// Every group there is, by name.
    pub(super) fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.groups.values().cloned().collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup();
        names
    }

    /// What the widened rail is narrowed to, as typed, in lower case.
    pub(super) fn wanted(&self, cx: &gpui::App) -> String {
        self.search.read(cx).text().trim().to_lowercase()
    }

    /// The entries that move the server at `key` between groups: to each
    /// other group, into a new one, and out of the one it is in.
    pub(super) fn items_for(&self, key: &str) -> Vec<Item> {
        let current = self.group_of(key);
        let mut items: Vec<Item> = self
            .names()
            .into_iter()
            .filter(|name| Some(name.as_str()) != current)
            .map(|name| {
                Item::new(
                    &format!("Move to {name}"),
                    Command::Rail(Change::Group(key.to_owned(), Some(name))),
                )
            })
            .collect();
        items.push(Item::new(
            "New group…",
            Command::Rail(Change::NewGroup(key.to_owned())),
        ));
        if current.is_some() {
            items.push(Item::new(
                "Remove from group",
                Command::Rail(Change::Group(key.to_owned(), None)),
            ));
        }
        if let Some(first) = items.first_mut() {
            first.rule = true;
        }
        items
    }

    /// The entries for a right click on a group's heading.
    pub(super) fn group_items(name: &str) -> Vec<Item> {
        vec![
            Item::new("Rename…", Command::Rail(Change::Rename(name.to_owned()))),
            Item::new("Ungroup", Command::Rail(Change::Ungroup(name.to_owned()))),
        ]
    }
}

impl Shell {
    /// Make a change to how the rail is arranged.
    pub(super) fn change_rail(
        &mut self,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let arrange = &mut self.arrange;
        match change {
            Change::Group(key, Some(name)) => {
                let _ = arrange.groups.insert(key, name);
            }
            Change::Group(key, None) => {
                let _ = arrange.groups.remove(&key);
            }
            Change::Ungroup(name) => arrange.groups.retain(|_, group| *group != name),
            Change::NewGroup(key) => {
                arrange.naming = Some(Naming::New(key));
                arrange.name.update(cx, |field, _| field.clear());
                self.focus_group_name(window, cx);
                return;
            }
            Change::Rename(name) => {
                arrange
                    .name
                    .update(cx, |field, _| field.set_text(name.clone()));
                arrange.naming = Some(Naming::Rename(name));
                self.focus_group_name(window, cx);
                return;
            }
        }
        self.remember_settings(cx);
        cx.notify();
    }

    /// A server dropped on the rail: in front of `before`, or last, out of
    /// `keys` (every server, in the order they are shown), and into the
    /// section it was dropped in.
    pub(super) fn place_server(
        &mut self,
        key: &str,
        keys: &[String],
        into: &Section,
        before: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.arrange.order = reordered(keys, key, before);
        match into {
            Section::Favourites => {}
            Section::Loose => {
                let _ = self.arrange.groups.remove(key);
            }
            Section::Group(name) => {
                let _ = self.arrange.groups.insert(key.to_owned(), name.clone());
            }
        }
        self.remember_settings(cx);
        cx.notify();
    }

    fn focus_group_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chrome.rail_wide = true;
        let field = self.arrange.name.clone();
        field.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    /// The group name typed: make the group, or rename it.
    pub(super) fn name_group(&mut self, typed: &str, cx: &mut Context<Self>) {
        let name = typed.trim().to_owned();
        let arrange = &mut self.arrange;
        match arrange.naming.take() {
            Some(_) if name.is_empty() => {}
            Some(Naming::New(key)) => {
                let _ = arrange.groups.insert(key, name);
            }
            Some(Naming::Rename(old)) => {
                for group in arrange.groups.values_mut().filter(|group| **group == old) {
                    group.clone_from(&name);
                }
            }
            None => return,
        }
        arrange.name.update(cx, |field, _| field.clear());
        self.remember_settings(cx);
        cx.notify();
    }

    /// Put the naming field away without naming anything.
    pub(super) fn stop_naming(&mut self, cx: &mut Context<Self>) {
        self.arrange.naming = None;
        self.arrange.name.update(cx, |field, _| field.clear());
        cx.notify();
    }
}

/// The part of the rail a server is in, which its order is kept within.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Section {
    Favourites,
    /// The servers in no group.
    Loose,
    Group(String),
}

/// `keys` with `moved` taken out and put back in front of `before`, or at
/// the end. Dropped in front of itself, nothing moves.
pub(super) fn reordered(keys: &[String], moved: &str, before: Option<&str>) -> Vec<String> {
    if before == Some(moved) || !keys.iter().any(|key| key == moved) {
        return keys.to_vec();
    }
    let mut rest: Vec<String> = keys.iter().filter(|key| *key != moved).cloned().collect();
    let at = before
        .and_then(|before| rest.iter().position(|key| key == before))
        .unwrap_or(rest.len());
    rest.insert(at, moved.to_owned());
    rest
}

/// Matches what the widened rail is narrowed to.
pub(super) fn matches(wanted: &str, name: &str, key: &str) -> bool {
    wanted.is_empty() || name.to_lowercase().contains(wanted) || key.to_lowercase().contains(wanted)
}
