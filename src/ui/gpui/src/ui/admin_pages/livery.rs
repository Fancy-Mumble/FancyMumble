//! The Livery page's state: how the server appears on the connect screen,
//! as it said it, and as the operator is changing it. The web UI's
//! `LiveryAdmin` and `liveryAdmin.ts`.
//!
//! Only what differs from what the server holds goes back, over the
//! connection; the server pushes the new livery to everyone on it, this
//! page included, which is how the page learns its save was taken.

use std::sync::Arc;

use gpui::{AppContext as _, Context, Entity, SharedString, Subscription};

use super::super::Shell;
use super::super::text_input::{InputEvent, TextInput};
use crate::engine::LiveryEdit;
use crate::livery::{CONTRAST_ACCENT, Livery, Palette, Rgb, Tag, TagTone, clamp};
use crate::words::t;

/// How long each part may be, in characters, as the server holds them.
pub(in crate::ui) const NAME_MOST: usize = 64;
pub(in crate::ui) const TAGLINE_MOST: usize = 120;
pub(in crate::ui) const MOTD_MOST: usize = 400;
pub(in crate::ui) const TAG_LABEL_MOST: usize = 24;
pub(in crate::ui) const TAGS_MOST: usize = 4;

/// The tones a chip may take, in the web UI's order.
pub(in crate::ui) const TONES: [TagTone; 5] = [
    TagTone::Neutral,
    TagTone::Ok,
    TagTone::Warn,
    TagTone::Bad,
    TagTone::Accent,
];

/// The colours a client draws in where a server offers none, per mode:
/// surface, accent, text.
pub(in crate::ui) fn stock(dark: bool) -> (Rgb, Rgb, Rgb) {
    if dark {
        (
            Rgb([0x15, 0x1d, 0x38]),
            Rgb([0x41, 0xb4, 0xf9]),
            Rgb([0xee, 0xf0, 0xfb]),
        )
    } else {
        (
            Rgb([0xf6, 0xf4, 0xf0]),
            Rgb([0x5c, 0x62, 0xd8]),
            Rgb([0x26, 0x28, 0x2e]),
        )
    }
}

/// How many characters `text` is, as the server counts them.
pub(in crate::ui) fn used(text: &str) -> usize {
    text.chars().count()
}

/// One chip, as it is being written.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::ui) struct TagDraft {
    pub label: String,
    pub tone: TagTone,
    pub href: String,
}

/// A mode's colours as written, each `#rrggbb` or empty for stock.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::ui) struct Colours {
    pub accent: String,
    pub surface: String,
    pub aura_from: String,
    pub aura_to: String,
}

/// One of a mode's colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Field {
    Accent,
    Surface,
    AuraFrom,
    AuraTo,
}

impl Field {
    pub(in crate::ui) const ALL: [Self; 4] =
        [Self::Accent, Self::Surface, Self::AuraFrom, Self::AuraTo];

    /// What the server calls it.
    pub(in crate::ui) const fn key(self) -> &'static str {
        match self {
            Self::Accent => "accent",
            Self::Surface => "surface",
            Self::AuraFrom => "aura_from",
            Self::AuraTo => "aura_to",
        }
    }
}

impl Colours {
    pub(in crate::ui) fn get(&self, field: Field) -> &str {
        match field {
            Field::Accent => &self.accent,
            Field::Surface => &self.surface,
            Field::AuraFrom => &self.aura_from,
            Field::AuraTo => &self.aura_to,
        }
    }

    fn set(&mut self, field: Field, value: String) {
        *match field {
            Field::Accent => &mut self.accent,
            Field::Surface => &mut self.surface,
            Field::AuraFrom => &mut self.aura_from,
            Field::AuraTo => &mut self.aura_to,
        } = value;
    }

    /// `field` as a colour, where it is one.
    pub(in crate::ui) fn colour(&self, field: Field) -> Option<Rgb> {
        self.get(field).parse().ok()
    }

