//! Byte-bounded cache for serialised message JSON.
//!
//! The UI window is capped in the Kotlin layer, so this exists for the other
//! hot path: re-sending an already-serialised page when the user scrolls back
//! over ground they just covered, without touching SQLite or re-serialising.
//!
//! Eviction is a cheap clock/second-chance pass over at most `MAX_ENTRIES`
//! items — deliberately not a heap, because at this size the constant factor
//! matters more than the asymptotics.

use std::collections::HashMap;

const MAX_ENTRIES: usize = 4096;

struct Entry {
    json: String,
    bytes: usize,
    used: bool,
}

pub struct MessageCache {
    map: HashMap<i64, Entry>,
    budget_bytes: usize,
    used_bytes: usize,
}

impl MessageCache {
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            map: HashMap::new(),
            budget_bytes,
            used_bytes: 0,
        }
    }

    pub fn get(&mut self, id: i64) -> Option<&str> {
        match self.map.get_mut(&id) {
            Some(e) => {
                e.used = true;
                Some(e.json.as_str())
            }
            None => None,
        }
    }

    pub fn put(&mut self, id: i64, json: String) {
        let bytes = json.len() + 32;
        if bytes > self.budget_bytes / 4 {
            // A single oversized entry is not worth evicting the working set for.
            return;
        }
        if let Some(old) = self.map.insert(
            id,
            Entry {
                json,
                bytes,
                used: true,
            },
        ) {
            self.used_bytes = self.used_bytes.saturating_sub(old.bytes);
        }
        self.used_bytes += bytes;
        self.evict();
    }

    fn evict(&mut self) {
        while self.used_bytes > self.budget_bytes || self.map.len() > MAX_ENTRIES {
            let mut removed = false;
            let keys: Vec<i64> = self.map.keys().copied().collect();
            for k in keys {
                if self.used_bytes <= self.budget_bytes && self.map.len() <= MAX_ENTRIES {
                    break;
                }
                if let Some(e) = self.map.get_mut(&k) {
                    if e.used {
                        e.used = false; // second chance
                        continue;
                    }
                }
                if let Some(e) = self.map.remove(&k) {
                    self.used_bytes = self.used_bytes.saturating_sub(e.bytes);
                    removed = true;
                }
            }
            if !removed {
                break;
            }
        }
    }
}
