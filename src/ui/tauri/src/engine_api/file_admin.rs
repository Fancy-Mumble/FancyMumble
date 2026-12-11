//! The server's file store as its administrator sees it, for a view that is
//! not the web page: what the web client's `fileserver_admin_*` commands and
//! `starlingManage` do.
//!
//! Two servers answer, and the view sees one shape. A server running the
//! file-server plugin is asked over HTTP with the session JWT its config
//! carried; one that keeps files the canon way is asked over the control
//! connection, and answers as an event this module waits for by its id.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::Duration;

use base64::Engine as _;
use serde::Deserialize;
use tokio::sync::oneshot;

use super::EngineHandle;
use crate::state::core_event::CoreEvent;
use crate::state::{
    AdminDeleteDocumentRequest, AdminDeleteRequest, AdminListRequest, AdminPreviewRequest,
    ManagedFiles,
};

/// How long an answer over the control connection is waited for, as the
/// web client's `ANSWER_TIMEOUT_MS`.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(15);

/// How many answers nobody was waiting for yet are held: one can arrive
/// before its request's id is known here.
const EARLY_KEPT: usize = 8;

/// Which kind of file store the server runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStore {
    /// The file-server plugin, reached over HTTP.
    Plugin,
    /// The canon's own, reached over the control connection.
    Canon,
}

/// One stored file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct StoredFile {
    /// What every operation names it by.
    pub id: String,
    /// Its name.
    pub filename: String,
    /// What kind of file it says it is.
    pub mime_type: String,
    /// How big it is.
    pub size_bytes: u64,
    /// `public`, `password` or `session`.
    pub access_mode: String,
    /// The channel it was shared in.
    pub channel_id: u32,
    /// When it was uploaded, in milliseconds since 1970.
    pub uploaded_at: u64,
    /// When it expires, in seconds since 1970; `None` for never.
    #[serde(default)]
    pub expires_at: Option<u64>,
    /// Who uploaded it, as they were called then.
    #[serde(default)]
    pub uploader_name: Option<String>,
    /// Their certificate's hash, to find them among those connected.
    #[serde(default)]
    pub uploader_cert_hash: Option<String>,
    /// Their registered id, which outlives a new certificate.
    #[serde(default)]
    pub uploader_user_id: Option<u64>,
    /// Whether they are connected.
    #[serde(default)]
    pub uploader_online: bool,
}

/// What the store holds and may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub struct StorageStats {
    /// Bytes in use.
    pub total_bytes_used: u64,
    /// Bytes it may hold at most; zero where it does not say.
    pub max_total_storage_bytes: u64,
    /// The largest upload it takes.
    pub max_file_size_bytes: u64,
    /// How many files it holds.
    pub file_count: u64,
}

/// Every stored file, and the store's numbers.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct StoredFiles {
    /// The files.
    pub files: Vec<StoredFile>,
    /// The numbers.
    pub stats: StorageStats,
}

/// One persisted live document.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct StoredDocument {
    /// Its name, which deleting it names it by.
    pub name: String,
    /// How many revisions are kept.
    pub revision_count: u64,
    /// How big its latest revision is.
    pub size_bytes: u64,
    /// When it was last written, in milliseconds since 1970.
    pub updated_at: u64,
    /// Who made it, where that was recorded.
    #[serde(default)]
    pub owner_name: Option<String>,
    /// Their certificate's hash.
    #[serde(default)]
    pub owner_cert_hash: Option<String>,
}

/// One user's stored calendar.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct StoredCalendar {
    /// Whose it is: `"<server_id>:<user_id>"`.
    pub scope: String,
    /// The key it is stored under.
    pub key: String,
    /// How big it is.
    pub size_bytes: u64,
    /// When it was last written, in milliseconds since 1970.
    pub updated_at: u64,
}

#[derive(Deserialize)]
struct Documents {
    documents: Vec<StoredDocument>,
}

#[derive(Deserialize)]
struct Calendars {
    entries: Vec<StoredCalendar>,
}

/// An answer over the control connection: the listing, or the refusal.
type Answer = Result<ManagedFiles, String>;

/// The requests over the control connection waiting on their answers, and
/// the answers that came before anybody waited.
#[derive(Default)]
pub(super) struct FileWaits {
    inner: Mutex<Waits>,
}

#[derive(Default)]
struct Waits {
    waiting: HashMap<String, oneshot::Sender<Answer>>,
    early: VecDeque<(String, Answer)>,
}

