//! The Server health page: offered to who may write the root's rules, read
//! on opening and every few seconds after while it is open, a failed read
//! said over the last good picture, and a service in trouble put first.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::admin_pages::{AdminPage, HEALTH_ASK_EVERY};
use super::tests::{click, shell};
use crate::demo::DemoEngine;
use crate::engine::HealthState;
use crate::rights::{Right, Rights};

fn health_page(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    std::sync::Arc<DemoEngine>,
    &mut VisualTestContext,
) {
    let (shell, engine, cx) = shell(cx);
    cx.simulate_keystrokes("ctrl-,");
    // The entry is the column's last, below the foot of the test's window,
    // so the page is opened as the entry opens it rather than by a click.
    assert!(
        cx.debug_bounds("admin-serverHealth").is_some(),
        "the entry is listed"
    );
    shell.update(cx, |shell, cx| shell.open_admin_page(AdminPage::Health, cx));
    cx.run_until_parked();
    (shell, engine, cx)
}

fn asks(engine: &DemoEngine) -> u32 {
    engine.admin_desk(|desk| desk.health.asks)
}

#[gpui::test]
fn the_page_reads_the_server_on_opening(cx: &mut TestAppContext) {
    let (shell, engine, cx) = health_page(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.admin_page()),
        Some(AdminPage::Health)
    );
    assert_eq!(asks(&engine), 1);
    assert!(cx.debug_bounds("health-state").is_some());
    assert!(cx.debug_bounds("health-live").is_some());
    assert!(cx.debug_bounds("health-chart").is_some());
    assert!(cx.debug_bounds("health-service-text").is_some());
    assert!(cx.debug_bounds("health-disabled").is_some());
    shell.read_with(cx, |shell, _| {
        let page = shell.health_page().expect("the page");
        let health = page.health.as_ref().expect("read");
        assert_eq!(health.state, HealthState::Ready);
        assert!(page.read_at_ms.is_some());
        assert!(!page.asking);
    });
}

#[gpui::test]
fn it_asks_again_while_open_and_stops_once_closed(cx: &mut TestAppContext) {
    let (_shell, engine, cx) = health_page(cx);
    cx.executor().advance_clock(HEALTH_ASK_EVERY);
    cx.run_until_parked();
    assert_eq!(asks(&engine), 2);
    cx.executor().advance_clock(HEALTH_ASK_EVERY);
    cx.run_until_parked();
    assert_eq!(asks(&engine), 3);
    click(cx, "admin-users");
    cx.executor().advance_clock(HEALTH_ASK_EVERY * 4);
    cx.run_until_parked();
    assert_eq!(asks(&engine), 3, "not once the page is gone");
}

#[gpui::test]
fn a_failed_read_is_said_over_the_last_good_picture(cx: &mut TestAppContext) {
    let (shell, engine, cx) = health_page(cx);
    engine.admin_desk(|desk| {
        desk.health.refuse_next = Some("could not reach https://op.example/v1/health".to_owned());
    });
    cx.executor().advance_clock(HEALTH_ASK_EVERY);
    cx.run_until_parked();
    assert!(cx.debug_bounds("health-error").is_some());
    assert!(
        cx.debug_bounds("health-service-text").is_some(),
        "the last picture stays"
    );
    shell.read_with(cx, |shell, _| {
        assert!(shell.health_page().expect("page").health.is_some());
    });
    cx.executor().advance_clock(HEALTH_ASK_EVERY);
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("health-error").is_none(),
        "a good read clears it"
    );
}

#[gpui::test]
fn a_service_that_does_not_answer_is_said_and_the_process_is_not_live(cx: &mut TestAppContext) {
    let (shell, engine, cx) = health_page(cx);
    engine.admin_desk(|desk| desk.health.down = Some("text"));
    click(cx, "health-refresh");
    cx.run_until_parked();
    shell.read_with(cx, |shell, _| {
        let health = shell
            .health_page()
            .and_then(|page| page.health.as_ref())
            .expect("read");
        assert_eq!(health.state, HealthState::Unreachable);
        assert_eq!(health.live, Some(false));
        assert_eq!(health.stale.len(), 1);
    });
    let text = cx.debug_bounds("health-service-text").expect("listed");
    let audit = cx.debug_bounds("health-service-audit").expect("listed");
    assert!(
        text.origin.y < audit.origin.y,
        "the service in trouble is listed first"
    );
}

#[gpui::test]
fn the_page_is_offered_only_to_who_may_write_the_roots_rules(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine.alter_channel(0, |channel| {
        channel.rights = Rights::only(&[Right::REGISTER, Right::BAN]);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-,");
    assert!(cx.debug_bounds("admin-serverHealth").is_none());
    shell.update(cx, |shell, cx| shell.open_admin_page(AdminPage::Health, cx));
    assert_ne!(
        shell.read_with(cx, |shell, _| shell.admin_page()),
        Some(AdminPage::Health)
    );
}

#[gpui::test]
fn a_value_says_what_it_means_when_the_pointer_rests_on_it(cx: &mut TestAppContext) {
    let (_shell, _engine, cx) = health_page(cx);
    for value in [
        "health-tile-slowest",
        "health-load-gateway",
        "health-bar-89",
    ] {
        let at = cx.debug_bounds(value).expect("shown").center();
        cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("health-tip").is_some(),
            "{value} has a tooltip"
        );
        // Each line below the one before it. The test platform does not wrap
        // words as a real window does, so the overlap a wrapped line once
        // caused shows only in a real window; this keeps the order honest.
        let mut above: Option<gpui::Bounds<gpui::Pixels>> = None;
        for at in 0.. {
            let Some(line) =
                cx.debug_bounds(Box::leak(format!("health-tip-line-{at}").into_boxed_str()))
            else {
                break;
            };
            if let Some(above) = above {
                assert!(
                    line.origin.y >= above.origin.y + above.size.height,
                    "{value}: line {at} overlaps the one above"
                );
            }
            above = Some(line);
        }
        cx.simulate_mouse_move(
            gpui::point(gpui::px(1.0), gpui::px(1.0)),
            None,
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
    }
}

#[gpui::test]
fn the_services_are_put_in_order_by_a_column_head(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = health_page(cx);
    let first = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let page = shell.health_page().expect("page");
            let health = page.health.as_ref().expect("read");
            health.services[page.order[0]].service.clone()
        })
    };
    click(cx, "health-services-sort-1");
    assert_eq!(first(&shell, cx), "audit", "by name, A to Z");
    click(cx, "health-services-sort-1");
    assert_eq!(first(&shell, cx), "voice", "and Z to A");
}
