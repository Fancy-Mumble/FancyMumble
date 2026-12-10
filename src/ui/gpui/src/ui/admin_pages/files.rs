//! The File server page's state: what the server's file store holds, the
//! order and the search it is shown in, what is selected across the files
//! and the live documents, and whether the file server answers. The web
//! UI's `FileServerAdmin`.
//!
//! The file store and the live-document store are two stores on the same
//! server: the page lists them apart but selects across both, as an
//! administrator clearing out somebody's data does not care which store a
//! thing is in. Health is asked apart from the listing, as "the file server
//! is down" and "the list request is hung" look the same from the table.

use std::collections::{BTreeSet, HashMap};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext as _, Context, Entity, SharedString, Subscription};

use super::super::Shell;
use super::super::kit::table::{Direction, Widths};
use super::super::text_input::{InputEvent, TextInput};
use crate::engine::{
    FileNews, FileStore, FileTask, StorageStats, StoredCalendar, StoredDocument, StoredFile,
};
use crate::words::t;

/// How often the file server's health is asked again.
pub(in crate::ui) const HEALTH_EVERY: Duration = Duration::from_secs(20);

/// The most of a file a thumbnail is fetched for, and the most of one a
/// preview is: the web UI's `THUMB_MAX_BYTES` and `PREVIEW_MAX_BYTES`.
const THUMB_MOST: u64 = 8 * 1024 * 1024;
const PREVIEW_MOST: u64 = 32 * 1024 * 1024;

/// A file's broad kind: its icon, its word, its bar of the chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Category {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Other,
}

impl Category {
    pub(in crate::ui) const ALL: [Self; 6] = [
        Self::Image,
        Self::Video,
        Self::Audio,
        Self::Document,
        Self::Archive,
        Self::Other,
    ];

    /// The kind `mime` says, as the web UI's `categorize`.
    pub(in crate::ui) fn of(mime: &str) -> Self {
        const DOCUMENTS: [&str; 7] = [
            "application/pdf",
            "application/json",
            "application/xml",
            "application/msword",
            "application/vnd.ms-excel",
            "application/vnd.ms-powerpoint",
            "application/rtf",
        ];
        const ARCHIVES: [&str; 6] = [
            "application/zip",
            "application/x-tar",
            "application/gzip",
            "application/x-7z-compressed",
            "application/x-rar-compressed",
            "application/vnd.rar",
        ];
        let lower = mime.to_lowercase();
        let bare = lower.split(';').next().unwrap_or_default().trim();
        if bare.starts_with("image/") {
            Self::Image
        } else if bare.starts_with("video/") {
            Self::Video
        } else if bare.starts_with("audio/") {
            Self::Audio
        } else if bare.starts_with("text/")
            || bare.contains("officedocument")
            || DOCUMENTS.contains(&bare)
        {
            Self::Document
        } else if ARCHIVES.contains(&bare) {
            Self::Archive
        } else {
            Self::Other
        }
    }

    /// What the page calls it.
    pub(in crate::ui) fn name(self) -> SharedString {
        match self {
            Self::Image => t!("Images"),
            Self::Video => t!("Videos"),
            Self::Audio => t!("Audio"),
            Self::Document => t!("Documents"),
            Self::Archive => t!("Archives"),
            Self::Other => t!("Other"),
        }
    }

    /// Its icon, as the web UI's `CategoryIcon`.
    pub(in crate::ui) fn glyph(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "play",
            Self::Audio => "volume-2",
            Self::Document => "file-text",
            Self::Archive => "folder",
            Self::Other => "file",
        }
    }
}

/// Whether a file of `mime` can be shown in the preview, as the web UI's
/// `isPreviewable`: an SVG never is, the server never serves one inline.
pub(in crate::ui) fn previewable(mime: &str) -> bool {
    let lower = mime.to_lowercase();
    if lower == "image/svg+xml" {
        return false;
    }
    matches!(
        Category::of(mime),
        Category::Image | Category::Video | Category::Audio
    ) || lower == "application/pdf"
        || lower.starts_with("text/")
        || lower == "application/json"
        || lower == "application/xml"
}