    fn is_empty(&self) -> bool {
        Field::ALL.iter().all(|field| self.get(*field).is_empty())
    }

    fn of(palette: Option<&Palette>) -> Self {
        let said =
            |colour: Option<Rgb>| colour.map(|colour| colour.to_string()).unwrap_or_default();
        palette.map_or_else(Self::default, |palette| Self {
            accent: said(palette.accent),
            surface: said(palette.surface),
            aura_from: said(palette.aura_from),
            aura_to: said(palette.aura_to),
        })
    }

    /// The palette to send, or the first colour that is not one.
    fn palette(&self, mode: &str) -> Result<Palette, String> {
        let mut palette = Palette::default();
        for field in Field::ALL {
            let written = self.get(field).trim();
            if written.is_empty() {
                continue;
            }
            let colour = written
                .parse()
                .map_err(|()| format!("{mode}.{} must be a #rrggbb colour", field.key()))?;
            *match field {
                Field::Accent => &mut palette.accent,
                Field::Surface => &mut palette.surface,
                Field::AuraFrom => &mut palette.aura_from,
                Field::AuraTo => &mut palette.aura_to,
            } = Some(colour);
        }
        Ok(palette)
    }
}

/// What the page edits: the livery's words, chips, focus and colours.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::ui) struct Draft {
    pub name: String,
    pub tagline: String,
    pub motd: String,
    pub focus_y: u8,
    pub tags: Vec<TagDraft>,
    pub dark: Colours,
    pub light: Colours,
}

impl Draft {
    fn of(livery: Option<&Livery>) -> Self {
        let Some(livery) = livery else {
            return Self::default();
        };
        let text = |said: &Option<SharedString>| {
            said.as_ref().map(ToString::to_string).unwrap_or_default()
        };
        Self {
            name: text(&livery.name),
            tagline: text(&livery.tagline),
            motd: text(&livery.motd),
            focus_y: livery.focus.1,
            tags: livery
                .tags
                .iter()
                .map(|tag| TagDraft {
                    label: tag.label.to_string(),
                    tone: tag.tone,
                    href: tag
                        .href
                        .as_ref()
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                })
                .collect(),
            dark: Colours::of(livery.dark.as_ref()),
            light: Colours::of(livery.light.as_ref()),
        }
    }

    pub(in crate::ui) fn colours(&self, dark: bool) -> &Colours {
        if dark { &self.dark } else { &self.light }
    }

    fn colours_mut(&mut self, dark: bool) -> &mut Colours {
        if dark {
            &mut self.dark
        } else {
            &mut self.light
        }
    }

    /// Whether the server's own colours are on: any colour of either mode.
    pub(in crate::ui) fn coloured(&self) -> bool {
        !self.dark.is_empty() || !self.light.is_empty()
    }

    /// Whether a part is longer than the server keeps.
    pub(in crate::ui) fn too_long(&self) -> bool {
        used(&self.name) > NAME_MOST
            || used(&self.tagline) > TAGLINE_MOST
            || used(&self.motd) > MOTD_MOST
            || self
                .tags
                .iter()
                .any(|tag| used(&tag.label) > TAG_LABEL_MOST)
    }

    /// What differs from `saved`, as it goes to the server; or the first
    /// colour that is not one.
    pub(in crate::ui) fn edit_from(&self, saved: &Self) -> Result<LiveryEdit, String> {
        let text = |now: &String, was: &String| (now != was).then(|| now.clone());
        Ok(LiveryEdit {
            name: text(&self.name, &saved.name),
            tagline: text(&self.tagline, &saved.tagline),
            motd: text(&self.motd, &saved.motd),
            focus_y: (self.focus_y != saved.focus_y).then_some(self.focus_y),
            tags: (self.tags != saved.tags).then(|| {
                self.tags
                    .iter()
                    .map(|tag| Tag {
                        label: tag.label.clone().into(),
                        tone: tag.tone,
                        href: Some(tag.href.trim())
                            .filter(|href| !href.is_empty())
                            .map(|href| href.to_owned().into()),
                    })
                    .collect()
            }),
            dark: if self.dark == saved.dark {
                None
            } else {
                Some(self.dark.palette("dark")?)
            },
            light: if self.light == saved.light {
                None
            } else {
                Some(self.light.palette("light")?)
            },
        })
    }

