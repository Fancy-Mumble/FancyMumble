//! The server rail down the window's leading edge: a tile for each server
//! the engine is on, a fainter one for each saved server it is not on, a
//! way to add another, and the way off the one showing.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px,
};

use super::Shell;
use super::kit::{Avatar, IconButton, Tone, Variant};
use super::rail_arrange::{Change, Section};
use crate::engine::SessionEntry;
use crate::theme::Theme;

/// Every tile, and the buttons that bracket them, are one square.
const TILE: f32 = 40.0;
/// How wide the rail is with the servers' names beside their tiles.
const WIDE: f32 = 220.0;

pub(super) fn render(
    shell: &Shell,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let wide = shell.chrome.rail_wide;
    let drag = std::rc::Rc::clone(&shell.chrome.rail_drag);
    if !cx.has_active_drag() {
        // Set down, or the drag called off: nothing is carried any more.
        let _ = drag.carried.borrow_mut().take();
    }
    drag.drawn.borrow_mut().clear();
    let moving = drag
        .carried
        .borrow()
        .as_ref()
        .and_then(|carried| carried.moving(carried.aim()?));
    let servers = arranged(
        shell,
        entries(shell, wide, theme, cx),
        moving.as_ref(),
        wide,
        theme,
        cx,
    );
    // A theme may stand the tiles further apart, and below a band of tape.
    let marks = theme.skin.marks;
    let (gap, top) = marks.rail_spacing.unwrap_or((8.0, 10.0));
    div()
        .flex_none()
        .w(if wide {
            px(WIDE)
        } else {
            theme.skin.rail_width
        })
        .h_full()
        .relative()
        .flex()
        .flex_col()
        .when(!wide, Styled::items_center)
        .gap(px(gap))
        .pt(px(top))
        .pb(px(10.0))
        .px(px(7.5))
        .bg(theme.c.rail)
        .debug_selector(|| "rail".to_owned())
        .map(|rail| carrying(rail, drag, cx))
        // A rail drawn against the window needs no hairline beside it.
        .when(!marks.expander_ring, |rail| {
            rail.border_r_1().border_color(theme.c.line)
        })
        .children(super::kit::hazard(theme))
        .child(expander(wide, theme, cx))
        .child(rule(theme))
        .child(
            IconButton::new("friends", "users")
                .size(TILE)
                .glyph_size(22.0)
                .variant(Variant::Tonal)
                .tip("Friends")
                .on_click(cx.listener(|shell, _, _, cx| {
                    shell.panels.friends.open = true;
                    cx.notify();
                })),
        )
        .child(rule(theme))
        // A pixel closer than the rest, as the web UI's list sets them.
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(if marks.rail_spacing.is_some() {
                    gap
                } else {
                    7.0
                }))
                .when(wide, |list| {
                    list.child(search_field(shell, theme))
                        .children(naming_field(shell, theme, cx))
                })
                .children(servers)
                .child(
                    IconButton::new("add-session", "plus")
                        .size(TILE)
                        .glyph_size(15.0)
                        .settle_left()
                        .tone(Tone::Rail)
                        .variant(if shell.adding_server {
                            Variant::Tonal
                        } else {
                            Variant::Dashed
                        })
                        .tip("Add a server")
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.adding_server = !shell.adding_server;
                            shell.engine.refresh_pings();
                            cx.notify();
                        })),
                ),
        )
        .child(div().flex_1())
        .children(super::kit::rail_wordmark(theme).map(|mark| div().mb(px(4.0)).child(mark)))
        .child(
            IconButton::new("leave", "log-out")
                .size(TILE)
                .glyph_size(15.0)
                .settle_left()
                .tone(Tone::Danger)
                .when(marks.leave_plate, |leave| leave.variant(Variant::Plated))
                .tip("Leave server")
                .on_click(cx.listener(|shell, _, window, cx| shell.ask_to_leave(window, cx))),
        )
}

