//! The File server page, as the web UI's `FileServerAdmin`: the store's
//! files, live documents and calendars, ordered and searched, removed one
//! by one or as a selection across both, and the file server's health.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::Shell;
use super::admin_pages::AdminPage;
use super::tests::{click, shell};
use crate::demo::DemoEngine;
use crate::engine::FileTask;
use crate::rights::{Right, Rights};

/// The settings, on the File server page.
fn files_page(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    std::sync::Arc<DemoEngine>,
    &mut VisualTestContext,
) {
    let (shell, engine, cx) = shell(cx);
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-fileServer");
    (shell, engine, cx)
}

/// The names of the files shown, in order.
fn names(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    shell.read_with(cx, |shell, _| {
        let page = shell.files_page().expect("the File server page");
        page.shown_files
            .iter()
            .map(|&at| page.files[at].filename.clone())
            .collect()
    })
}

fn asked(engine: &DemoEngine) -> Vec<FileTask> {
    engine.admin_desk(|desk| desk.store.asked.clone())
}

fn leak(selector: String) -> &'static str {
    Box::leak(selector.into_boxed_str())
}

#[gpui::test]
fn the_store_is_listed_newest_first_with_its_numbers_and_health(cx: &mut TestAppContext) {
    let (shell, engine, cx) = files_page(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.admin_page()),
        Some(AdminPage::FileServer)
    );
    assert_eq!(
        names(&shell, cx),
        ["notes.txt", "minutes.pdf", "harbour.png", "backup.zip"]
    );
    let tasks = asked(&engine);
    assert!(tasks.contains(&FileTask::List) && tasks.contains(&FileTask::Health));
    // A picture is fetched for the one image anybody may see; the one shared
    // with a password is encrypted, and nothing else is a picture.
    let pictures: Vec<_> = tasks
        .iter()
        .filter_map(|task| match task {
            FileTask::Bytes { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(pictures, ["f1"]);
    shell.read_with(cx, |shell, _| {
        let page = shell.files_page().expect("page");
        assert_eq!(page.documents.len(), 2);
        assert_eq!(page.calendars.len(), 1);
        assert!(page.health.as_ref().is_some_and(|health| health.ok));
        let (used, _, capacity, percent) = page.usage();
        assert_eq!(capacity, 1_073_741_824);
        assert_eq!(used, 2_400_000 + 380_000 + 52_000_000 + 1_200);
        assert_eq!(percent, 5);
    });
    for tagged in [
        "files-health",
        "files-usage",
        "files-charts",
        "files",
        "files-documents",
    ] {
        assert!(cx.debug_bounds(tagged).is_some(), "{tagged}");
    }
}

#[gpui::test]
fn a_column_puts_the_files_in_order_and_again_the_other_way(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = files_page(cx);
    click(cx, "files-sort-2");
    assert_eq!(
        names(&shell, cx),
        ["backup.zip", "harbour.png", "minutes.pdf", "notes.txt"],
        "a name runs A to Z first"
    );
    click(cx, "files-sort-2");
    assert_eq!(
        names(&shell, cx),
        ["notes.txt", "minutes.pdf", "harbour.png", "backup.zip"]
    );
    click(cx, "files-sort-4");
    assert_eq!(
        names(&shell, cx),
        ["backup.zip", "harbour.png", "minutes.pdf", "notes.txt"],
        "a size runs largest first"
    );
    click(cx, "files-sort-9");
    assert_eq!(
        names(&shell, cx)[0],
        "minutes.pdf",
        "the only one that expires comes before those that never do"
    );
}

#[gpui::test]
fn the_search_reaches_both_lists(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = files_page(cx);
    click(cx, "input-Search files & documents…");
    cx.simulate_keystrokes("r o a d");
    assert!(names(&shell, cx).is_empty());
    shell.read_with(cx, |shell, _| {
        let page = shell.files_page().expect("page");
        assert_eq!(page.shown_documents.len(), 1);
        assert_eq!(page.documents[page.shown_documents[0]].name, "roadmap.md");
    });
    assert!(cx.debug_bounds("files-empty").is_some());
    // The owner is searched too, as the roster names them.
    shell.update(cx, |shell, cx| {
        if let Some(page) = shell.files_page_mut() {
            page.query = "grace".to_owned();
        }
        shell.refigure_files(cx);
    });
    assert_eq!(names(&shell, cx), ["minutes.pdf"]);
}

#[gpui::test]
fn a_file_is_removed_once_asked_and_the_numbers_follow(cx: &mut TestAppContext) {
    let (shell, engine, cx) = files_page(cx);
    let lists = || FileTask::List;
    let listed_before = asked(&engine)
        .iter()
        .filter(|task| **task == lists())
        .count();
    click(cx, "file-delete-f2");
    assert!(cx.debug_bounds("files-confirm").is_some(), "asked first");
    click(cx, "files-confirm-cancel");
    assert!(cx.debug_bounds("files-confirm").is_none());
    click(cx, "file-delete-f2");
    click(cx, "files-confirm-delete");
    assert!(asked(&engine).contains(&FileTask::Forget {
        files: vec!["f2".to_owned()],
        documents: Vec::new(),
    }));
    assert_eq!(
        names(&shell, cx),
        ["notes.txt", "harbour.png", "backup.zip"]
    );
    shell.read_with(cx, |shell, _| {
        let stats = shell.files_page().expect("page").stats.expect("numbers");
        assert_eq!(stats.file_count, 3);
        assert_eq!(stats.total_bytes_used, 2_400_000 + 52_000_000 + 1_200);
    });
    assert_eq!(
        asked(&engine)
            .iter()
            .filter(|task| **task == lists())
            .count(),
        listed_before,
        "taken off here, not listed again"
    );
}

#[gpui::test]
fn a_refused_removal_is_said_and_the_list_read_again(cx: &mut TestAppContext) {
    let (shell, engine, cx) = files_page(cx);
    engine.admin_desk(|desk| {
        desk.store
            .refuse
            .push(("f3".to_owned(), "admin delete failed: 403".to_owned()));
    });
    click(cx, "file-delete-f3");
    click(cx, "files-confirm-delete");
    assert!(cx.debug_bounds("files-failed").is_some());
    assert_eq!(asked(&engine).last(), Some(&FileTask::List));
    click(cx, "files-failed-close");
    assert!(cx.debug_bounds("files-failed").is_none());
    assert_eq!(names(&shell, cx).len(), 4);
}

#[gpui::test]
fn a_selection_across_files_and_documents_is_removed_together(cx: &mut TestAppContext) {
    let (shell, engine, cx) = files_page(cx);
    assert!(cx.debug_bounds("files-delete-selected").is_none());
    click(cx, "file-select-f1");
    // The documents' table is further down the page than the test's window
    // reaches: its tick box is ticked as a click on it does.
    assert!(
        cx.debug_bounds(leak("doc-select-roadmap.md".to_owned()))
            .is_some()
    );
    shell.update(cx, |shell, cx| {
        if let Some(page) = shell.files_page_mut() {
            page.toggle("doc:roadmap.md".to_owned());
        }
        cx.notify();
    });
    click(cx, "files-delete-selected");
    click(cx, "files-confirm-delete");
    assert!(asked(&engine).contains(&FileTask::Forget {
        files: vec!["f1".to_owned()],
        documents: vec!["roadmap.md".to_owned()],
    }));
    assert_eq!(asked(&engine).last(), Some(&FileTask::List), "read again");
    shell.read_with(cx, |shell, _| {
        let page = shell.files_page().expect("page");
        assert!(page.selected.is_empty());
        assert_eq!(page.documents.len(), 1);
    });
    assert_eq!(names(&shell, cx).len(), 3);
}

#[gpui::test]
fn select_all_takes_only_what_the_search_leaves(cx: &mut TestAppContext) {
    let (shell, _engine, cx) = files_page(cx);
    click(cx, "input-Search files & documents…");
    cx.simulate_keystrokes("p n g");
    click(cx, "files-select-all");
    shell.read_with(cx, |shell, _| {
        let page = shell.files_page().expect("page");
        assert_eq!(
            page.selected.iter().cloned().collect::<Vec<_>>(),
            ["file:f1"]
        );
    });
    click(cx, "files-select-all");
    shell.read_with(cx, |shell, _| {
        assert!(shell.files_page().expect("page").selected.is_empty());
    });
}

#[gpui::test]
fn the_health_is_asked_again_every_twenty_seconds_while_the_page_is_open(cx: &mut TestAppContext) {
    let (shell, engine, cx) = files_page(cx);
    let healths = |engine: &DemoEngine| {
        asked(engine)
            .iter()
            .filter(|task| **task == FileTask::Health)
            .count()
    };
    assert_eq!(healths(&engine), 1);
    engine.admin_desk(|desk| desk.store.healthy = false);
    cx.executor()
        .advance_clock(super::admin_pages::FILES_HEALTH_EVERY);
    cx.run_until_parked();
    assert_eq!(healths(&engine), 2);
    shell.read_with(cx, |shell, _| {
        let health = shell
            .files_page()
            .expect("page")
            .health
            .clone()
            .expect("asked");
        assert!(!health.ok);
        assert!(health.error.is_some());
    });
    click(cx, "admin-users");
    cx.executor()
        .advance_clock(super::admin_pages::FILES_HEALTH_EVERY * 3);
    cx.run_until_parked();
    assert_eq!(healths(&engine), 2, "not once the page is gone");
}

#[gpui::test]
fn a_listing_that_fails_is_said(cx: &mut TestAppContext) {
    let (shell, engine, cx) = shell(cx);
    engine.admin_desk(|desk| desk.store.broken = Some("admin list failed: 401".to_owned()));
    cx.simulate_keystrokes("ctrl-,");
    click(cx, "admin-fileServer");
    assert!(cx.debug_bounds("files-error").is_some());
    shell.read_with(cx, |shell, _| {
        let page = shell.files_page().expect("page");
        assert!(page.files.is_empty());
        assert!(!page.loading);
    });
}

#[gpui::test]
fn a_text_file_is_previewed_as_its_words(cx: &mut TestAppContext) {
    let (shell, engine, cx) = files_page(cx);
    engine.admin_desk(|desk| {
        desk.store
            .bytes
            .push(("f4".to_owned(), b"remember the milk".to_vec()));
    });
    click(cx, "file-preview-f4");
    assert!(cx.debug_bounds("file-preview").is_some());
    assert!(cx.debug_bounds("file-preview-text").is_some());
    shell.read_with(cx, |shell, _| {
        let page = shell.files_page().expect("page");
        assert!(matches!(
            page.bytes.get("f4"),
            Some(super::admin_pages::FilesGot::Text(text)) if text.as_ref() == "remember the milk"
        ));
    });
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("file-preview").is_none());
    // One shared with a password has nothing to preview.
    assert!(cx.debug_bounds("file-preview-f3").is_none());
}

#[gpui::test]
fn the_page_is_offered_only_with_a_file_store_and_the_right_to_write_the_root(
    cx: &mut TestAppContext,
) {
    let (shell, engine, cx) = shell(cx);
    engine.admin_desk(|desk| desk.store.kind = None);
    cx.simulate_keystrokes("ctrl-,");
    cx.run_until_parked();
    assert!(cx.debug_bounds("admin-fileServer").is_none(), "no store");
    engine.admin_desk(|desk| desk.store.kind = Some(crate::engine::FileStore::Canon));
    engine.alter_channel(0, |channel| {
        channel.rights = Rights::only(&[Right::REGISTER, Right::BAN]);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("admin-fileServer").is_none(), "no right");
    shell.update(cx, |shell, cx| {
        shell.open_admin_page(AdminPage::FileServer, cx)
    });
    shell.read_with(cx, |shell, _| assert_eq!(shell.admin_page(), None));
}
