//! A user's sheet, for an administrator, lists each device an account is
//! on at once; for anybody else it is the sheet it always was.

use gpui::TestAppContext;
use mumble_tauri_lib::engine_api::UserStats;

use super::tests::{click, shell};
use crate::engine::EngineEvent;

fn device(session: u32, name: Option<&str>) -> UserStats {
    UserStats {
        session,
        device_name: name.map(str::to_owned),
        online_secs: Some(90),
        ..UserStats::default()
    }
}

#[gpui::test]
fn a_users_sheet_lists_their_devices_only_where_the_server_told_of_them(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = shell(cx);
    click(cx, "people");
    click(cx, "member-info-2");
    let tell = |cx: &mut gpui::VisualTestContext, devices: Vec<UserStats>| {
        shell.update(cx, |shell, cx| {
            let stats = UserStats {
                session: 2,
                devices,
                ..UserStats::default()
            };
            shell.apply(EngineEvent::Stats(Box::new(stats)), cx);
            cx.notify();
        });
        cx.run_until_parked();
    };

    // One device, or an asker who is not an administrator: no section.
    tell(cx, Vec::new());
    shell.read_with(cx, |shell, _| {
        assert!(shell.info.as_ref().expect("the sheet").sheet)
    });
    assert!(cx.debug_bounds("sheet-quality").is_some());
    assert!(cx.debug_bounds("info-devices").is_none());

    // Several: each under its name, with what is known of it.
    tell(cx, vec![device(11, Some("Laptop")), device(12, None)]);
    assert!(cx.debug_bounds("info-devices").is_some());
    assert!(cx.debug_bounds("info-device-11").is_some());
    assert!(cx.debug_bounds("info-device-12").is_some());

    // Figures about somebody else leave the open sheet alone.
    shell.update(cx, |shell, cx| {
        let other = UserStats {
            session: 5,
            ..UserStats::default()
        };
        shell.apply(EngineEvent::Stats(Box::new(other)), cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("info-device-11").is_some());
}
