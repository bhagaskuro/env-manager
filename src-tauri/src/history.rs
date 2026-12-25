//! Compares saved versions of an env file.

use serde::Serialize;

use crate::env_file::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Added,
    Changed,
    Removed,
}

#[derive(Debug, Serialize)]
pub struct Change {
    pub key: String,
    pub kind: ChangeKind,
}

#[derive(Debug, Serialize)]
pub struct HistoryEntry {
    pub at: i64,
    /// The version just before this one, which holds the old values. `None` for the oldest.
    pub before: Option<i64>,
    /// Empty when only comments, order or spacing changed.
    pub changes: Vec<Change>,
    pub keys: usize,
}

/// Version id (`None` for the current contents), date and entries.
pub type Snapshot = (Option<i64>, i64, Vec<Entry>);

/// Takes snapshots newest first and compares each with the one before it.
pub fn compare(snapshots: &[Snapshot]) -> Vec<HistoryEntry> {
    let entry = |(i, (_, at, entries)): (usize, &Snapshot)| {
        let previous = snapshots.get(i + 1);
        HistoryEntry {
            at: *at,
            before: previous.and_then(|p| p.0),
            changes: previous.map_or_else(Vec::new, |p| changes(&p.2, entries)),
            keys: entries.len(),
        }
    };
    snapshots.iter().enumerate().map(entry).collect()
}

fn changes(old: &[Entry], new: &[Entry]) -> Vec<Change> {
    let find = |list: &[Entry], key: &str| list.iter().position(|e| e.key == key);
    let mut changes = Vec::new();
    for entry in old {
        let kind = match find(new, &entry.key) {
            None => ChangeKind::Removed,
            Some(i) if new[i].value != entry.value => ChangeKind::Changed,
            Some(_) => continue,
        };
        changes.push(Change {
            key: entry.key.clone(),
            kind,
        });
    }
    let added = new.iter().filter(|e| find(old, &e.key).is_none());
    changes.extend(added.map(|e| Change {
        key: e.key.clone(),
        kind: ChangeKind::Added,
    }));
    changes
}