/// Whether a file of `mime` is read as words in its preview.
fn textual(mime: &str) -> bool {
    let lower = mime.to_lowercase();
    lower.starts_with("text/") || lower == "application/json" || lower == "application/xml"
}

/// Whether `query`'s letters come in `text` in order, any case: the web
/// UI's `fuzzyMatch`.
pub(in crate::ui) fn fuzzy(query: &str, text: &str) -> bool {
    let mut wanted = query.chars().flat_map(char::to_lowercase).peekable();
    for letter in text.chars().flat_map(char::to_lowercase) {
        if wanted.peek() == Some(&letter) {
            let _ = wanted.next();
        }
    }
    wanted.peek().is_none()
}

/// What the files can be put in order by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum SortKey {
    Name,
    Type,
    Size,
    Access,
    Channel,
    Owner,
    Uploaded,
    Expires,
}

impl SortKey {
    /// The way a column runs when it is first chosen: words A to Z and the
    /// soonest expiry first, numbers and times largest first.
    fn first_way(self) -> Direction {
        match self {
            Self::Name | Self::Type | Self::Owner | Self::Expires => Direction::Up,
            _ => Direction::Down,
        }
    }
}

/// Whether the file server answered its health probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ui) struct Health {
    pub ok: bool,
    pub millis: u64,
    pub error: Option<String>,
}

/// What a removal asks about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ui) enum Ask {
    File {
        id: String,
        name: String,
    },
    Document {
        name: String,
    },
    Selected {
        files: Vec<String>,
        documents: Vec<String>,
    },
}

/// A file's bytes, as far as they have come.
#[derive(Clone)]
pub(in crate::ui) enum Got {
    Waiting,
    Picture(Arc<gpui::Image>),
    Text(SharedString),
    Failed(SharedString),
}

/// The page's state.
pub(in crate::ui) struct FileServer {
    pub files: Vec<StoredFile>,
    pub documents: Vec<StoredDocument>,
    pub calendars: Vec<StoredCalendar>,
    pub stats: Option<StorageStats>,
    pub loading: bool,
    pub error: Option<SharedString>,
    pub search: Entity<TextInput>,
    _watch: Subscription,
    pub query: String,
    pub sort: (SortKey, Direction),
    /// The files and documents shown, as indexes, in their order.
    pub shown_files: Vec<usize>,
    pub shown_documents: Vec<usize>,
    /// `file:<id>` and `doc:<name>`.
    pub selected: BTreeSet<String>,
    /// The key of the row a single removal waits on.
    pub deleting: Option<String>,
    /// Whether the selection is being removed.
    pub bulk_deleting: bool,
    pub health: Option<Health>,
    pub checking: bool,
    /// The removal being asked about.
    pub asking: Option<Ask>,
    /// Why a removal failed, while that is said.
    pub failed: Option<SharedString>,
    /// The file whose preview is open.
    pub preview: Option<String>,
    pub bytes: HashMap<String, Got>,
    pub widths: [Widths; 3],
    /// Held while the page is open: the health probe's loop stops when it
    /// is gone.
    _alive: Rc<()>,
}

/// The selection key of a file, and of a document.
pub(in crate::ui) fn file_key(id: &str) -> String {
    format!("file:{id}")
}
pub(in crate::ui) fn document_key(name: &str) -> String {
    format!("doc:{name}")
}

impl FileServer {
    /// The keys of everything the search leaves showing, files first.
    pub(in crate::ui) fn visible_keys(&self) -> Vec<String> {
        self.shown_files
            .iter()
            .map(|&at| file_key(&self.files[at].id))
            .chain(
                self.shown_documents
                    .iter()
                    .map(|&at| document_key(&self.documents[at].name)),
            )
            .collect()
    }

    /// Select `keys`, or stop selecting them.
    pub(in crate::ui) fn select(&mut self, keys: Vec<String>, on: bool) {
        for key in keys {
            if on {
                let _ = self.selected.insert(key);
            } else {
                let _ = self.selected.remove(&key);
            }
        }
    }

