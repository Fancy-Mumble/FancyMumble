//! System notifications.
//!
//! Each goes to the desktop's own: the freedesktop notification service on
//! Linux, by way of `notify-send` so no D-Bus stack is linked for it; the
//! notification centre on macOS. On Windows GPUI posts them itself, under
//! the program's own identity, so that it can take them back: a toast left
//! in the notification centre puts a count on the taskbar button, and that
//! count stayed after the window was opened and the message read.

/// Whether notifications are shown at all: the user's switch on the
/// Notifications page. Read on whichever thread the engine tells from;
/// under test, each test's thread has its own.
#[cfg(not(test))]
static ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[cfg(test)]
thread_local! {
    static ALLOWED_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Show notifications, or none.
pub(crate) fn allow(shown: bool) {
    #[cfg(not(test))]
    ALLOWED.store(shown, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    ALLOWED_HERE.set(shown);
}

/// Whether notifications are shown.
pub(crate) fn allowed() -> bool {
    #[cfg(not(test))]
    return ALLOWED.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    ALLOWED_HERE.get()
}

/// Show a notification titled `title` saying `body`. Best effort: a desktop
/// with no notification service simply shows nothing.
pub(crate) fn show(title: &str, body: &str) {
    if !allowed() {
        return;
    }
    // Not under test: a test run must not put messages on the desktop of
    // whoever is running it. It counts what it would have shown instead.
    if cfg!(test) {
        #[cfg(test)]
        WOULD_SHOW.set(WOULD_SHOW.get() + 1);
        return;
    }
    deliver(title, body);
}

#[cfg(test)]
thread_local! {
    /// How many notifications this thread would have shown.
    static WOULD_SHOW: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many notifications this thread would have shown, under test.
#[cfg(test)]
pub(crate) fn would_show() -> usize {
    WOULD_SHOW.get()
}

/// Hand the notification to the desktop.
#[cfg(target_os = "linux")]
fn deliver(title: &str, body: &str) {
    // Spawned and not waited for: the call can take a moment, and this
    // runs on an engine thread that has messages to deliver. The child
    // is reaped by a short-lived thread so it does not linger as a
    // zombie for the life of the application.
    let spawned = std::process::Command::new("notify-send")
        .args(["--app-name", "Fancy Mumble", "--"])
        .arg(title)
        .arg(body)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = spawned {
        drop(std::thread::spawn(move || {
            let _ = child.wait();
        }));
    }
}

/// The identity Windows files this program's toasts, and groups its
/// taskbar button, under. Not the web client's: the two run side by side.
#[cfg(windows)]
const APP_USER_MODEL_ID: &str = "com.fancymumble.native";

/// Where the engine's threads leave notifications for the application's
/// thread, the only one GPUI posts from. Set by [`install`].
#[cfg(windows)]
static OUTBOX: std::sync::OnceLock<async_channel::Sender<(String, String)>> =
    std::sync::OnceLock::new();

#[cfg(windows)]
thread_local! {
    /// The tags of the toasts posted and not yet taken back.
    static POSTED: std::cell::RefCell<Vec<gpui::SharedString>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The number in the next toast's tag.
    static NEXT_TAG: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Get ready to post notifications: before the window opens, so that it
/// carries the program's identity. A click on a toast brings the window
/// forward. Only Windows needs this.
pub(crate) fn install(cx: &mut gpui::App) {
    #[cfg(windows)]
    {
        let (sender, receiver) = async_channel::unbounded::<(String, String)>();
        if OUTBOX.set(sender).is_err() {
            return;
        }
        cx.set_app_identity(APP_USER_MODEL_ID, "Fancy Mumble");
        cx.on_system_notification_response(|_, cx| {
            if let Some(window) = cx.windows().into_iter().next() {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            }
            clear(cx);
        });
        cx.spawn(async move |cx| {
            while let Ok((title, body)) = receiver.recv().await {
                cx.update(|cx| post(&title, &body, cx));
            }
        })
        .detach();
    }
    #[cfg(not(windows))]
    let _ = cx;
}

/// Take back every toast still in the notification centre, and the count
/// on the taskbar button with them: the user is looking at the window.
pub(crate) fn clear(cx: &mut gpui::App) {
    #[cfg(windows)]
    for tag in POSTED.take() {
        cx.dismiss_system_notification(&tag);
    }
    #[cfg(not(windows))]
    let _ = cx;
}

/// Post one toast, under a tag of its own so that it can be taken back.
#[cfg(windows)]
fn post(title: &str, body: &str, cx: &mut gpui::App) {
    let number = NEXT_TAG.get();
    NEXT_TAG.set(number + 1);
    let tag = gpui::SharedString::from(format!("message-{number}"));
    cx.show_system_notification(gpui::SystemNotification {
        tag: tag.clone(),
        title: title.to_owned().into(),
        body: body.to_owned().into(),
        actions: Vec::new(),
    });
    POSTED.with_borrow_mut(|posted| posted.push(tag));
}

/// Hand the notification to the application's thread, which posts it.
/// Before [`install`] there is nowhere to post it, and it is dropped.
#[cfg(windows)]
fn deliver(title: &str, body: &str) {
    if let Some(outbox) = OUTBOX.get() {
        let _ = outbox.try_send((title.to_owned(), body.to_owned()));
    }
}

/// Hand the notification to the desktop.
#[cfg(target_os = "macos")]
fn deliver(title: &str, body: &str) {
    let (title, body) = (title.to_owned(), body.to_owned());
    // On a thread of its own: the call talks to the system and can take a
    // moment, and this runs on an engine thread with messages to deliver.
    drop(std::thread::spawn(move || {
        let shown = notify_rust::Notification::new()
            .appname("Fancy Mumble")
            .summary(&title)
            .body(&body)
            .show();
        if let Err(error) = shown {
            eprintln!("a notification could not be shown: {error}");
        }
    }));
}

/// No notification service known for this system.
#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn deliver(title: &str, body: &str) {
    let _ = (title, body);
}
