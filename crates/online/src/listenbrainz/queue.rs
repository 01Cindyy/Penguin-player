//! Listens waiting to be sent, kept in a file so none are lost while the server can't
//! be reached or when the app quits.

use std::io;
use std::path::PathBuf;

use mp_core::files::{read_text_limited, write_atomically};
use serde_json::Value;

/// Past this many, the oldest are dropped.
const MAX_WAITING: usize = 10_000;
/// Far more than `MAX_WAITING` listens take; anything larger isn't the queue.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

pub(super) struct Queue {
    file: PathBuf,
    /// The listens, oldest first, as ListenBrainz takes them.
    listens: Vec<Value>,
}

impl Queue {
    pub fn load(file: PathBuf) -> Self {
        let listens = match read_text_limited(&file, MAX_FILE_BYTES) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|err| {
                log::warn!("Forgetting {}, which is invalid: {err}", file.display());
                Vec::new()
            }),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(err) => {
                log::warn!("Could not read {}: {err}", file.display());
                Vec::new()
            }
        };
        Self { file, listens }
    }

    pub fn len(&self) -> usize {
        self.listens.len()
    }

    pub fn is_empty(&self) -> bool {
        self.listens.is_empty()
    }

    /// The oldest `count` listens.
    pub fn first(&self, count: usize) -> &[Value] {
        &self.listens[..count.min(self.listens.len())]
    }

    pub fn push(&mut self, listen: Value) {
        if self.listens.len() >= MAX_WAITING {
            log::warn!("{MAX_WAITING} listens are waiting to be sent; dropping the oldest");
            self.listens.remove(0);
        }
        self.listens.push(listen);
        self.save();
    }

    /// Drops the oldest `count` listens, once sent.
    pub fn remove_first(&mut self, count: usize) {
        self.listens.drain(..count.min(self.listens.len()));
        self.save();
    }

    fn save(&self) {
        let saved = if self.listens.is_empty() {
            match std::fs::remove_file(&self.file) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            }
        } else {
            serde_json::to_vec(&self.listens)
                .map_err(io::Error::other)
                .and_then(|json| write_atomically(&self.file, &json))
        };
        if let Err(err) = saved {
            log::warn!("Could not save {}: {err}", self.file.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn listens_wait_in_a_file_until_sent() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("queue.json");
        let mut queue = Queue::load(file.clone());
        assert!(queue.is_empty());
        for at in 1..=3 {
            queue.push(json!({ "listened_at": at }));
        }
        let mut reloaded = Queue::load(file.clone());
        assert_eq!(
            reloaded.first(2),
            [json!({ "listened_at": 1 }), json!({ "listened_at": 2 })]
        );
        reloaded.remove_first(2);
        assert_eq!(
            Queue::load(file.clone()).first(5),
            [json!({ "listened_at": 3 })]
        );
        reloaded.remove_first(1);
        assert!(!file.exists(), "nothing left to keep");
    }

    #[test]
    fn the_oldest_go_when_too_many_wait() {
        let dir = tempfile::tempdir().unwrap();
        let mut queue = Queue::load(dir.path().join("queue.json"));
        queue.listens = (0..MAX_WAITING).map(|at| json!(at)).collect();
        queue.push(json!("newest"));
        assert_eq!(queue.len(), MAX_WAITING);
        assert_eq!(queue.first(1), [json!(1)]);
    }
}