    /// Select `key`, or stop.
    pub(in crate::ui) fn toggle(&mut self, key: String) {
        if !self.selected.remove(&key) {
            let _ = self.selected.insert(key);
        }
    }

    /// Put away the question or the failure on show. Says whether there was
    /// one.
    pub(super) fn dismiss(&mut self) -> bool {
        self.asking.take().is_some()
            || self.failed.take().is_some()
            || self.preview.take().is_some()
    }

    /// The used, free and total bytes, and how full it is in whole percent.
    pub(in crate::ui) fn usage(&self) -> (u64, u64, u64, u64) {
        let used = self.stats.map_or(0, |stats| stats.total_bytes_used);
        let capacity = self.stats.map_or(0, |stats| stats.max_total_storage_bytes);
        let free = capacity.saturating_sub(used);
        let percent = if capacity == 0 {
            0
        } else {
            (u128::from(used) * 100 + u128::from(capacity) / 2) / u128::from(capacity)
        };
        (
            used,
            free,
            capacity,
            u64::try_from(percent.min(100)).unwrap_or(100),
        )
    }

    /// The file `id`.
    pub(in crate::ui) fn file(&self, id: &str) -> Option<&StoredFile> {
        self.files.iter().find(|file| file.id == id)
    }
}

impl Shell {
    pub(in crate::ui) fn files_page(&self) -> Option<&FileServer> {
        self.panels.admin_page.as_ref()?.files.as_ref()
    }

    pub(in crate::ui) fn files_page_mut(&mut self) -> Option<&mut FileServer> {
        self.panels.admin_page.as_mut()?.files.as_mut()
    }

    /// Who the file's uploader is among those connected: by registered id
    /// first, which outlives a new certificate, then by certificate.
    pub(in crate::ui) fn uploader(&self, file: &StoredFile) -> Option<&crate::engine::User> {
        let users = &self.snapshot.users;
        file.uploader_user_id
            .and_then(|id| {
                users
                    .iter()
                    .find(|user| user.account.is_some_and(|account| u64::from(account) == id))
            })
            .or_else(|| {
                let hash = file.uploader_cert_hash.as_deref()?;
                users.iter().find(|user| user.hash.as_deref() == Some(hash))
            })
    }

    /// What the file's owner is called, for the search and the order.
    pub(in crate::ui) fn owner_label(&self, file: &StoredFile) -> String {
        self.uploader(file).map_or_else(
            || file.uploader_name.clone().unwrap_or_default(),
            |user| user.name.to_string(),
        )
    }

    /// Who made the document, among those connected.
    pub(in crate::ui) fn document_owner(
        &self,
        document: &StoredDocument,
    ) -> Option<&crate::engine::User> {
        let hash = document.owner_cert_hash.as_deref()?;
        self.snapshot
            .users
            .iter()
            .find(|user| user.hash.as_deref() == Some(hash))
    }

    /// The channel `id`'s name, or `#<id>`.
    pub(in crate::ui) fn channel_label(&self, id: u32) -> String {
        self.snapshot
            .channels
            .iter()
            .find(|channel| channel.id == id)
            .map_or_else(|| format!("#{id}"), |channel| channel.name.to_string())
    }