/// What the rail does with a server carried along it: keeps the lifted
/// tile inside, tells the others where it is, and sets it down where it
/// shows, though let go off the rail's side.
fn carrying(rail: gpui::Div, drag: std::rc::Rc<RailDrag>, cx: &mut Context<Shell>) -> gpui::Div {
    let this = cx.entity().downgrade();
    rail
        // Where it is drawn, for a carried tile to stay inside.
        .child(
            gpui::canvas(
                move |bounds, _, _| drag.bounds.set(Some(bounds)),
                move |bounds, (), window, _| {
                    let this = this.clone();
                    window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, _, cx| {
                        if phase == gpui::DispatchPhase::Capture
                            && cx.has_active_drag()
                            && !bounds.contains(&event.position)
                        {
                            let _ = this.update(cx, set_down);
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        // The lifted tile's middle, for the others to make room around.
        .on_drag_move::<DraggedServer>(|event, _, cx| {
            let dragged = event.drag(cx);
            let centre = dragged.lifted_top(event.event.position) + TILE / 2.0;
            if let Some(carried) = dragged.rail.carried.borrow_mut().as_mut() {
                carried.centre = centre;
            }
        })
        .on_drop(cx.listener(|shell, _: &DraggedServer, _, cx| set_down(shell, cx)))
}

/// What widens the rail to show the servers' names: an arrow, or the ring
/// a theme may draw in its place.
fn expander(wide: bool, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let widen = cx.listener(|shell, _, _, cx| {
        shell.chrome.rail_wide = !shell.chrome.rail_wide;
        cx.notify();
    });
    if let Some(ring) = super::kit::expander_ring(theme) {
        return div()
            .id("rail-widen")
            .debug_selector(|| "rail-widen".to_owned())
            .flex_none()
            .size(px(TILE))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(widen)
            .child(ring)
            .into_any_element();
    }
    IconButton::new(
        "rail-widen",
        if wide {
            "chevron-left"
        } else {
            "chevron-right"
        },
    )
    .size(TILE)
    .glyph_size(15.0)
    .settle_left()
    .tone(Tone::Rail)
    .tip(if wide {
        "Hide the servers' names"
    } else {
        "Show the servers' names"
    })
    .on_click(widen)
    .into_any_element()
}

/// The flash at the rail's edge beside the server on screen, where the
/// theme draws one: measured back across the room that centres the tile.
fn flash(theme: &Theme) -> Option<impl IntoElement + use<>> {
    let width = theme.skin.marks.rail_flash?;
    let edge = (f32::from(theme.skin.rail_width) - TILE) / 2.0;
    Some(
        div()
            .debug_selector(|| "mark-rail-flash".to_owned())
            .absolute()
            .left(px(-edge))
            .top(px(3.0))
            .bottom(px(3.0))
            .w(px(width))
            .bg(theme.c.accent_on_rail),
    )
}

/// The hairline between one group of the rail and the next.
fn rule(theme: &Theme) -> impl IntoElement + use<> {
    div()
        .flex_none()
        .w(px(22.0))
        .h(px(1.0))
        .mx(px(9.0))
        .bg(theme.c.line2)
}

/// One server on the rail, live or saved, with what arranges it.
struct Entry {
    /// `host:port`.
    key: String,
    /// What it is called on the rail.
    name: String,
    /// Whether it is a favourite; `None` where it is not saved.
    favorite: Option<bool>,
    tile: AnyElement,
}

/// Every server on the rail: those the engine is on, then the saved ones
/// nobody is on, each a click away from its way in.
fn entries(shell: &Shell, wide: bool, theme: &Theme, cx: &mut Context<Shell>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = shell
        .snapshot
        .sessions
        .iter()
        .map(|session| {
            let key = session.key.to_string();
            // A favourite if any way onto it is one.
            let favorite = shell
                .servers
                .iter()
                .filter(|server| format!("{}:{}", server.host, server.port) == key)
                .map(|server| server.favorite)
                .reduce(|any, favorite| any || favorite);
            Entry {
                name: shell.session_face(session).0.to_string(),
                tile: session_tile(shell, session, favorite, wide, theme, cx),
                key,
                favorite,
            }
        })
        .collect();
    let live = |key: &str| {
        shell
            .snapshot
            .sessions
            .iter()
            .any(|session| session.key.as_ref() == key)
    };
    entries.extend(
        super::connect::group(&shell.servers)
            .into_iter()
            .filter(|server| !live(&server.key))
            .map(|server| Entry {
                key: server.key.clone(),
                name: server.label.to_string(),
                favorite: Some(server.favorite),
                tile: saved_tile(shell, &server, wide, theme, cx),
            }),
    );
    entries
}

/// The servers in their order: favourites first, then those in no group,
/// then each group by name, joined by a line down its side. On the widened
/// rail, narrowed by the search and with the groups' names over them.
fn arranged(
    shell: &Shell,
    mut entries: Vec<Entry>,
    moving: Option<&Moving>,
    wide: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let wanted = if wide {
        shell.arrange.wanted(cx)
    } else {
        String::new()
    };
    // In the order they were dragged into; the rest as they come.
    entries.sort_by_key(|entry| shell.arrange.rank(&entry.key));
    let drag = &shell.chrome.rail_drag;
    let place =
        |entry: Entry, section: Section| placed(entry.key, section, entry.tile, moving, drag);
    let (mut favorites, mut loose) = (Vec::new(), Vec::new());
    let mut grouped: Vec<(String, Vec<AnyElement>)> = shell
        .arrange
        .names()
        .into_iter()
        .map(|name| (name, Vec::new()))
        .collect();
    let mut shown = 0;
    for entry in entries {
        if !super::rail_arrange::matches(&wanted, &entry.name, &entry.key) {
            continue;
        }
        shown += 1;
        if entry.favorite == Some(true) {
            favorites.push(place(entry, Section::Favourites));
        } else if let Some(group) = shell.arrange.group_of(&entry.key).map(str::to_owned) {
            if let Some((_, tiles)) = grouped.iter_mut().find(|(name, _)| *name == group) {
                tiles.push(place(entry, Section::Group(group)));
            }
        } else {
            loose.push(place(entry, Section::Loose));
        }
    }
    // The part of the rail a server is being carried into, lit.
    let joins = moving.and_then(|moving| moving.joins.as_ref());
    let mut out = Vec::new();
    if wide && !wanted.is_empty() && shown == 0 {
        out.push(
            div()
                .debug_selector(|| "rail-none-match".to_owned())
                .px(px(6.0))
                .text_size(px(12.0))
                .text_color(theme.c.dim)
                .child("No server matches")
                .into_any_element(),
        );
        return out;
    }
    let others = !loose.is_empty() || grouped.iter().any(|(_, tiles)| !tiles.is_empty());
    if !favorites.is_empty() {
        if wide {
            out.push(heading("Favourites", None, theme, cx));
        }
        out.extend(favorites);
        if others && !wide {
            out.push(rule(theme).into_any_element());
        }
    }
    if !loose.is_empty() {
        out.push(ungrouped(loose, joins == Some(&Section::Loose), theme));
    }
    for (name, tiles) in grouped.into_iter().filter(|(_, tiles)| !tiles.is_empty()) {
        if wide {
            out.push(heading(&name, Some(&name), theme, cx));
        }
        let lit = joins == Some(&Section::Group(name.clone()));
        out.push(joined(&name, tiles, lit, wide, theme));
    }
    // While a server is dragged on the widened rail: a group of its own, or
    // none.
    if wide && cx.has_active_drag() {
        out.push(drop_zone(
            "rail-drop-new",
            "Drop for a new group",
            theme,
            cx,
            Change::NewGroup,
        ));
        out.push(drop_zone(
            "rail-drop-out",
            "Drop to take out of its group",
            theme,
            cx,
            |key| Change::Group(key, None),
        ));
    }
    out
}

/// Where the rail and each of its servers were last drawn, and which
/// server is being carried along it: what keeps a carried tile in the rail,
/// and the others out of its way.
#[derive(Default)]
pub(super) struct RailDrag {
    bounds: std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>,
    /// Every server's place, as drawn in the last frame.
    drawn: std::cell::RefCell<Vec<Slot>>,
    carried: std::cell::RefCell<Option<Carried>>,
}

impl RailDrag {
    /// Whether `key` is the server being carried right now.
    fn carries(&self, key: &str, cx: &gpui::App) -> bool {
        cx.has_active_drag()
            && self
                .carried
                .borrow()
                .as_ref()
                .is_some_and(|carried| carried.key == key)
    }
}

/// Where one server sat, top to bottom, and in which part of the rail.
#[derive(Debug, Clone)]
struct Slot {
    key: String,
    section: Section,
    top: f32,
    bottom: f32,
}

/// The server being carried, and the rail as it stood when it was picked
/// up. The others are judged against where they were then, not where they
/// are drawn while they step aside: drawing the answer must never change
/// it.
#[derive(Debug)]
struct Carried {
    key: String,
    slots: Vec<Slot>,
    /// The middle of the lifted tile, up and down.
    centre: f32,
}

/// Where a carried server would land: the part of the rail, and in front of
/// which server there, or last in it.
#[derive(Debug, PartialEq, Eq)]
struct Aim {
    section: Section,
    before: Option<String>,
}

/// What the rail draws while a server is carried along it.
struct Moving {
    /// How far each server steps aside, up or down.
    room: std::collections::HashMap<String, f32>,
    /// The server carried out of its part of the rail, whose place there
    /// has closed: drawn nowhere until it is set down.
    gone: Option<String>,
    /// The other part of the rail it would join.
    joins: Option<Section>,
}

impl Carried {
    fn from(&self) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.key == self.key)
    }

    /// Where it would land if let go now. A favourite moves among the
    /// favourites; any other server anywhere but there.
    fn aim(&self) -> Option<Aim> {
        let from = self.from()?;
        let favourite = from.section == Section::Favourites;
        let mut spans: Vec<(&Section, f32, f32)> = Vec::new();
        for slot in &self.slots {
            if (slot.section == Section::Favourites) != favourite {
                continue;
            }
            match spans
                .iter_mut()
                .find(|(section, ..)| **section == slot.section)
            {
                Some(span) => {
                    span.1 = span.1.min(slot.top);
                    span.2 = span.2.max(slot.bottom);
                }
                None => spans.push((&slot.section, slot.top, slot.bottom)),
            }
        }
        let y = self.centre;
        let away = |(_, top, bottom): &&(&Section, f32, f32)| (top - y).max(y - bottom).max(0.0);
        let section = spans
            .iter()
            .min_by(|one, other| away(one).total_cmp(&away(other)))?
            .0
            .clone();
        let before = self
            .slots
            .iter()
            .filter(|slot| slot.section == section && slot.key != self.key)
            .find(|slot| y < f32::midpoint(slot.top, slot.bottom))
            .map(|slot| slot.key.clone());
        Some(Aim { section, before })
    }

    /// What the rail draws for `aim`: within its own part of the rail the
    /// servers between step over a place each, and the one carried takes
    /// the place they leave; carried to another part, the place it left
    /// closes.
    fn moving(&self, aim: Aim) -> Option<Moving> {
        let from = self.from()?;
        let own: Vec<&Slot> = self
            .slots
            .iter()
            .filter(|slot| slot.section == from.section)
            .collect();
        if aim.section == from.section {
            return Some(Moving {
                room: make_room(&own, &self.key, aim.before.as_deref()),
                gone: None,
                joins: None,
            });
        }
        let mut room = make_room(&own, &self.key, None);
        let _ = room.remove(&self.key);
        Some(Moving {
            room,
            gone: Some(self.key.clone()),
            joins: Some(aim.section),
        })
    }
}

/// How far each server must move, up or down, for `moved` to show where it
/// would land in front of `before` (or last): those between step over by a
/// place, and `moved` takes the place they leave. Those that stay are left
/// out.
fn make_room(
    slots: &[&Slot],
    moved: &str,
    before: Option<&str>,
) -> std::collections::HashMap<String, f32> {
    let mut room = std::collections::HashMap::new();
    let Some(from) = slots.iter().position(|slot| slot.key == moved) else {
        return room;
    };
    let to = match before {
        None => slots.len(),
        Some(before) => match slots.iter().position(|slot| slot.key == before) {
            Some(to) => to,
            None => return room,
        },
    };
    let landing = if to > from + 1 {
        // Further down: those between come up a place each.
        for pair in slots[from..to].windows(2) {
            let _ = room.insert(pair[1].key.clone(), pair[0].top - pair[1].top);
        }
        Some(slots[to - 1])
    } else if to < from {
        // Further up: those between go down a place each.
        for pair in slots[to..=from].windows(2) {
            let _ = room.insert(pair[0].key.clone(), pair[1].top - pair[0].top);
        }
        Some(slots[to])
    } else {
        None
    };
    if let Some(landing) = landing {
        let _ = room.insert(moved.to_owned(), landing.top - slots[from].top);
    }
    room
}

/// Every server on the rail, in the order they are shown.
fn rail_keys(shell: &Shell) -> Vec<String> {
    let mut keys: Vec<String> = shell
        .snapshot
        .sessions
        .iter()
        .map(|session| session.key.to_string())
        .collect();
    for server in super::connect::group(&shell.servers) {
        if !keys.contains(&server.key) {
            keys.push(server.key.clone());
        }
    }
    keys.sort_by_key(|key| shell.arrange.rank(key));
    keys
}

/// The carried server let go: set down where it was aimed.
fn set_down(shell: &mut Shell, cx: &mut Context<Shell>) {
    let Some(carried) = shell.chrome.rail_drag.carried.borrow_mut().take() else {
        return;
    };
    let Some(aim) = carried.aim() else {
        return;
    };
    let keys = rail_keys(shell);
    shell.place_server(&carried.key, &keys, &aim.section, aim.before.as_deref(), cx);
}

/// A server being dragged along the rail, to a group: what is carried, and
/// the tile itself, lifted. It follows the pointer up and down but keeps to
/// the rail's column and stays inside the rail, as the web UI's does.
#[derive(Clone)]
pub(super) struct DraggedServer {
    key: String,
    name: SharedString,
    picture: Option<std::sync::Arc<gpui::Image>>,
    /// A whole row on the widened rail, the bare tile on the narrow one.
    wide: bool,
    ink: gpui::Hsla,
    ground: gpui::Hsla,
    radius: gpui::Pixels,
    rail: std::rc::Rc<RailDrag>,
    /// The tile's top-left corner where it was picked up, in the window.
    from: gpui::Point<gpui::Pixels>,
    /// Where on the tile the pointer holds it.
    grip: gpui::Point<gpui::Pixels>,
}

impl DraggedServer {
    fn new(
        shell: &Shell,
        key: &str,
        name: impl Into<SharedString>,
        picture: Option<std::sync::Arc<gpui::Image>>,
        theme: &Theme,
    ) -> Self {
        Self {
            key: key.to_owned(),
            name: name.into(),
            picture,
            wide: shell.chrome.rail_wide,
            ink: theme.c.text,
            ground: theme.c.bg0,
            radius: theme.skin.radius_rail,
            rail: std::rc::Rc::clone(&shell.chrome.rail_drag),
            from: gpui::Point::default(),
            grip: gpui::Point::default(),
        }
    }

    /// Where the lifted tile's top is, for the pointer at `pointer`: held
    /// where it was gripped, and no further up or down than the rail runs.
    fn lifted_top(&self, pointer: gpui::Point<gpui::Pixels>) -> f32 {
        let top = f32::from(pointer.y - self.grip.y);
        match self.rail.bounds.get() {
            Some(rail) => {
                let highest = f32::from(rail.top());
                let lowest = (f32::from(rail.bottom()) - TILE).max(highest);
                top.clamp(highest, lowest)
            }
            None => top,
        }
    }

    /// How far to move the tile from where gpui would draw it, under the
    /// pointer: back into its column, and to its lifted height.
    fn shift(&self, pointer: gpui::Point<gpui::Pixels>) -> (f32, f32) {
        let drawn = pointer - self.grip;
        (
            f32::from(self.from.x) - f32::from(drawn.x),
            self.lifted_top(pointer) - f32::from(drawn.y),
        )
    }
}

impl Render for DraggedServer {
    fn render(&mut self, window: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        let (x, y) = self.shift(window.mouse_position());
        let face = Avatar::new(&self.name)
            .tile(&self.key)
            .picture(self.picture.as_ref())
            .size(TILE);
        let lifted = div()
            .debug_selector(|| "rail-carried".to_owned())
            .absolute()
            .left(px(x))
            .top(px(y))
            .h(px(TILE))
            .rounded(self.radius)
            .shadow_lg()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(face)
            .when(self.wide, |row| {
                // The row's width, inside the rail's padding.
                row.w(px(WIDE - 15.0)).bg(self.ground).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(self.ink)
                        .child(self.name.clone()),
                )
            })
            .when(!self.wide, |tile| tile.w(px(TILE)));
        // gpui puts the drag where the pointer is: the tile is placed from
        // there.
        div().size_0().child(lifted)
    }
}

/// Make a tile draggable along the rail, to another place or group.
fn draggable(tile: gpui::Stateful<gpui::Div>, dragged: DraggedServer) -> gpui::Stateful<gpui::Div> {
    tile.on_drag(dragged, |dragged, grip, window, cx| {
        let mut lifted = dragged.clone();
        lifted.grip = grip;
        lifted.from = window.mouse_position() - grip;
        let rail = &dragged.rail;
        *rail.carried.borrow_mut() = Some(Carried {
            key: dragged.key.clone(),
            slots: rail.drawn.borrow().clone(),
            centre: lifted.lifted_top(window.mouse_position()) + TILE / 2.0,
        });
        cx.new(|_| lifted)
    })
}

/// A server's tile where the rail puts it: stepped aside while another is
/// carried past, and measured where it is drawn.
fn placed(
    key: String,
    section: Section,
    tile: AnyElement,
    moving: Option<&Moving>,
    drag: &std::rc::Rc<RailDrag>,
) -> AnyElement {
    let step = moving
        .and_then(|moving| moving.room.get(&key))
        .copied()
        .unwrap_or(0.0);
    let gone = moving.is_some_and(|moving| moving.gone.as_ref() == Some(&key));
    let drag = std::rc::Rc::clone(drag);
    div()
        .flex_none()
        .relative()
        .top(px(step))
        .when(gone, |place| place.opacity(0.0))
        .child(tile)
        .child(
            gpui::canvas(
                move |bounds, _, _| {
                    drag.drawn.borrow_mut().push(Slot {
                        key,
                        section,
                        top: f32::from(bounds.top()),
                        bottom: f32::from(bounds.bottom()),
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
}

/// What a server dropped somewhere on the rail changes.
fn on_dropped<E: InteractiveElement>(
    element: E,
    theme: &Theme,
    cx: &mut Context<Shell>,
    change: impl Fn(String) -> Change + 'static,
) -> E {
    let lit = theme.c.accent.opacity(0.16);
    element
        .drag_over::<DraggedServer>(move |style, _, _, _| style.bg(lit))
        .on_drop(
            cx.listener(move |shell, dragged: &DraggedServer, window, cx| {
                shell.change_rail(change(dragged.key.clone()), window, cx);
            }),
        )
}

/// The servers in no group: carried among them, a server leaves its group,
/// and they light up while one is.
fn ungrouped(tiles: Vec<AnyElement>, lit: bool, theme: &Theme) -> AnyElement {
    div()
        .id("rail-ungrouped")
        .debug_selector(|| "rail-ungrouped".to_owned())
        .flex()
        .flex_col()
        .gap(px(7.0))
        .rounded(theme.skin.radius_rail)
        .when(lit, |section| section.bg(theme.c.accent.opacity(0.16)))
        .children(tiles)
        .into_any_element()
}

/// A place to drop a dragged server, with what dropping it there does.
fn drop_zone(
    id: &'static str,
    says: &'static str,
    theme: &Theme,
    cx: &mut Context<Shell>,
    change: impl Fn(String) -> Change + 'static,
) -> AnyElement {
    let zone = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .flex_none()
        .h(px(34.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.skin.radius_md)
        .border_1()
        .border_dashed()
        .border_color(theme.c.line2)
        .text_size(px(11.5))
        .text_color(theme.c.dim)
        .child(says);
    on_dropped(zone, theme, cx, change).into_any_element()
}

/// A group's servers, with the line down their side that joins them; lit
/// while a server is carried into it.
fn joined(name: &str, tiles: Vec<AnyElement>, lit: bool, wide: bool, theme: &Theme) -> AnyElement {
    let tag = name.to_owned();
    div()
        .id(SharedString::from(format!("rail-group-{name}")))
        .debug_selector(move || format!("rail-group-{tag}"))
        .rounded(theme.skin.radius_rail)
        .when(lit, |group| group.bg(theme.c.accent.opacity(0.16)))
        .relative()
        .flex()
        .flex_col()
        .gap(px(7.0))
        .children(tiles)
        .child(
            div()
                .absolute()
                .left(px(if wide { -5.0 } else { -6.0 }))
                .top(px(4.0))
                .bottom(px(4.0))
                .w(px(2.0))
                .rounded_full()
                .bg(theme.c.accent.opacity(0.6)),
        )
        .into_any_element()
}

/// The name over a section of the widened rail. A group's takes a right
/// click, to rename or end it.
fn heading(title: &str, group: Option<&str>, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let tag = title.to_owned();
    div()
        .id(SharedString::from(format!("rail-heading-{title}")))
        .debug_selector(move || format!("rail-heading-{tag}"))
        .pt(px(4.0))
        .px(px(4.0))
        .truncate()
        .text_size(px(10.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(theme.c.dim)
        .child(title.to_uppercase())
        .when_some(group.map(str::to_owned), |heading, group| {
            let joins = group.clone();
            on_dropped(heading, theme, cx, move |key| {
                Change::Group(key, Some(joins.clone()))
            })
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |shell, event: &gpui::MouseDownEvent, _, cx| {
                    let items = super::rail_arrange::Arrange::group_items(&group);
                    shell.open_menu(event.position, items, cx);
                }),
            )
        })
        .into_any_element()
}

/// The search over the widened rail's servers.
fn search_field(shell: &Shell, theme: &Theme) -> AnyElement {
    div()
        .debug_selector(|| "rail-search".to_owned())
        .flex_none()
        .h(px(32.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(10.0))
        .rounded(theme.skin.radius_md)
        .bg(theme.c.input)
        .border_1()
        .border_color(theme.c.line2)
        .text_size(px(12.0))
        .child(super::kit::icon("search", 12.0, theme.c.dim))
        .child(shell.arrange.search.clone())
        .into_any_element()
}

/// The field a group is named in, while one is being named.
fn naming_field(shell: &Shell, theme: &Theme, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let naming = shell.arrange.naming.as_ref()?;
    let says = match naming {
        super::rail_arrange::Naming::New(_) => "New group",
        super::rail_arrange::Naming::Rename(_) => "Rename group",
    };
    Some(
        div()
            .debug_selector(|| "rail-naming".to_owned())
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .px(px(4.0))
                    .text_size(px(10.5))
                    .text_color(theme.c.dim)
                    .child(says),
            )
            .child(
                div()
                    .h(px(32.0))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .pl(px(10.0))
                    .rounded(theme.skin.radius_md)
                    .bg(theme.c.input)
                    .border_1()
                    .border_color(theme.c.accent)
                    .text_size(px(12.0))
                    .child(div().flex_1().min_w_0().child(shell.arrange.name.clone()))
                    .child(
                        IconButton::new("rail-naming-cancel", "x")
                            .size(26.0)
                            .glyph_size(12.0)
                            .tip("Cancel")
                            .on_click(cx.listener(|shell, _, _, cx| shell.stop_naming(cx))),
                    ),
            )
            .into_any_element(),
    )
}

/// The star in the corner of a favourite's tile on the narrow rail.
fn star_badge(theme: &Theme) -> impl IntoElement + use<> {
    div()
        .absolute()
        .top(px(-4.0))
        .left(px(-4.0))
        .size(px(16.0))
        .rounded_full()
        .bg(theme.c.rail)
        .flex()
        .items_center()
        .justify_center()
        .child(super::kit::icon("star", 11.0, theme.c.accent))
}

/// The star at the end of a row on the widened rail: lit for a favourite,
/// faint for the rest, and a press makes it one or not.
fn star_toggle(key: &str, tag: &str, favorite: bool, cx: &mut Context<Shell>) -> AnyElement {
    let key = key.to_owned();
    IconButton::new("rail-star", "star")
        .selector(format!("rail-star-{tag}"))
        .size(26.0)
        .glyph_size(13.0)
        .tone(if favorite { Tone::Accent } else { Tone::Rail })
        .faded(!favorite)
        .tip(if favorite {
            "Remove from favourites"
        } else {
            "Add to favourites"
        })
        .on_click(cx.listener(move |shell, _, _, cx| {
            cx.stop_propagation();
            shell.set_favourite(&key, !favorite, cx);
        }))
        .into_any_element()
}

/// What a right click on a server's row adds on the widened rail: the ways
/// between groups.
fn with_groups(
    shell: &Shell,
    key: &str,
    mut items: Vec<super::menu::Item>,
) -> Vec<super::menu::Item> {
    if shell.chrome.rail_wide {
        items.extend(shell.arrange.items_for(key));
    }
    items
}

/// A saved server the engine is not on: its tile, fainter and with no pip,
/// and its name on a rail wide enough for names. A click shows the way
/// onto it; a right click, what a saved server's card offers.
fn saved_tile(
    shell: &Shell,
    server: &super::connect::ServerGroup<'_>,
    wide: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let key = server.key.clone();
    let tag = server.label.clone();
    let hover = theme.c.hover;
    // The one whose way in is on screen is drawn as itself.
    let chosen = shell.shows_connect_screen() && shell.selected_server.as_deref() == Some(&key);
    // Dragged, onto a group.
    let carried = shell.chrome.rail_drag.carries(&key, cx);
    draggable(
        div().id(SharedString::from(format!("saved-{key}"))),
        DraggedServer::new(shell, &key, server.label.clone(), None, theme),
    )
    .debug_selector(move || format!("saved-{tag}"))
    .flex_none()
    .flex()
    .items_center()
    .gap(px(10.0))
    .rounded(theme.skin.radius_rail)
    .cursor_pointer()
    .when(!chosen, |row| row.opacity(0.5))
    // One hover style: a second would replace the first.
    .hover(move |style| {
        let style = style.opacity(1.0);
        if wide { style.bg(hover) } else { style }
    })
    // Carried off, what it left is only a mark of where it was.
    .when(carried, |row| row.opacity(0.4))
    .tooltip(super::kit::keyed_tip(
        format!("{}: not connected", server.label),
        None::<&str>,
    ))
    .on_click(cx.listener({
        let key = key.clone();
        move |shell, _, _, cx| {
            shell.adding_server = true;
            shell.selected_server = Some(key.clone());
            shell.selected_identity = None;
            shell.engine.refresh_pings();
            cx.notify();
        }
    }))
    .on_mouse_down(gpui::MouseButton::Right, {
        let (host, port, favorite) = (server.host.clone(), server.port, server.favorite);
        cx.listener(move |shell, event: &gpui::MouseDownEvent, _, cx| {
            let items = super::menu::saved_server_items(&key, &host, port, favorite);
            let items = with_groups(shell, &key, items);
            shell.open_menu(event.position, items, cx);
        })
    })
    .child(
        div()
            .relative()
            .flex_none()
            .size(px(TILE))
            .child(Avatar::new(server.label).tile(&server.key).size(TILE))
            .when(server.favorite && !wide, |tile| {
                tile.child(star_badge(theme))
            }),
    )
    .when(wide, |row| {
        row.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .text_color(theme.c.muted)
                .child(server.label.clone()),
        )
        .child(star_toggle(&server.key, server.label, server.favorite, cx))
    })
    .into_any_element()
}

/// One server the engine is on: its tile, ringed while it is the one on
/// screen, with the pip that says the link is up; and its name, on a rail
/// wide enough for names.
fn session_tile(
    shell: &Shell,
    session: &SessionEntry,
    favorite: Option<bool>,
    wide: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    // The active tile is marked only while its server is showing: with the
    // connect screen up, none of them is "where you are".
    let showing = session.active && !shell.adding_server;
    let id = session.id.clone();
    let tag = session.name.clone();
    let (name, icon) = shell.session_face(session);
    let hover = theme.c.hover;
    let carried = shell.chrome.rail_drag.carries(&session.key, cx);
    draggable(
        div().id(SharedString::from(format!("session-{}", session.id))),
        DraggedServer::new(shell, &session.key, name.clone(), icon.clone(), theme),
    )
    .debug_selector(move || format!("session-{tag}"))
    .when(carried, |row| row.opacity(0.4))
    .flex_none()
    .flex()
    .items_center()
    .gap(px(10.0))
    .rounded(theme.skin.radius_rail)
    .cursor_pointer()
    .when(wide, |row| row.hover(move |style| style.bg(hover)))
    .on_click(cx.listener(move |shell, _, _, cx| {
        shell.adding_server = false;
        shell.panels.friends.open = false;
        shell.engine.activate_session(&id);
        cx.notify();
    }))
    .on_mouse_down(gpui::MouseButton::Right, {
        let (id, key) = (session.id.clone(), session.key.clone());
        cx.listener(move |shell, event: &gpui::MouseDownEvent, _, cx| {
            let items = super::menu::session_items(
                &id,
                showing.then(|| shell.root_rights()),
                favorite.map(|favorite| (&key, favorite)),
            );
            let items = with_groups(shell, &key, items);
            shell.open_menu(event.position, items, cx);
        })
    })
    .child(
        div()
            .relative()
            .flex_none()
            .size(px(TILE))
            .child(
                Avatar::new(&name)
                    .tile(&session.key)
                    .picture(icon.as_ref())
                    .size(TILE),
            )
            // The ring: two pixels of accent, two pixels clear of the tile.
            .when(showing, |tile| {
                tile.child(
                    div()
                        .absolute()
                        .top(px(-4.0))
                        .left(px(-4.0))
                        .size(px(TILE + 8.0))
                        .rounded(theme.skin.radius_rail + px(4.0))
                        .border_2()
                        .border_color(theme.c.accent),
                )
            })
            .when(showing && !wide, |tile| tile.children(flash(theme)))
            .when(favorite == Some(true) && !wide, |tile| {
                tile.child(star_badge(theme))
            })
            // The pip: a hole punched through the tile's corner, lit.
            .child(
                div()
                    .absolute()
                    .right(px(-3.0))
                    .bottom(px(-3.0))
                    .size(px(13.0))
                    .rounded_full()
                    .bg(theme.c.bg0)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(8.0))
                            .rounded_full()
                            .bg(if session.connecting {
                                theme.c.warn
                            } else {
                                theme.c.ok
                            }),
                    ),
            ),
    )
    .when(wide, |row| {
        row.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .text_color(if showing { theme.c.text } else { theme.c.muted })
                .child(name),
        )
        .children(favorite.map(|on| star_toggle(&session.key, &session.name, on, cx)))
    })
    .into_any_element()
}