impl FileWaits {
    /// Take `event` when it answers a request of this module's. Hands it
    /// back otherwise.
    pub(super) fn claim(&self, event: CoreEvent) -> Option<CoreEvent> {
        let (id, answer) = match event {
            CoreEvent::FilesManaged(files) => (files.request_id.clone(), Ok(files)),
            CoreEvent::FileRequestRefused(refused) => (refused.request_id, Err(refused.reason)),
            other => return Some(other),
        };
        let Ok(mut waits) = self.inner.lock() else {
            return None;
        };
        match waits.waiting.remove(&id) {
            Some(waiter) => drop(waiter.send(answer)),
            None => {
                if waits.early.len() == EARLY_KEPT {
                    let _ = waits.early.pop_front();
                }
                waits.early.push_back((id, answer));
            }
        }
        None
    }

    /// Wait for the answer to the request `id`.
    async fn answer(&self, id: &str) -> Answer {
        let receiver = {
            let mut waits = self
                .inner
                .lock()
                .map_err(|_| "the server did not answer".to_owned())?;
            if let Some(at) = waits.early.iter().position(|(early, _)| early == id) {
                return waits.early.remove(at).map_or_else(
                    || Err("the server did not answer".to_owned()),
                    |(_, answer)| answer,
                );
            }
            let (sender, receiver) = oneshot::channel();
            let _ = waits.waiting.insert(id.to_owned(), sender);
            receiver
        };
        let answer = tokio::time::timeout(ANSWER_TIMEOUT, receiver).await;
        if let Ok(mut waits) = self.inner.lock() {
            let _ = waits.waiting.remove(id);
        }
        match answer {
            Ok(Ok(answer)) => answer,
            _ => Err("the server did not answer".to_owned()),
        }
    }
}

/// The canon's file as the plugin's: `id` is its key, as the web client's
/// `asEntry` makes it.
fn as_stored(files: ManagedFiles) -> StoredFiles {
    let stats = files.storage.as_ref().map_or_else(
        || StorageStats {
            file_count: files.files.len() as u64,
            ..StorageStats::default()
        },
        |storage| StorageStats {
            total_bytes_used: storage.used_bytes,
            max_total_storage_bytes: storage.max_total_bytes,
            max_file_size_bytes: storage.max_upload_bytes,
            file_count: storage.file_count,
        },
    );
    StoredFiles {
        files: files
            .files
            .into_iter()
            .map(|file| StoredFile {
                id: file.key,
                filename: file.filename,
                mime_type: file.mime_type,
                size_bytes: file.size,
                access_mode: file.mode.to_owned(),
                channel_id: file.channel_id,
                uploaded_at: file.shared_at_ms,
                expires_at: file.expires_at,
                uploader_name: file.uploader_name,
                uploader_cert_hash: file.uploader_cert,
                uploader_user_id: file.uploader_account,
                uploader_online: file.uploader_online,
            })
            .collect(),
        stats,
    }
}

/// What the web client's `withTimeout` says of a request that hung.
async fn within<T>(
    label: &str,
    asked: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::time::timeout(Duration::from_secs(15), asked)
        .await
        .unwrap_or_else(|_| Err(format!("{label} timed out after 15s")))
}

impl EngineHandle {
    /// Which file store the server runs, if it runs one: the web client's
    /// `fileServerConfig != null`. The plugin's config wins where both are
    /// known, as there.
    pub fn file_store(&self) -> Option<FileStore> {
        if self.plugin_files().is_some() {
            return Some(FileStore::Plugin);
        }
        (self.state.starling_files_available() == Some(true)).then_some(FileStore::Canon)
    }

    /// The plugin's address and the JWT an administrator's request is signed
    /// with. Empty for the canon, as the web client's `canonFileServerConfig`
    /// leaves them: a request that needs them then fails as it fails there.
    fn admin_creds(&self) -> (String, String) {
        self.plugin_files()
            .map(|plugin| (plugin.base_url, plugin.session_jwt))
            .unwrap_or_default()
    }

    fn admin_list(&self) -> AdminListRequest {
        let (base_url, session_jwt) = self.admin_creds();
        AdminListRequest {
            base_url,
            session_jwt,
        }
    }

    /// Every stored file and the store's numbers.
    ///
    /// # Errors
    ///
    /// When the server refuses, does not answer, or is not connected.
    pub async fn stored_files(&self) -> Result<StoredFiles, String> {
        if self.file_store() == Some(FileStore::Canon) {
            let id = self.state.starling_manage_files(true, 500).await?;
            return Ok(as_stored(self.file_waits.answer(&id).await?));
        }
        within("Listing files", async {
            let listed = self.state.admin_list_files(self.admin_list()).await?;
            serde_json::from_value(listed).map_err(|e| format!("admin list parse: {e}"))
        })
        .await
    }

