//! The `.bib` files of the documents being written, read once per version.
//! A document that draws on CryptoBib names eighty thousand works, and is
//! analysed at every pause in the typing.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kurt_tex::Bib;

use crate::workspace::version_of;

/// Enough for a document and the ones beside it.
const FILES: usize = 8;

#[derive(Debug)]
struct Volume {
    path: PathBuf,
    version: String,
    bib: Arc<Bib>,
}

#[derive(Debug, Default)]
pub struct Shelf(Mutex<Vec<Volume>>);

impl Shelf {
    /// The file at `path` as it is now, or `None` if there is none.
    pub fn get(&self, path: &Path) -> Option<Arc<Bib>> {
        let version = version_of(&std::fs::metadata(path).ok()?);
        let held = |all: &mut Vec<Volume>| {
            let at = all.iter().position(|v| v.path == path)?;
            let v = all.remove(at);
            (v.version == version).then(|| {
                let bib = v.bib.clone();
                all.insert(0, v);
                bib
            })
        };
        if let Some(bib) = held(&mut *self.0.lock().ok()?) {
            return Some(bib);
        }
        // Read without the lock: other documents need not wait.
        let bytes = std::fs::read(path).ok()?;
        let bib = Arc::new(Bib::read(&String::from_utf8_lossy(&bytes)));
        let mut all = self.0.lock().ok()?;
        all.retain(|v| v.path != path);
        all.insert(0, Volume { path: path.to_path_buf(), version, bib: bib.clone() });
        all.truncate(FILES);
        Some(bib)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_again_when_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("refs.bib");
        let shelf = Shelf::default();
        assert!(shelf.get(&path).is_none());
        std::fs::write(&path, "@misc{a, title={A}}").unwrap();
        let first = shelf.get(&path).unwrap();
        assert!(Arc::ptr_eq(&first, &shelf.get(&path).unwrap()));
        std::fs::write(&path, "@misc{a, title={A}} @misc{b, title={B}}").unwrap();
        assert_eq!(shelf.get(&path).unwrap().items().len(), 2);
        std::fs::remove_file(&path).unwrap();
        assert!(shelf.get(&path).is_none());
    }
}