    /// The accent a client paints in `dark` or light mode, and the one
    /// written where the client has to lighten it to keep text legible on
    /// the surface: the web UI's `clampHex`.
    pub(in crate::ui) fn shown_accent(&self, dark: bool) -> (Rgb, Option<Rgb>) {
        let (surface, accent, _) = stock(dark);
        let colours = self.colours(dark);
        let surface = colours.colour(Field::Surface).unwrap_or(surface);
        let stored = colours.colour(Field::Accent).unwrap_or(accent);
        let shown = clamp(stored, surface, CONTRAST_ACCENT);
        (shown, (shown != stored).then_some(stored))
    }
}

/// Which of a mode's colours is open for editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Slot {
    Accent,
    Surface,
    Aura,
}

impl Slot {
    pub(in crate::ui) const ALL: [Self; 3] = [Self::Accent, Self::Surface, Self::Aura];

    /// What the web UI calls it.
    pub(in crate::ui) const fn id(self) -> &'static str {
        match self {
            Self::Accent => "accent",
            Self::Surface => "surface",
            Self::Aura => "aura",
        }
    }

    pub(in crate::ui) fn name(self) -> SharedString {
        match self {
            Self::Accent => t!("accent"),
            Self::Surface => t!("surface"),
            Self::Aura => t!("aura"),
        }
    }

    /// The colours it edits.
    pub(in crate::ui) const fn fields(self) -> &'static [Field] {
        match self {
            Self::Accent => &[Field::Accent],
            Self::Surface => &[Field::Surface],
            Self::Aura => &[Field::AuraFrom, Field::AuraTo],
        }
    }
}

/// The boxes the page is typed into.
pub(in crate::ui) struct Fields {
    pub name: Entity<TextInput>,
    pub tagline: Entity<TextInput>,
    pub motd: Entity<TextInput>,
    /// Each chip's label and link.
    pub tags: Vec<(Entity<TextInput>, Entity<TextInput>)>,
    /// Each colour of the dark mode, then of the light, in [`Field::ALL`]'s
    /// order.
    pub colours: Vec<Entity<TextInput>>,
}

impl Fields {
    pub(in crate::ui) fn colour(&self, dark: bool, field: Field) -> &Entity<TextInput> {
        let at = Field::ALL.iter().position(|one| *one == field).unwrap_or(0);
        &self.colours[if dark { at } else { at + Field::ALL.len() }]
    }
}

/// The Livery page.
pub(in crate::ui) struct LiveryPage {
    /// What the server holds, as the page reads it.
    pub saved: Draft,
    /// What the operator has made of it.
    pub draft: Draft,
    pub version: u64,
    pub digest: SharedString,
    pub banner: Option<Arc<gpui::Image>>,
    pub icon: Option<Arc<gpui::Image>>,
    /// Whether the dark mode is the one being edited and previewed.
    pub dark: bool,
    /// The colour open for editing, if one is.
    pub open: Option<Slot>,
    pub error: Option<SharedString>,
    pub fields: Option<Fields>,
    _watch: Vec<Subscription>,
}

impl LiveryPage {
    /// Whether anything was changed.
    pub(in crate::ui) fn dirty(&self) -> bool {
        self.draft != self.saved
    }

    /// Put away what is open over the page: the colour being edited.
    pub(super) fn dismiss(&mut self) -> bool {
        self.open.take().is_some()
    }
}

/// What a box of the page holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Typed {
    Name,
    Tagline,
    Motd,
    TagLabel(usize),
    TagHref(usize),
    Colour(bool, Field),
}

