//! A channel's sheet: what it shows, who it counts, how it is changed and
//! how its key is taken over, driven against a window in memory.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::tests::{click, shell};
use crate::engine::{Action, KeyHolder, Subject};

/// `selector`, for a check made of a string built at run time.
fn at(selector: String) -> &'static str {
    Box::leak(selector.into_boxed_str())
}

/// Open the lounge's sheet, as its menu's entry does.
fn open_lounge(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| shell.show_about(Subject::Channel(1), cx));
    cx.run_until_parked();
}

#[gpui::test]
fn a_channels_sheet_draws_its_look_and_who_is_in_it(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = shell(cx);
    open_lounge(&shell, cx);
    assert!(cx.debug_bounds("channel-sheet").is_some());
    assert!(cx.debug_bounds("channel-sheet-members").is_some());
    let inside: Vec<_> = shell.read_with(cx, |shell, _| {
        shell.occupants(1).map(|user| user.session).collect()
    });
    for session in inside {
        assert!(
            cx.debug_bounds(at(format!("channel-sheet-member-{session}")))
                .is_some(),
            "everybody in it is listed"
        );
    }
    click(cx, "info-close");
    shell.read_with(cx, |shell, _| assert!(shell.info.is_none()));
}

#[test]
fn a_channels_look_is_read_from_the_head_of_its_description() {
    use super::channel_sheet::Look;
    let png = "data:image/png;base64,iVBORw0KGgo=";
    let look = Look::of(&format!(
        r##"<!--FANCYCHAN:{{"v":1,"icon":"{png}","banner":{{"color":"#336699"}}}}-->
<p>Hi</p>"##
    ));
    assert!(look.icon.is_some() && look.banner.is_none());
    assert!(look.banner_color.is_some());
    // Another client's text, a marker that is not ours, and a picture that
    // would have to be fetched: none of them is a look.
    assert!(Look::of("<p>Plain</p>").icon.is_none());
    assert!(
        Look::of("<!--FANCYCHAN:{not json}-->")
            .banner_color
            .is_none()
    );
    let remote = Look::of(r#"<!--FANCYCHAN:{"icon":"https://example.com/a.png"}-->"#);
    assert!(remote.icon.is_none());
}

#[gpui::test]
fn key_holders_are_marked_and_the_key_is_taken_over_the_way_chosen(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    open_lounge(&shell, cx);
    let here: Vec<_> = shell.read_with(cx, |shell, _| {
        shell.occupants(1).map(|user| user.session).collect()
    });
    let holder = here[0];
    engine.hold_key(
        1,
        vec![
            KeyHolder {
                hash: format!("h{holder}").into(),
                name: "Here".into(),
                online: true,
            },
            KeyHolder {
                hash: "far".into(),
                name: "Far away".into(),
                online: false,
            },
        ],
    );
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("channel-sheet-key").is_some(),
        "the holder here is marked"
    );
    assert!(
        cx.debug_bounds("channel-sheet-holder-far").is_some(),
        "a holder elsewhere is listed with them"
    );
    if here.len() > 1 {
        assert!(
            cx.debug_bounds("channel-sheet-legacy").is_some(),
            "somebody here without the key cannot read what is kept"
        );
    }
    click(cx, "channel-takeover");
    click(cx, "channel-takeover-key");
    click(cx, "channel-takeover-confirm");
    assert!(engine.actions().contains(&Action::TakeKeyOver {
        channel: 1,
        wipe: false
    }));
    assert!(
        cx.debug_bounds("channel-takeover-confirm").is_none(),
        "asked once"
    );
}

#[gpui::test]
fn the_sheet_changes_the_channels_name_and_writes_its_description_as_it_reads(
    cx: &mut TestAppContext,
) {
    let (shell, engine, cx) = shell(cx);
    open_lounge(&shell, cx);
    click(cx, "channel-sheet-edit");
    assert!(cx.debug_bounds("channel-edit").is_some());
    assert!(
        cx.debug_bounds("channel-sheet-edit").is_none(),
        "editing already"
    );
    // The name, from what it was.
    click(cx, "input-Name");
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("Den");
    // The description: bold from the key, then a colour from the strip.
    click(cx, "input-Channel description...");
    cx.simulate_keystrokes("ctrl-a backspace ctrl-b");
    cx.simulate_input("hi");
    click(cx, "channel-edit-text-colour");
    click(cx, "channel-edit-text-swatch-3");
    cx.simulate_input("!");
    click(cx, "channel-edit-save");
    let changed = engine
        .actions()
        .into_iter()
        .find_map(|action| match action {
            Action::ChangeChannel {
                channel: 1,
                name,
                html,
            } => Some((name, html)),
            _ => None,
        });
    assert_eq!(
        changed,
        Some((
            Some("Den".to_owned()),
            Some(
                "<p><strong>hi</strong><span style=\"color: #ff4d4d\"><strong>!</strong></span></p>"
                    .to_owned()
            )
        ))
    );
    assert!(
        cx.debug_bounds("channel-edit").is_none(),
        "the sheet turns back"
    );
}

#[gpui::test]
fn nothing_changed_is_nothing_sent(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    open_lounge(&shell, cx);
    click(cx, "channel-sheet-edit");
    click(cx, "channel-edit-save");
    assert!(
        !engine
            .actions()
            .iter()
            .any(|action| matches!(action, Action::ChangeChannel { .. })),
        "a description read and written again is the same description"
    );
}

#[gpui::test]
fn developer_mode_shows_what_was_granted_and_what_is_put_away(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = shell(cx);
    open_lounge(&shell, cx);
    assert!(cx.debug_bounds("channel-sheet-permissions").is_none());
    shell.update(cx, |shell, cx| {
        shell.panels.settings.user_mode = crate::store::UserMode::Developer;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("channel-sheet-permissions").is_some());
    assert!(cx.debug_bounds("channel-sheet-offload").is_some());
    // The demo's user may do everything: Write is granted.
    assert!(cx.debug_bounds("permission-1-true").is_some());
}

#[test]
fn a_cropped_picture_is_made_at_its_size_and_under_its_weight() {
    let picture = image::RgbImage::from_fn(400, 200, |x, y| {
        let byte = |value: u32| u8::try_from(value % 256).unwrap_or(0);
        image::Rgb([byte(x), byte(y), byte(x + y)])
    });
    let mut png = Vec::new();
    image::DynamicImage::ImageRgb8(picture)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a picture");
    let (upright, size) = crate::picture::upright(&png).expect("read");
    assert_eq!(size, (400, 200));
    let made = crate::picture::cropped(&upright, [100.0, 0.0, 200.0, 200.0], (128, 128), 32_000)
        .expect("cropped");
    assert!(made.len() <= 32_000);
    assert_eq!(crate::picture::dimensions(&made), Some((128, 128)));
}