    /// Every persisted live document.
    ///
    /// # Errors
    ///
    /// When the server refuses or does not answer; always for the canon,
    /// which keeps none.
    pub async fn stored_documents(&self) -> Result<Vec<StoredDocument>, String> {
        within("Listing documents", async {
            let listed = self.state.admin_list_documents(self.admin_list()).await?;
            serde_json::from_value::<Documents>(listed)
                .map(|listed| listed.documents)
                .map_err(|e| format!("admin documents parse: {e}"))
        })
        .await
    }

    /// Each user's stored calendar.
    ///
    /// # Errors
    ///
    /// When the server refuses or does not answer; always for the canon.
    pub async fn stored_calendars(&self) -> Result<Vec<StoredCalendar>, String> {
        within("Listing calendars", async {
            let listed = self.state.admin_list_calendars(self.admin_list()).await?;
            serde_json::from_value::<Calendars>(listed)
                .map(|listed| listed.entries)
                .map_err(|e| format!("admin calendars parse: {e}"))
        })
        .await
    }

    /// Remove one stored file.
    ///
    /// # Errors
    ///
    /// When the server refuses or does not answer.
    pub async fn forget_stored_file(&self, id: &str) -> Result<(), String> {
        if self.file_store() == Some(FileStore::Canon) {
            let asked = self.state.starling_forget_file(id.to_owned()).await?;
            return self.file_waits.answer(&asked).await.map(drop);
        }
        let (base_url, session_jwt) = self.admin_creds();
        self.state
            .admin_delete_file(AdminDeleteRequest {
                base_url,
                session_jwt,
                file_id: id.to_owned(),
            })
            .await
    }

    /// Remove one persisted live document, all its revisions.
    ///
    /// # Errors
    ///
    /// When the server refuses or does not answer.
    pub async fn forget_stored_document(&self, name: &str) -> Result<(), String> {
        let (base_url, session_jwt) = self.admin_creds();
        self.state
            .admin_delete_document(AdminDeleteDocumentRequest {
                base_url,
                session_jwt,
                name: name.to_owned(),
            })
            .await
    }

    /// Up to `most` bytes of a stored file, for a preview; zero for the
    /// server's own limit.
    ///
    /// # Errors
    ///
    /// When the server refuses (on Starling: a file from a channel the user
    /// may not read), or the file is larger.
    pub async fn stored_file_bytes(&self, id: &str, most: u64) -> Result<Vec<u8>, String> {
        let (base_url, session_jwt) = self.admin_creds();
        let encoded = self
            .state
            .admin_file_base64(AdminPreviewRequest {
                base_url,
                session_jwt,
                file_id: id.to_owned(),
                max_bytes: most,
            })
            .await?;
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|e| format!("admin preview decode: {e}"))
    }

    /// Whether the file server's public `GET /capabilities` answers within
    /// five seconds: the web client's `checkFileServerHealth`, which asks
    /// apart from the listing so a hung listing does not look like a server
    /// that is down.
    ///
    /// # Errors
    ///
    /// Why it did not answer.
    pub async fn file_server_health(&self) -> Result<(), String> {
        let (base_url, _) = self.admin_creds();
        let url = format!("{}/capabilities", base_url.trim_end_matches('/'));
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|e| format!("HTTP client init failed: {e}"))?;
        let response = client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(format!("HTTP {status}"))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "unwrap is acceptable in test code")]
    use super::*;

    #[test]
    fn the_plugins_listing_reads_as_the_dashboard_types_it() {
        let listed = serde_json::json!({
            "files": [{
                "id": "a1", "filename": "cat.png", "mime_type": "image/png",
                "size_bytes": 2048, "access_mode": "public", "channel_id": 3,
                "server_id": 1, "uploaded_at": 1_700_000_000_000_u64,
                "downloaded_at": null, "expires_at": null,
                "uploader_name": "Ada", "uploader_cert_hash": "ff",
                "uploader_user_id": 4, "uploader_online": true
            }],
            "stats": {
                "total_bytes_used": 2048, "max_total_storage_bytes": 4096,
                "max_file_size_bytes": 1024, "file_count": 1
            }
        });
        let files: StoredFiles = serde_json::from_value(listed).unwrap();
        assert_eq!(files.files[0].filename, "cat.png");
        assert_eq!(files.files[0].uploader_user_id, Some(4));
        assert_eq!(files.stats.max_total_storage_bytes, 4096);
    }

    #[test]
    fn an_answer_before_its_waiter_is_held_for_it() {
        let waits = FileWaits::default();
        let refused = CoreEvent::FileRequestRefused(crate::state::RefusedRequest {
            request_id: "r1".to_owned(),
            reason: "no".to_owned(),
        });
        assert!(waits.claim(refused).is_none());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        assert_eq!(runtime.block_on(waits.answer("r1")).unwrap_err(), "no");
    }
}
