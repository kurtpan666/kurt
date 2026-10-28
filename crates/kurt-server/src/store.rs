//! Uploaded and fetched papers on disk: `<data>/papers/<id>.pdf`, the
//! analysis next to it, and an index.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kurt_paper::PaperAnalysis;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaperEntry {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub authors: Vec<String>,
    pub pages: usize,
    pub added: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    /// The corpus record this PDF belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corpus_id: Option<String>,
    #[serde(default)]
    pub elements: usize,
    #[serde(default)]
    pub kb_digest: String,
}

#[derive(Debug)]
pub struct PaperStore {
    dir: PathBuf,
    index: Mutex<BTreeMap<String, PaperEntry>>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit())
}

impl PaperStore {
    pub fn open(dir: &Path) -> std::io::Result<PaperStore> {
        std::fs::create_dir_all(dir)?;
        let index = std::fs::read_to_string(dir.join("index.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<PaperEntry>>(&s).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|e| dir.join(format!("{}.pdf", e.id)).is_file())
            .map(|e| (e.id.clone(), e))
            .collect();
        Ok(PaperStore { dir: dir.to_path_buf(), index: Mutex::new(index) })
    }

    fn save_index(&self, index: &BTreeMap<String, PaperEntry>) -> std::io::Result<()> {
        let list: Vec<&PaperEntry> = index.values().collect();
        let tmp = self.dir.join("index.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&list).unwrap_or_default())?;
        std::fs::rename(tmp, self.dir.join("index.json"))
    }

    pub fn list(&self) -> Vec<PaperEntry> {
        let mut v: Vec<PaperEntry> = self.index.lock().map(|i| i.values().cloned().collect()).unwrap_or_default();
        v.sort_by(|a, b| b.added.cmp(&a.added));
        v
    }

    pub fn entry(&self, id: &str) -> Option<PaperEntry> {
        self.index.lock().ok()?.get(id).cloned()
    }

    pub fn by_corpus_id(&self, corpus_id: &str) -> Option<PaperEntry> {
        self.index.lock().ok()?.values().find(|e| e.corpus_id.as_deref() == Some(corpus_id)).cloned()
    }

    pub fn pdf_path(&self, id: &str) -> Option<PathBuf> {
        valid_id(id).then(|| self.dir.join(format!("{id}.pdf"))).filter(|p| p.is_file())
    }

    /// The stored analysis, as JSON (analyses are only ever sent to the
    /// interface, so they are not parsed back into Rust types).
    pub fn analysis(&self, id: &str) -> Option<serde_json::Value> {
        if !valid_id(id) {
            return None;
        }
        let text = std::fs::read_to_string(self.dir.join(format!("{id}.analysis.json"))).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn put(
        &self,
        bytes: &[u8],
        analysis: &PaperAnalysis,
        filename: &str,
        source_url: Option<String>,
        corpus_id: Option<String>,
    ) -> std::io::Result<PaperEntry> {
        let id = analysis.id.clone();
        if !valid_id(&id) {
            return Err(std::io::Error::other("invalid paper id"));
        }
        std::fs::write(self.dir.join(format!("{id}.pdf")), bytes)?;
        self.put_analysis(analysis)?;
        let mut index = self.index.lock().map_err(|_| std::io::Error::other("store lock poisoned"))?;
        let previous = index.get(&id).cloned();
        let entry = PaperEntry {
            id: id.clone(),
            title: analysis.title.clone(),
            authors: analysis.authors.clone(),
            pages: analysis.pages,
            added: previous.as_ref().map(|p| p.added.clone()).unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
            filename: filename.to_string(),
            source_url: source_url.or_else(|| previous.as_ref().and_then(|p| p.source_url.clone())),
            corpus_id: corpus_id.or_else(|| previous.as_ref().and_then(|p| p.corpus_id.clone())),
            elements: analysis.elements.len(),
            kb_digest: analysis.kb_digest.clone(),
        };
        index.insert(id, entry.clone());
        self.save_index(&index)?;
        Ok(entry)
    }

    /// Stores a recomputed analysis (after the knowledge base changed).
    pub fn put_analysis(&self, analysis: &PaperAnalysis) -> std::io::Result<()> {
        let json = serde_json::to_vec(analysis).map_err(std::io::Error::other)?;
        std::fs::write(self.dir.join(format!("{}.analysis.json", analysis.id)), json)?;
        if let Ok(mut index) = self.index.lock()
            && let Some(e) = index.get_mut(&analysis.id)
        {
            e.kb_digest = analysis.kb_digest.clone();
            e.elements = analysis.elements.len();
            let snapshot = index.clone();
            drop(index);
            self.save_index(&snapshot)?;
        }
        Ok(())
    }

    pub fn remove(&self, id: &str) -> std::io::Result<bool> {
        if !valid_id(id) {
            return Ok(false);
        }
        let mut index = self.index.lock().map_err(|_| std::io::Error::other("store lock poisoned"))?;
        let existed = index.remove(id).is_some();
        let _ = std::fs::remove_file(self.dir.join(format!("{id}.pdf")));
        let _ = std::fs::remove_file(self.dir.join(format!("{id}.analysis.json")));
        self.save_index(&index)?;
        Ok(existed)
    }
}