impl Shell {
    pub(in crate::ui) fn livery_page(&self) -> Option<&LiveryPage> {
        self.panels.admin_page.as_ref()?.livery.as_ref()
    }

    fn livery_page_mut(&mut self) -> Option<&mut LiveryPage> {
        self.panels.admin_page.as_mut()?.livery.as_mut()
    }

    /// The livery of the server on screen, as the engine holds it.
    fn active_livery(&self) -> Option<Arc<Livery>> {
        let session = self
            .snapshot
            .sessions
            .iter()
            .find(|session| session.active)?;
        self.engine.live_livery(&session.key)
    }

    /// Make the page with the livery the server has said.
    pub(super) fn open_livery(&mut self, cx: &mut Context<Self>) {
        let dark = cx.global::<crate::theme::ActiveTheme>().0.mode == crate::theme::Mode::Dark;
        if let Some(open) = self.panels.admin_page.as_mut() {
            open.livery = Some(LiveryPage {
                saved: Draft::default(),
                draft: Draft::default(),
                version: 0,
                digest: SharedString::default(),
                banner: None,
                icon: None,
                dark,
                open: None,
                error: None,
                fields: None,
                _watch: Vec::new(),
            });
        }
        self.adopt_livery(cx);
    }

    /// The server said its livery again, maybe because of this page's
    /// save: the page shows it, and what was being written gives way, as
    /// the web UI's does.
    pub(in crate::ui) fn livery_page_news(&mut self, cx: &mut Context<Self>) {
        if self.livery_page().is_some() {
            self.adopt_livery(cx);
            cx.notify();
        }
    }

    /// A change to the livery did not go out: why.
    pub(super) fn livery_refused(&mut self, reason: &SharedString, cx: &mut Context<Self>) {
        if let Some(page) = self.livery_page_mut() {
            page.error = Some(reason.clone());
        }
        cx.notify();
    }

    fn adopt_livery(&mut self, cx: &mut Context<Self>) {
        let livery = self.active_livery();
        let Some(page) = self.livery_page_mut() else {
            return;
        };
        let read = Draft::of(livery.as_deref());
        page.saved = read.clone();
        page.draft = read;
        page.version = livery.as_ref().map_or(0, |livery| livery.version);
        page.digest = livery
            .as_ref()
            .map(|livery| livery.digest.clone())
            .unwrap_or_default();
        page.banner = livery.as_ref().and_then(|livery| livery.banner.clone());
        page.icon = livery.as_ref().and_then(|livery| livery.icon.clone());
        self.make_livery_fields(cx);
    }

    /// A box holding `text`, which tells the page what is typed into it.
    fn livery_box(
        typed: Typed,
        text: &str,
        placeholder: SharedString,
        multiline: bool,
        watch: &mut Vec<Subscription>,
        cx: &mut Context<Self>,
    ) -> Entity<TextInput> {
        let field = cx.new(|cx| {
            let mut input = TextInput::new(placeholder, cx);
            if multiline {
                input = input.multiline();
            }
            input.set_text(text.to_owned());
            input
        });
        watch.push(cx.subscribe(&field, move |shell, field, event, cx| {
            if matches!(event, InputEvent::Changed) {
                let written = field.read(cx).text().to_owned();
                shell.typed_livery(typed, written, cx);
            }
        }));
        field
    }

