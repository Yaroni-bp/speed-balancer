//! `usage.json` (ARCHITECTURE §16.5): atomic write, strict load with quarantine, delete on clear.
//! Prune happens in the engine after the load (it needs today's local date).

use std::fs;
use std::io;

use sb_core::usage::{UsageBook, UsageFile};

use super::{Loaded, Store, StoreFile, blocking};
use crate::error::EngineError;

const USAGE_FILE: &str = "usage.json";

impl StoreFile for UsageFile {
    fn is_valid(&self) -> bool {
        UsageFile::is_valid(self)
    }
}

impl Store {
    /// The stored book; `Unreadable` freezes the file (no write) until `remove_usage`.
    pub async fn load_usage(&self) -> Loaded<UsageBook> {
        match self
            .load_status::<UsageFile>(self.dir.join(USAGE_FILE))
            .await
        {
            Loaded::Found(file) => Loaded::Found(file.into_book()),
            Loaded::Missing => Loaded::Missing,
            Loaded::Quarantined => Loaded::Quarantined,
            Loaded::Unreadable => Loaded::Unreadable,
        }
    }

    pub async fn save_usage(&self, book: &UsageBook) -> Result<(), EngineError> {
        self.save(self.dir.join(USAGE_FILE), &UsageFile::from_book(book))
            .await
    }

    /// usage.json was unreadable at load: the flush skips it until `remove_usage` lifts the freeze.
    pub(crate) fn usage_frozen(&self) -> bool {
        self.frozen_files().contains(&self.dir.join(USAGE_FILE))
    }

    /// Deletes only the fixed `usage.json` (absent = done) and lifts the unreadable-file freeze.
    pub async fn remove_usage(&self) -> Result<(), EngineError> {
        let path = self.dir.join(USAGE_FILE);
        let _guard = self.write_lock.lock().await;
        let target = path.clone();
        match blocking(move || fs::remove_file(target)).await? {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        self.frozen_files().remove(&path);
        Ok(())
    }
}
