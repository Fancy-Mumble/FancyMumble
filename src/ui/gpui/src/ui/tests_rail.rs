//! The server rail's arrangement: favourites first, groups joined by a
//! line, and on the widened rail a search, the groups' names and a star.

use gpui::{TestAppContext, VisualTestContext};

use super::rail_arrange::Change;
use super::tests::click;
use crate::engine::{Engine, SavedServer};

fn saved(name: &str, favorite: bool) -> SavedServer {
    SavedServer {
        id: format!("id-{name}").into(),
        label: name.to_owned().into(),
        host: format!("{}.test", name.to_lowercase()).into(),
        port: 64738,
        username: "Alex".into(),
        certificate: None,
        favorite,
    }
}

fn key(name: &str) -> String {
    format!("{}.test:64738", name.to_lowercase())
}

fn top(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Pixels {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("`{selector}` is on the rail"))
        .top()
}

#[gpui::test]
fn favourites_lead_the_rail_and_groups_are_joined(cx: &mut TestAppContext) {
    let (shell, engine, cx) = super::tests::shell(cx);
    for server in [
        saved("Bravo", false),
        saved("Charlie", false),
        saved("Alpha", true),
    ] {
        engine.save_server(server);
    }
    cx.run_until_parked();
    assert!(
        top(cx, "saved-Alpha") < top(cx, "saved-Bravo"),
        "the favourite first, though saved last"
    );

    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_rail(
                Change::Group(key("Charlie"), Some("Work".into())),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    let group = cx
        .debug_bounds("rail-group-Work")
        .expect("the group, joined");
    assert!(group.contains(&cx.debug_bounds("saved-Charlie").expect("in it").center()));
    assert!(
        cx.debug_bounds("rail-heading-Work").is_none() && cx.debug_bounds("rail-search").is_none(),
        "names and the search only on the widened rail"
    );

    click(cx, "rail-widen");
    assert!(cx.debug_bounds("rail-heading-Favourites").is_some());
    assert!(cx.debug_bounds("rail-heading-Work").is_some());

    // The star makes one a favourite.
    click(cx, "rail-star-Bravo");
    assert!(shell.read_with(cx, |shell, _| {
        shell
            .servers
            .iter()
            .any(|server| server.label.as_ref() == "Bravo" && server.favorite)
    }));

    // A group renamed keeps its servers.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_rail(Change::Rename("Work".into()), window, cx);
            shell.name_group("Office", cx);
        });
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("rail-group-Office").is_some());
    assert!(cx.debug_bounds("rail-group-Work").is_none());

    // The search narrows the widened rail.
    shell.update(cx, |shell, cx| {
        shell
            .arrange
            .search
            .update(cx, |field, _| field.set_text("char"));
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("saved-Charlie").is_some());
    assert!(cx.debug_bounds("saved-Alpha").is_none());
    shell.update(cx, |shell, cx| {
        shell
            .arrange
            .search
            .update(cx, |field, _| field.set_text("nothing like it"));
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("rail-none-match").is_some());
}

/// Drag `from`'s tile and let go over `onto`.
fn drag(cx: &mut VisualTestContext, from: &'static str, onto: &'static str) {
    use gpui::{Modifiers, MouseButton};
    let start = cx.debug_bounds(from).expect("what is dragged").center();
    let end = cx.debug_bounds(onto).expect("where it is dropped").center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    for step in 1..=4 {
        let at = start + (end - start) * (step as f32 / 4.0);
        cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
    }
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn a_server_dragged_onto_a_group_joins_it_and_out_of_it_leaves(cx: &mut TestAppContext) {
    let (shell, engine, cx) = super::tests::shell(cx);
    for server in [saved("Bravo", false), saved("Charlie", false)] {
        engine.save_server(server);
    }
    cx.run_until_parked();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_rail(
                Change::Group(key("Charlie"), Some("Work".into())),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    let group_of = |cx: &mut VisualTestContext, name: &str| {
        shell.read_with(cx, |shell, _| {
            shell.arrange.group_of(&key(name)).map(str::to_owned)
        })
    };

    drag(cx, "saved-Bravo", "rail-group-Work");
    assert_eq!(
        group_of(cx, "Bravo").as_deref(),
        Some("Work"),
        "on the narrow rail too"
    );

    // On the widened rail, dragged out of it onto the place for that.
    click(cx, "rail-widen");
    use gpui::{Modifiers, MouseButton};
    let start = cx.debug_bounds("saved-Bravo").expect("the tile").center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        start + gpui::point(gpui::px(0.0), gpui::px(12.0)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.run_until_parked();
    let out = cx
        .debug_bounds("rail-drop-out")
        .expect("offered while dragging")
        .center();
    cx.simulate_mouse_move(out, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(out, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(group_of(cx, "Bravo"), None);
    assert!(
        cx.debug_bounds("rail-drop-out").is_none(),
        "gone once dropped"
    );
}

#[gpui::test]
fn a_carried_tile_keeps_to_the_rails_column_and_inside_the_rail(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, point, px};
    let (_shell, engine, cx) = super::tests::shell(cx);
    for server in [saved("Bravo", false), saved("Charlie", false)] {
        engine.save_server(server);
    }
    cx.run_until_parked();
    let tile = cx.debug_bounds("saved-Bravo").expect("the tile");
    let rail = cx.debug_bounds("rail").expect("the rail");
    let start = tile.center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    // Picked up: a few pixels, and it is a drag rather than a click.
    let grip = start + point(px(0.0), px(5.0));
    cx.simulate_mouse_move(grip, Some(MouseButton::Left), Modifiers::none());

    // Down and far out to the side: it follows down, not out.
    cx.simulate_mouse_move(
        grip + point(px(300.0), px(30.0)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.run_until_parked();
    let carried = cx.debug_bounds("rail-carried").expect("the tile, lifted");
    assert_eq!(carried.left(), tile.left(), "kept to its column");
    assert_eq!(
        carried.top(),
        tile.top() + px(30.0),
        "followed the pointer down"
    );
    assert_eq!(
        carried.size.width, tile.size.width,
        "the tile itself, not a label"
    );

    // Far above the window: no further up than the rail runs.
    cx.simulate_mouse_move(
        point(start.x - px(200.0), px(-500.0)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.run_until_parked();
    let carried = cx.debug_bounds("rail-carried").expect("still lifted");
    assert_eq!(carried.left(), tile.left());
    assert_eq!(carried.top(), rail.top(), "stopped at the rail's top");
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("rail-carried").is_none(),
        "set down when let go"
    );
}

#[gpui::test]
fn the_others_step_aside_for_a_carried_tile_and_it_lands_where_it_shows(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, point, px};
    let (shell, engine, cx) = super::tests::shell(cx);
    for server in [
        saved("Alpha", false),
        saved("Bravo", false),
        saved("Charlie", false),
    ] {
        engine.save_server(server);
    }
    cx.run_until_parked();
    let alpha = cx.debug_bounds("saved-Alpha").expect("Alpha");
    let bravo = cx.debug_bounds("saved-Bravo").expect("Bravo");
    let charlie = cx.debug_bounds("saved-Charlie").expect("Charlie");
    assert!(alpha.top() < bravo.top() && bravo.top() < charlie.top());

    // Alpha picked up and carried down past Bravo's middle, off the rail's
    // side as it goes.
    let start = alpha.center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        start + point(px(0.0), px(4.0)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.run_until_parked();
    let past_bravo = start + point(px(200.0), bravo.top() - alpha.top() + px(8.0));
    cx.simulate_mouse_move(past_bravo, Some(MouseButton::Left), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        cx.debug_bounds("saved-Bravo").expect("Bravo").top(),
        alpha.top(),
        "Bravo stepped up into Alpha's place"
    );
    assert_eq!(
        cx.debug_bounds("saved-Alpha").expect("Alpha's place").top(),
        bravo.top(),
        "and Alpha's place shows where it would land"
    );
    assert_eq!(
        cx.debug_bounds("saved-Charlie").expect("Charlie").top(),
        charlie.top(),
        "Charlie, past it, stays"
    );

    // Let go off the rail: set down where it showed.
    cx.simulate_mouse_up(past_bravo, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let ours = [key("Alpha"), key("Bravo"), key("Charlie")];
    let order: Vec<String> = shell.read_with(cx, |shell, _| {
        let order = shell.arrange.order.iter();
        order.filter(|kept| ours.contains(kept)).cloned().collect()
    });
    assert_eq!(order, [key("Bravo"), key("Alpha"), key("Charlie")]);
    assert_eq!(
        cx.debug_bounds("saved-Bravo").expect("Bravo").top(),
        alpha.top()
    );
    assert_eq!(
        cx.debug_bounds("saved-Alpha").expect("Alpha").top(),
        bravo.top()
    );
}