    /// A box for every part of the draft, holding what it holds.
    fn make_livery_fields(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.livery_page().map(|page| page.draft.clone()) else {
            return;
        };
        let mut watch = Vec::new();
        let none = SharedString::default;
        let name = Self::livery_box(
            Typed::Name,
            &draft.name,
            "your.server".into(),
            false,
            &mut watch,
            cx,
        );
        let tagline = Self::livery_box(
            Typed::Tagline,
            &draft.tagline,
            none(),
            false,
            &mut watch,
            cx,
        );
        let motd = Self::livery_box(Typed::Motd, &draft.motd, none(), true, &mut watch, cx);
        let tags = draft
            .tags
            .iter()
            .enumerate()
            .map(|(at, tag)| {
                (
                    Self::livery_box(
                        Typed::TagLabel(at),
                        &tag.label,
                        t!("Label"),
                        false,
                        &mut watch,
                        cx,
                    ),
                    Self::livery_box(
                        Typed::TagHref(at),
                        &tag.href,
                        t!("https:// (optional)"),
                        false,
                        &mut watch,
                        cx,
                    ),
                )
            })
            .collect();
        let colours = [true, false]
            .into_iter()
            .flat_map(|dark| Field::ALL.map(|field| (dark, field)))
            .map(|(dark, field)| {
                Self::livery_box(
                    Typed::Colour(dark, field),
                    draft.colours(dark).get(field),
                    t!("stock"),
                    false,
                    &mut watch,
                    cx,
                )
            })
            .collect();
        if let Some(page) = self.livery_page_mut() {
            page.fields = Some(Fields {
                name,
                tagline,
                motd,
                tags,
                colours,
            });
            page._watch = watch;
        }
    }

    /// Something was typed into the box of `typed`.
    fn typed_livery(&mut self, typed: Typed, written: String, cx: &mut Context<Self>) {
        let Some(page) = self.livery_page_mut() else {
            return;
        };
        let draft = &mut page.draft;
        match typed {
            Typed::Name => draft.name = written,
            Typed::Tagline => draft.tagline = written,
            Typed::Motd => draft.motd = written,
            Typed::TagLabel(at) => {
                if let Some(tag) = draft.tags.get_mut(at) {
                    tag.label = written;
                }
            }
            Typed::TagHref(at) => {
                if let Some(tag) = draft.tags.get_mut(at) {
                    tag.href = written;
                }
            }
            Typed::Colour(dark, field) => draft
                .colours_mut(dark)
                .set(field, written.trim().to_owned()),
        }
        cx.notify();
    }

    /// Change the draft by `change`, which the boxes cannot show as typed:
    /// they are made again from it.
    fn redraft_livery(&mut self, change: impl FnOnce(&mut Draft), cx: &mut Context<Self>) {
        let Some(page) = self.livery_page_mut() else {
            return;
        };
        change(&mut page.draft);
        self.make_livery_fields(cx);
        cx.notify();
    }

    /// Give the chip at `at` the tone `tone`.
    pub(super) fn tone_livery_tag(&mut self, at: usize, tone: TagTone, cx: &mut Context<Self>) {
        if let Some(tag) = self
            .livery_page_mut()
            .and_then(|page| page.draft.tags.get_mut(at))
        {
            tag.tone = tone;
        }
        cx.notify();
    }

    /// Add a chip, while there is room for one.
    pub(super) fn add_livery_tag(&mut self, cx: &mut Context<Self>) {
        self.redraft_livery(
            |draft| {
                if draft.tags.len() < TAGS_MOST {
                    draft.tags.push(TagDraft::default());
                }
            },
            cx,
        );
    }

    /// Take the chip at `at` away.
    pub(super) fn remove_livery_tag(&mut self, at: usize, cx: &mut Context<Self>) {
        self.redraft_livery(
            |draft| {
                if at < draft.tags.len() {
                    let _ = draft.tags.remove(at);
                }
            },
            cx,
        );
    }

    /// Where the banner is cut around, in percent down.
    pub(super) fn focus_livery(&mut self, y: u8, cx: &mut Context<Self>) {
        if let Some(page) = self.livery_page_mut() {
            page.draft.focus_y = y.min(100);
        }
        cx.notify();
    }

    /// Turn the server's own colours on, with the stock accent of the dark
    /// mode to begin from, or off, clearing every one.
    pub(super) fn switch_livery_colours(&mut self, cx: &mut Context<Self>) {
        self.redraft_livery(
            |draft| {
                if draft.coloured() {
                    draft.dark = Colours::default();
                    draft.light = Colours::default();
                } else {
                    draft.dark = Colours {
                        accent: stock(true).1.to_string(),
                        ..Colours::default()
                    };
                }
            },
            cx,
        );
        if let Some(page) = self.livery_page_mut().filter(|page| !page.draft.coloured()) {
            page.open = None;
        }
    }

