//! The demo server's file store: a few files of each kind, two live
//! documents and a calendar, which its administrator can list and clear.

use std::sync::Arc;

use crate::engine::{
    FileNews, FileStore, FileTask, StorageStats, StoredCalendar, StoredDocument, StoredFile,
    StoredFiles,
};

/// A moment the demo's files are dated from: 2026-11-01, in milliseconds.
const DATED: u64 = 1_793_491_200_000;

/// The store, and how a test has it answer.
#[derive(Debug)]
pub(crate) struct Store {
    /// Which store the server runs; `None` for one with none.
    pub kind: Option<FileStore>,
    pub files: Vec<StoredFile>,
    pub stats: StorageStats,
    pub documents: Vec<StoredDocument>,
    pub calendars: Vec<StoredCalendar>,
    /// Why the listing fails, while it does.
    pub broken: Option<String>,
    /// Whether the health probe is answered.
    pub healthy: bool,
    /// The ids whose removal is refused, with why.
    pub refuse: Vec<(String, String)>,
    /// The bytes a file's preview gets, by id.
    pub bytes: Vec<(String, Vec<u8>)>,
    /// Whether it answers at all.
    pub silent: bool,
    /// Every task asked, in order.
    pub asked: Vec<FileTask>,
}

impl Store {
    pub(crate) fn seeded() -> Self {
        let file =
            |id: &str, name: &str, mime: &str, size: u64, mode: &str, days: u64| StoredFile {
                id: id.to_owned(),
                filename: name.to_owned(),
                mime_type: mime.to_owned(),
                size_bytes: size,
                access_mode: mode.to_owned(),
                channel_id: 0,
                uploaded_at: DATED + days * 86_400_000,
                ..StoredFile::default()
            };
        let files = vec![
            StoredFile {
                uploader_name: Some("Ada".to_owned()),
                ..file("f1", "harbour.png", "image/png", 2_400_000, "public", 3)
            },
            StoredFile {
                uploader_name: Some("Grace".to_owned()),
                expires_at: Some((DATED + 40 * 86_400_000) / 1000),
                ..file(
                    "f2",
                    "minutes.pdf",
                    "application/pdf",
                    380_000,
                    "session",
                    5,
                )
            },
            StoredFile {
                uploader_cert_hash: Some("a1b2c3d4e5f60718".to_owned()),
                ..file(
                    "f3",
                    "backup.zip",
                    "application/zip",
                    52_000_000,
                    "password",
                    1,
                )
            },
            file("f4", "notes.txt", "text/plain", 1_200, "session", 7),
        ];
        let used = files.iter().map(|file| file.size_bytes).sum();
        Self {
            kind: Some(FileStore::Plugin),
            stats: StorageStats {
                total_bytes_used: used,
                max_total_storage_bytes: 1_073_741_824,
                max_file_size_bytes: 104_857_600,
                file_count: files.len() as u64,
            },
            files,
            documents: vec![
                StoredDocument {
                    name: "roadmap.md".to_owned(),
                    revision_count: 12,
                    size_bytes: 8_400,
                    updated_at: DATED + 6 * 86_400_000,
                    owner_name: Some("Ada".to_owned()),
                    owner_cert_hash: None,
                },
                StoredDocument {
                    name: "raid-plan.md".to_owned(),
                    revision_count: 3,
                    size_bytes: 2_100,
                    updated_at: DATED + 2 * 86_400_000,
                    owner_name: None,
                    owner_cert_hash: None,
                },
            ],
            calendars: vec![StoredCalendar {
                scope: "1:4".to_owned(),
                key: "calendar".to_owned(),
                size_bytes: 3_300,
                updated_at: DATED + 4 * 86_400_000,
            }],
            broken: None,
            healthy: true,
            refuse: Vec::new(),
            bytes: Vec::new(),
            silent: false,
            asked: Vec::new(),
        }
    }

    /// Do `task`, and say what the store would answer, if anything.
    pub(crate) fn answer(&mut self, task: FileTask) -> Option<FileNews> {
        let news = (!self.silent).then(|| self.news(&task));
        self.asked.push(task);
        news
    }

    fn news(&mut self, task: &FileTask) -> FileNews {
        match task {
            FileTask::List => FileNews::Listed {
                files: self.broken.clone().map_or_else(
                    || {
                        Ok(StoredFiles {
                            files: self.files.clone(),
                            stats: self.stats,
                        })
                    },
                    Err,
                ),
                documents: self.documents.clone(),
                calendars: self.calendars.clone(),
            },
            FileTask::Health => FileNews::Health {
                ok: self.healthy,
                millis: 12,
                error: (!self.healthy).then(|| "request failed: connection refused".to_owned()),
            },
            FileTask::Forget { files, documents } => self.forget(files, documents),
            FileTask::Bytes { id, .. } => FileNews::Bytes {
                id: id.clone(),
                bytes: self
                    .bytes
                    .iter()
                    .find(|(kept, _)| kept == id)
                    .map(|(_, bytes)| Arc::new(bytes.clone()))
                    .ok_or_else(|| "admin preview failed: 404 Not Found".to_owned()),
            },
        }
    }

    fn forget(&mut self, files: &[String], documents: &[String]) -> FileNews {
        let mut failures = Vec::new();
        let mut gone = Vec::new();
        for id in files {
            if let Some((_, why)) = self.refuse.iter().find(|(refused, _)| refused == id) {
                failures.push(why.clone());
                continue;
            }
            if let Some(at) = self.files.iter().position(|file| file.id == *id) {
                let file = self.files.remove(at);
                self.stats.total_bytes_used =
                    self.stats.total_bytes_used.saturating_sub(file.size_bytes);
                self.stats.file_count = self.stats.file_count.saturating_sub(1);
                gone.push(id.clone());
            }
        }
        let mut gone_documents = Vec::new();
        for name in documents {
            if let Some((_, why)) = self.refuse.iter().find(|(refused, _)| refused == name) {
                failures.push(why.clone());
                continue;
            }
            self.documents.retain(|document| document.name != *name);
            gone_documents.push(name.clone());
        }
        FileNews::Forgotten {
            files: gone,
            documents: gone_documents,
            failures,
        }
    }
}