    /// Make the page, list the store, and ask after its health every while.
    pub(super) fn open_files(&mut self, cx: &mut Context<Self>) {
        let search = cx.new(|cx| TextInput::new(t!("Search files & documents…"), cx));
        let watch = cx.subscribe(&search, |shell, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                let query = field.read(cx).text().trim().to_owned();
                if let Some(page) = shell.files_page_mut() {
                    page.query = query;
                }
                shell.refigure_files(cx);
            }
        });
        let alive = Rc::new(());
        let token = Rc::downgrade(&alive);
        if let Some(open) = self.panels.admin_page.as_mut() {
            open.files = Some(FileServer {
                files: Vec::new(),
                documents: Vec::new(),
                calendars: Vec::new(),
                stats: None,
                loading: false,
                error: None,
                search,
                _watch: watch,
                query: String::new(),
                sort: (SortKey::Uploaded, Direction::Down),
                shown_files: Vec::new(),
                shown_documents: Vec::new(),
                selected: BTreeSet::new(),
                deleting: None,
                bulk_deleting: false,
                health: None,
                checking: false,
                asking: None,
                failed: None,
                preview: None,
                bytes: HashMap::new(),
                widths: Default::default(),
                _alive: alive,
            });
        }
        if self.engine.file_store().is_none() {
            return;
        }
        self.refresh_files(cx);
        self.check_file_health(cx);
        self.poll_file_health(token, cx);
    }

    /// Ask after the file server's health every [`HEALTH_EVERY`], for as
    /// long as the page that asked is open.
    fn poll_file_health(&mut self, alive: Weak<()>, cx: &mut Context<Self>) {
        cx.spawn(async move |shell, cx| {
            loop {
                cx.background_executor().timer(HEALTH_EVERY).await;
                if alive.upgrade().is_none() {
                    break;
                }
                let asked = shell.update(cx, Shell::check_file_health);
                if asked.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Ask whether the file server answers.
    pub(super) fn check_file_health(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.files_page_mut() else {
            return;
        };
        page.checking = true;
        self.engine.file_admin(FileTask::Health);
        cx.notify();
    }

    /// List the store again, letting go of the selection.
    pub(super) fn refresh_files(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.files_page_mut() else {
            return;
        };
        page.loading = true;
        page.error = None;
        page.selected.clear();
        self.engine.file_admin(FileTask::List);
        cx.notify();
    }

    /// Put the files in order by `key`: the other way when they already
    /// are, else the way that column runs first.
    pub(super) fn sort_files(&mut self, key: SortKey, cx: &mut Context<Self>) {
        let Some(page) = self.files_page_mut() else {
            return;
        };
        page.sort = if page.sort.0 == key {
            (key, page.sort.1.turned())
        } else {
            (key, key.first_way())
        };
        self.refigure_files(cx);
    }

    /// Work out again what is shown, in which order, and how wide the
    /// columns are.
    pub(in crate::ui) fn refigure_files(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.files_page() else {
            return;
        };
        let query = page.query.clone();
        let (key, way) = page.sort;
        let owners: Vec<String> = page
            .files
            .iter()
            .map(|file| self.owner_label(file))
            .collect();
        let channels: Vec<String> = page
            .files
            .iter()
            .map(|file| self.channel_label(file.channel_id))
            .collect();
        let document_owners: Vec<String> = page
            .documents
            .iter()
            .map(|document| {
                self.document_owner(document).map_or_else(
                    || document.owner_name.clone().unwrap_or_default(),
                    |user| user.name.to_string(),
                )
            })
            .collect();
        let mut shown: Vec<usize> = (0..page.files.len())
            .filter(|&at| {
                let file = &page.files[at];
                query.is_empty()
                    || [
                        file.filename.as_str(),
                        &file.mime_type,
                        &file.id,
                        &channels[at],
                        &owners[at],
                    ]
                    .iter()
                    .any(|field| fuzzy(&query, field))
            })
            .collect();
        let files = &page.files;
        shown.sort_by(|&a, &b| {
            let (one, other) = (&files[a], &files[b]);
            let order = match key {
                SortKey::Name => one.filename.cmp(&other.filename),
                SortKey::Type => one.mime_type.cmp(&other.mime_type),
                SortKey::Size => one.size_bytes.cmp(&other.size_bytes),
                SortKey::Access => one.access_mode.cmp(&other.access_mode),
                SortKey::Channel => one.channel_id.cmp(&other.channel_id),
                SortKey::Owner => owners[a].cmp(&owners[b]),
                // A file with no lifetime sorts as "never": after every
                // dated one, soonest first.
                SortKey::Expires => one
                    .expires_at
                    .unwrap_or(u64::MAX)
                    .cmp(&other.expires_at.unwrap_or(u64::MAX)),
                SortKey::Uploaded => one.uploaded_at.cmp(&other.uploaded_at),
            };
            if way == Direction::Up {
                order
            } else {
                order.reverse()
            }
        });
        let mut shown_documents: Vec<usize> = (0..page.documents.len())
            .filter(|&at| {
                query.is_empty()
                    || fuzzy(&query, &page.documents[at].name)
                    || fuzzy(&query, &document_owners[at])
            })
            .collect();
        shown_documents.sort_by(|&a, &b| {
            page.documents[b]
                .updated_at
                .cmp(&page.documents[a].updated_at)
        });
        let widths = super::files_view::widths(self, &shown, &shown_documents, cx);
        if let Some(page) = self.files_page_mut() {
            page.shown_files = shown;
            page.shown_documents = shown_documents;
            page.widths = widths;
        }
        self.fetch_thumbnails();
        cx.notify();
    }

    /// Ask for the pictures of the images shown that have none yet. One
    /// shared only with a password is stored encrypted: there is nothing to
    /// show of it. The canon's store has no route for them.
    fn fetch_thumbnails(&mut self) {
        if self.engine.file_store() != Some(FileStore::Plugin) {
            return;
        }
        let Some(page) = self.files_page_mut() else {
            return;
        };
        let wanted: Vec<String> = page
            .shown_files
            .iter()
            .map(|&at| &page.files[at])
            .filter(|file| {
                Category::of(&file.mime_type) == Category::Image
                    && file.mime_type.to_lowercase() != "image/svg+xml"
                    && file.access_mode != "password"
                    && !page.bytes.contains_key(&file.id)
            })
            .map(|file| file.id.clone())
            .collect();
        for id in &wanted {
            let _ = page.bytes.insert(id.clone(), Got::Waiting);
        }
        for id in wanted {
            self.engine.file_admin(FileTask::Bytes {
                id,
                most: THUMB_MOST,
            });
        }
    }

    /// Open the preview of the file `id`, fetching what it shows.
    pub(super) fn open_file_preview(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(page) = self.files_page_mut() else {
            return;
        };
        let Some(file) = page.file(&id) else {
            return;
        };
        let wants_bytes =
            Category::of(&file.mime_type) == Category::Image || textual(&file.mime_type);
        let had = page
            .bytes
            .get(&id)
            .is_some_and(|got| !matches!(got, Got::Failed(_)));
        page.preview = Some(id.clone());
        if wants_bytes && !had {
            let _ = page.bytes.insert(id.clone(), Got::Waiting);
            self.engine.file_admin(FileTask::Bytes {
                id,
                most: PREVIEW_MOST,
            });
        }
        cx.notify();
    }

    /// Close the preview.
    pub(super) fn close_file_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.files_page_mut() {
            page.preview = None;
        }
        cx.notify();
    }

    /// Ask whether to remove `ask`, or stop asking.
    pub(super) fn ask_forget(&mut self, ask: Option<Ask>, cx: &mut Context<Self>) {
        if let Some(page) = self.files_page_mut() {
            page.asking = ask;
        }
        cx.notify();
    }

    /// Ask whether to remove everything selected.
    pub(super) fn ask_forget_selected(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.files_page() else {
            return;
        };
        if page.selected.is_empty() {
            return;
        }
        let pick = |prefix: &str| -> Vec<String> {
            page.selected
                .iter()
                .filter_map(|key| key.strip_prefix(prefix).map(str::to_owned))
                .collect()
        };
        let ask = Ask::Selected {
            files: pick("file:"),
            documents: pick("doc:"),
        };
        self.ask_forget(Some(ask), cx);
    }

    /// The question was answered yes: remove what it was about.
    pub(super) fn confirm_forget(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.files_page_mut() else {
            return;
        };
        let Some(ask) = page.asking.take() else {
            return;
        };
        let (files, documents) = match ask {
            Ask::File { id, .. } => {
                page.deleting = Some(file_key(&id));
                (vec![id], Vec::new())
            }
            Ask::Document { name } => {
                page.deleting = Some(document_key(&name));
                (Vec::new(), vec![name])
            }
            Ask::Selected { files, documents } => {
                page.bulk_deleting = true;
                (files, documents)
            }
        };
        self.engine
            .file_admin(FileTask::Forget { files, documents });
        cx.notify();
    }

    /// The file store answered.
    pub(super) fn files_news(&mut self, news: FileNews, cx: &mut Context<Self>) {
        let Some(page) = self.files_page_mut() else {
            return;
        };
        match news {
            FileNews::Listed {
                files,
                documents,
                calendars,
            } => {
                page.loading = false;
                match files {
                    Ok(listed) => {
                        page.files = listed.files;
                        page.stats = Some(listed.stats);
                        page.documents = documents;
                        page.calendars = calendars;
                    }
                    Err(why) => page.error = Some(why.into()),
                }
                self.refigure_files(cx);
            }
            FileNews::Health { ok, millis, error } => {
                page.checking = false;
                page.health = Some(Health { ok, millis, error });
            }
            FileNews::Forgotten {
                files,
                documents,
                failures,
            } => self.files_forgotten(&files, &documents, &failures, cx),
            FileNews::Bytes { id, bytes } => {
                let mime = page.file(&id).map(|file| file.mime_type.clone());
                let got = match (bytes, mime) {
                    (Err(why), _) => Got::Failed(why.into()),
                    (Ok(bytes), Some(mime)) if textual(&mime) => {
                        Got::Text(String::from_utf8_lossy(&bytes).into_owned().into())
                    }
                    (Ok(bytes), _) => crate::picture::picture(bytes.to_vec()).map_or_else(
                        || Got::Failed(t!("Preview failed")),
                        |picture| Got::Picture(Arc::new(picture)),
                    ),
                };
                let _ = page.bytes.insert(id, got);
            }
        }
        cx.notify();
    }

    /// What a removal did. A single one that worked is taken off the list
    /// here, with the numbers above it, rather than listed again; one that
    /// failed says why and lists again. The selection's is always listed
    /// again, with every failure said at once.
    fn files_forgotten(
        &mut self,
        files: &[String],
        documents: &[String],
        failures: &[String],
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.files_page_mut() else {
            return;
        };
        let bulk = std::mem::take(&mut page.bulk_deleting);
        page.deleting = None;
        for id in files {
            let _ = page.bytes.remove(id);
        }
        if !failures.is_empty() {
            page.failed = Some(failures.join("\n").into());
        }
        if bulk || !failures.is_empty() {
            self.refresh_files(cx);
            return;
        }
        for id in files {
            if let Some(at) = page.files.iter().position(|file| file.id == *id) {
                let file = page.files.remove(at);
                if let Some(stats) = page.stats.as_mut() {
                    stats.total_bytes_used = stats.total_bytes_used.saturating_sub(file.size_bytes);
                    stats.file_count = stats.file_count.saturating_sub(1);
                }
            }
        }
        for name in documents {
            page.documents.retain(|document| document.name != *name);
            let _ = page.selected.remove(&document_key(name));
        }
        self.refigure_files(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_is_read_off_the_mime_type_as_the_web_reads_it() {
        assert_eq!(Category::of("image/png"), Category::Image);
        assert_eq!(
            Category::of("Text/Plain; charset=utf-8"),
            Category::Document
        );
        assert_eq!(
            Category::of("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
            Category::Document
        );
        assert_eq!(Category::of("application/zip"), Category::Archive);
        assert_eq!(Category::of("application/octet-stream"), Category::Other);
        assert!(previewable("application/pdf"));
        assert!(!previewable("image/svg+xml"));
        assert!(!previewable("application/zip"));
    }

    #[test]
    fn a_fuzzy_search_wants_the_letters_in_order() {
        assert!(fuzzy("hrb", "harbour.png"));
        assert!(fuzzy("PNG", "harbour.png"));
        assert!(!fuzzy("bh", "harbour"));
        assert!(fuzzy("", "anything"));
    }
}
