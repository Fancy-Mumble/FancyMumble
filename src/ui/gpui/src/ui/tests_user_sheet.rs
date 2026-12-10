//! The sheet of what the server knows of somebody: what everybody is shown,
//! what only an administrator is, and that it keeps measuring while open.

use std::time::Duration;

use gpui::TestAppContext;
use mumble_tauri_lib::engine_api::UserStats;

use super::Shell;
use super::tests::{click, shell};
use crate::engine::{Ban, EngineEvent, Subject};
use crate::rights::{Right, Rights};

/// Open the sheet on the demo's user 2, from the member list's (i).
fn open_sheet(cx: &mut gpui::VisualTestContext) {
    click(cx, "people");
    click(cx, "member-info-2");
    cx.run_until_parked();
}

fn readings(shell: &gpui::Entity<Shell>, cx: &mut gpui::VisualTestContext) -> usize {
    shell.read_with(cx, |shell, _| {
        shell
            .info
            .as_ref()
            .map_or(0, |info| info.live.samples.len())
    })
}

#[gpui::test]
fn the_sheet_charts_the_connection_and_asks_again_each_second(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = shell(cx);
    open_sheet(cx);
    // Asked for once on opening: who they are, their client, how it goes.
    for part in [
        "profile-head",
        "sheet-session",
        "sheet-client",
        "sheet-quality",
    ] {
        assert!(cx.debug_bounds(part).is_some(), "{part} is drawn");
    }
    assert!(cx.debug_bounds("sheet-round-trips").is_some());
    assert_eq!(readings(&shell, cx), 1);

    // And again while it stays open.
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert_eq!(readings(&shell, cx), 4);

    // Figures about somebody else leave it alone.
    shell.update(cx, |shell, cx| {
        let other = UserStats {
            session: 5,
            ..UserStats::default()
        };
        shell.apply(EngineEvent::Stats(Box::new(other)), cx);
    });
    assert_eq!(readings(&shell, cx), 4);

    // Put away, it stops asking.
    click(cx, "info-close");
    shell.read_with(cx, |shell, _| assert!(shell.info.is_none()));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| assert!(shell.info.is_none()));
}

#[gpui::test]
fn an_administrator_sees_more_and_can_read_it_as_a_member_does(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = shell(cx);
    open_sheet(cx);
    // The demo's user may do everything: where they connect from, and what
    // may be done about them.
    for part in [
        "sheet-view-as",
        "sheet-network",
        "sheet-moderation",
        "sheet-kick",
    ] {
        assert!(cx.debug_bounds(part).is_some(), "{part} is drawn");
    }

    // Pressed, the badge shows the sheet a member is given.
    click(cx, "sheet-view-as");
    shell.read_with(cx, |shell, _| {
        assert!(shell.info.as_ref().expect("the sheet").live.as_member);
    });
    assert!(cx.debug_bounds("sheet-network").is_none(), "no address");
    assert!(
        cx.debug_bounds("sheet-moderation").is_none(),
        "nothing to do"
    );
    assert!(
        cx.debug_bounds("sheet-quality").is_some(),
        "what everybody gets"
    );

    // And pressed again, the administrator's.
    click(cx, "sheet-view-as");
    assert!(cx.debug_bounds("sheet-network").is_some());
}

#[gpui::test]
fn a_member_gets_no_badge_and_no_rows_kept_for_administrators(cx: &mut TestAppContext) {
    let (_shell, engine, cx) = shell(cx);
    engine.alter_channel(0, |root| {
        root.rights = Rights::only(&[Right::SELF_REGISTER])
    });
    engine.alter_channel(1, |channel| channel.rights = Rights::only(&[]));
    cx.run_until_parked();
    open_sheet(cx);
    assert!(cx.debug_bounds("sheet-quality").is_some());
    assert!(cx.debug_bounds("sheet-view-as").is_none());
    assert!(cx.debug_bounds("sheet-moderation").is_none());
}

#[gpui::test]
fn a_question_asked_from_the_sheet_is_answered_over_it(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = shell(cx);
    open_sheet(cx);
    click(cx, "sheet-kick");
    // The sheet steps aside for the question, and comes back after.
    shell.read_with(cx, |shell, _| {
        assert!(shell.prompt.is_some());
        assert!(shell.info.is_some(), "still open behind it");
    });
    assert!(cx.debug_bounds("user-sheet").is_none());
    click(cx, "prompt-cancel");
    assert!(cx.debug_bounds("user-sheet").is_some());
}

#[gpui::test]
fn the_bans_on_record_are_kept_for_the_sheet(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = shell(cx);
    open_sheet(cx);
    let ban = Ban {
        address: "192.0.2.12".into(),
        mask: 32,
        name: "Otto".into(),
        hash: "".into(),
        reason: "".into(),
        start: "2026-01-02T10:00:00".into(),
        duration_secs: 0,
    };
    shell.update(cx, |shell, cx| {
        shell.apply(EngineEvent::Bans(vec![ban.clone()]), cx);
    });
    shell.read_with(cx, |shell, _| {
        let info = shell.info.as_ref().expect("the sheet");
        assert_eq!(info.live.bans.as_deref(), Some(&[ban][..]));
        assert_eq!(info.subject, Subject::User(2));
    });
    assert!(cx.debug_bounds("sheet-moderation").is_some());
}