    /// Edit, or stop editing, the colour `slot` of `dark` or light mode;
    /// the preview follows the mode.
    pub(super) fn open_livery_slot(&mut self, dark: bool, slot: Slot, cx: &mut Context<Self>) {
        if let Some(page) = self.livery_page_mut() {
            let same = page.open == Some(slot) && page.dark == dark;
            page.dark = dark;
            page.open = (!same).then_some(slot);
        }
        cx.notify();
    }

    pub(super) fn close_livery_slot(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.livery_page_mut() {
            page.open = None;
        }
        cx.notify();
    }

    /// Edit and preview `dark` or light mode.
    pub(super) fn livery_mode(&mut self, dark: bool, cx: &mut Context<Self>) {
        if let Some(page) = self.livery_page_mut() {
            page.dark = dark;
        }
        cx.notify();
    }

    /// Set a colour of the mode being edited: picked, or cleared to stock.
    pub(super) fn set_livery_colour(
        &mut self,
        field: Field,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.livery_page_mut() else {
            return;
        };
        let dark = page.dark;
        page.draft.colours_mut(dark).set(field, value.clone());
        if let Some(fields) = page.fields.as_ref() {
            let field = fields.colour(dark, field).clone();
            field.update(cx, |input, _| input.set_text(value));
        }
        cx.notify();
    }

    /// Send what differs from what the server holds. The server's push of
    /// the new livery is what the page shows next; until then it holds the
    /// draft as saved, so the form does not flicker back.
    pub(super) fn save_livery(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.livery_page_mut() else {
            return;
        };
        if !page.dirty() || page.draft.too_long() {
            return;
        }
        match page.draft.edit_from(&page.saved) {
            Ok(edit) => {
                page.error = None;
                page.saved = page.draft.clone();
                self.engine.update_livery(edit);
            }
            Err(reason) => page.error = Some(reason.into()),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed_is_sent() {
        let saved = Draft {
            name: "Kumo".to_owned(),
            tagline: "Clouds".to_owned(),
            ..Draft::default()
        };
        let mut draft = saved.clone();
        draft.tagline = String::new();
        draft.light.accent = "#5c62d8".to_owned();
        let edit = draft.edit_from(&saved).expect("an edit");
        assert_eq!(edit.name, None);
        assert_eq!(
            edit.tagline.as_deref(),
            Some(""),
            "a cleared part is sent empty"
        );
        assert_eq!(edit.dark, None);
        assert_eq!(
            edit.light.and_then(|light| light.accent),
            Some(Rgb([0x5c, 0x62, 0xd8]))
        );
    }

    #[test]
    fn a_colour_that_is_not_one_is_not_sent() {
        let mut draft = Draft::default();
        draft.dark.surface = "#12345".to_owned();
        let error = draft.edit_from(&Draft::default()).expect_err("refused");
        assert!(error.contains("dark.surface"), "{error}");
    }

    #[test]
    fn a_dim_accent_is_lightened_on_a_dark_surface() {
        let mut draft = Draft::default();
        draft.dark.accent = "#202020".to_owned();
        let (shown, stored) = draft.shown_accent(true);
        assert_eq!(stored, Some(Rgb([0x20, 0x20, 0x20])));
        assert_ne!(shown, Rgb([0x20, 0x20, 0x20]));
        assert_eq!(
            Draft::default().shown_accent(true).1,
            None,
            "stock is legible"
        );
    }

    #[test]
    fn length_counts_characters_not_bytes() {
        let draft = Draft {
            name: "雲".repeat(NAME_MOST),
            ..Draft::default()
        };
        assert!(!draft.too_long());
    }
}
