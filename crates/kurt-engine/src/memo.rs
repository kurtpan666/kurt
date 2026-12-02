//! A small most-recently-used cache for analyses of documents being edited.

use std::sync::{Arc, Mutex};

use serde_json::Value;

#[derive(Debug)]
pub struct Memo {
    capacity: usize,
    entries: Mutex<Vec<(String, Arc<Value>)>>,
}

impl Memo {
    pub fn new(capacity: usize) -> Memo {
        Memo { capacity, entries: Mutex::new(Vec::new()) }
    }

    pub fn get(&self, key: &str) -> Option<Arc<Value>> {
        let mut e = self.entries.lock().ok()?;
        let at = e.iter().position(|(k, _)| k == key)?;
        let hit = e.remove(at);
        let value = hit.1.clone();
        e.insert(0, hit);
        Some(value)
    }

    pub fn put(&self, key: String, value: Arc<Value>) {
        if let Ok(mut e) = self.entries.lock() {
            e.retain(|(k, _)| *k != key);
            e.insert(0, (key, value));
            e.truncate(self.capacity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_most_recent() {
        let m = Memo::new(2);
        m.put("a".into(), Arc::new(Value::from(1)));
        m.put("b".into(), Arc::new(Value::from(2)));
        assert_eq!(m.get("a").as_deref(), Some(&Value::from(1)));
        m.put("c".into(), Arc::new(Value::from(3)));
        assert!(m.get("b").is_none());
        assert!(m.get("a").is_some() && m.get("c").is_some());
    }
}
