//! Which paper of the corpus each downloaded PDF is a copy of. The text of
//! a PDF does not always say (titles are set in pieces, abbreviated or
//! missing), so Kurt remembers it from the download.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::workspace::{Workspace, sha256_hex, write_atomically};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Download {
    /// The corpus id of the paper.
    pub id: String,
    /// The SHA-256 digest of the PDF and its size.
    pub digest: String,
    pub size: u64,
    /// Where it was put.
    pub file: PathBuf,
}

#[derive(Debug, Default)]
pub struct Downloads {
    path: PathBuf,
    list: Mutex<Vec<Download>>,
}

impl Downloads {
    pub fn open(path: PathBuf) -> Downloads {
        let list = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Downloads { path, list: Mutex::new(list) }
    }

    pub fn record(&self, d: Download) -> std::io::Result<()> {
        let Ok(mut list) = self.list.lock() else { return Ok(()) };
        list.retain(|x| x.digest != d.digest || x.file != d.file);
        list.push(d);
        write_atomically(&self.path, &serde_json::to_vec(&*list)?)
    }

    /// The corpus id of the paper a PDF is a copy of.
    pub fn id_of(&self, digest: &str) -> Option<String> {
        self.list.lock().ok()?.iter().rev().find(|d| d.digest == digest).map(|d| d.id.clone())
    }

    /// The papers whose copy is in a workspace where it was put, by corpus
    /// id, with their files.
    pub fn all_in(&self, ws: &Workspace) -> HashMap<String, String> {
        let Ok(list) = self.list.lock() else { return HashMap::new() };
        let there = |d: &Download| std::fs::metadata(&d.file).is_ok_and(|m| m.is_file() && m.len() == d.size);
        list.iter().filter(|d| there(d)).filter_map(|d| Some((d.id.clone(), ws.relative(&d.file)?))).collect()
    }

    /// The copy of a paper in a workspace, as a relative path; found again
    /// after it was renamed or moved within the folder.
    pub fn copy_in(&self, ws: &Workspace, id: &str) -> Option<String> {
        let copies: Vec<Download> = self.list.lock().ok()?.iter().rev().filter(|d| d.id == id).cloned().collect();
        let size = |p: &Path| std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len());
        for d in &copies {
            if size(&d.file) == Some(d.size)
                && let Some(rel) = ws.relative(&d.file)
            {
                return Some(rel);
            }
        }
        if !copies.iter().any(|d| d.file.starts_with(ws.root())) {
            return None;
        }
        let (entries, _) = ws.list();
        entries.iter().filter(|e| !e.dir && e.path.to_lowercase().ends_with(".pdf")).find_map(|e| {
            let d = copies.iter().find(|d| d.size == e.size)?;
            let bytes = std::fs::read(ws.resolve(&e.path).ok()?).ok()?;
            (sha256_hex(&bytes) == d.digest).then(|| e.path.clone())
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_download_is_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open(&dir.path().join("desk"), &dir.path().join("data")).unwrap();
        let bytes = b"%PDF-1.5 a paper";
        std::fs::create_dir_all(ws.root().join("papers")).unwrap();
        let file = ws.root().join("papers/a.pdf");
        std::fs::write(&file, bytes).unwrap();
        let store = dir.path().join("downloads.json");
        let d = Downloads::open(store.clone());
        let digest = sha256_hex(bytes);
        let size = bytes.len() as u64;
        d.record(Download { id: "eprint:2019/953".into(), digest: digest.clone(), size, file: file.clone() }).unwrap();

        let d = Downloads::open(store);
        assert_eq!(d.id_of(&digest).as_deref(), Some("eprint:2019/953"));
        assert_eq!(d.copy_in(&ws, "eprint:2019/953").as_deref(), Some("papers/a.pdf"));
        assert_eq!(d.copy_in(&ws, "eprint:2019/954"), None);
        std::fs::rename(&file, ws.root().join("read this.pdf")).unwrap();
        assert_eq!(d.copy_in(&ws, "eprint:2019/953").as_deref(), Some("read this.pdf"));
        std::fs::remove_file(ws.root().join("read this.pdf")).unwrap();
        assert_eq!(d.copy_in(&ws, "eprint:2019/953"), None);
    }
}
