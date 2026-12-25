//! A stand-in for the SNARK Express API: the routes Kurt reads, with the
//! shapes, the paging and the ordering of the real server, over a handful of
//! invented papers. Used by the tests of the corpus and of the engine.

#![allow(dead_code, clippy::unwrap_used)]

use std::collections::BTreeMap;

use serde_json::{Value, json};

#[derive(Clone, Debug, Default)]
pub struct Site {
    pub papers: Vec<Value>,
    /// The log of relation edits, oldest first.
    pub edits: Vec<Value>,
    pub tags: Vec<Value>,
    /// The comments of each paper, as nested lists.
    pub comments: BTreeMap<u64, Value>,
    /// Paths (by prefix) that answer with an error status instead.
    pub failing: Vec<(String, u16)>,
}

pub fn paper(id: u64, title: &str, url: &str, date: &str, venue: Option<&str>, tags: &[&str]) -> Value {
    json!({
        "id": id, "title": title, "url": url,
        "abstract": "Fixture abstract: a construction, and a proof.\n\nIt holds for $a < b$ and $c > d$.",
        "bib_entry": null, "authors": "Ada Example, Blaise Sample", "published_date": date, "conference": venue,
        "submitter_id": 1, "created_at": format!("2025-0{}-1{}T10:00:00Z", 1 + id % 8, id % 9),
        "updated_at": null, "view_count": 3, "submitter_username": "ada", "vote_count": id % 5,
        "comment_count": 0, "last_comment_at": null, "incoming_relations": [], "tags": tags, "user_vote": null
    })
}

impl Site {
    pub fn demo() -> Site {
        let mut hyper = paper(
            12,
            "HyperNova: Recursive arguments for customizable constraint systems",
            "https://eprint.iacr.org/2023/573",
            "2023-04-20",
            Some("CRYPTO 2024"),
            &["folding"],
        );
        hyper["bib_entry"] = json!(
            "@misc{cryptoeprint:2023/573,\n      author = {Abhiram Kothapalli and Srinath Setty},\n      title = {{HyperNova}: Recursive arguments for customizable constraint systems},\n      howpublished = {Cryptology {ePrint} Archive, Paper 2023/573},\n      year = {2023},\n      url = {https://eprint.iacr.org/2023/573}\n}"
        );
        hyper["authors"] = json!("Abhiram Kothapalli, Srinath Setty");
        hyper["comment_count"] = json!(2);
        hyper["last_comment_at"] = json!("2025-09-01T08:00:00Z");
        hyper["vote_count"] = json!(7);
        let mut site = Site {
            papers: vec![
                hyper,
                paper(
                    20,
                    "A hash-based argument with an invented weakness",
                    "https://eprint.iacr.org/2024/9001",
                    "2024-05-02",
                    Some("CRYPTO 2025"),
                    &["snark", "hash-based"],
                ),
                paper(
                    21,
                    "Breaking an invented hash-based argument",
                    "https://eprint.iacr.org/2025/9002",
                    "2025-02-03",
                    None,
                    &["attack"],
                ),
                paper(
                    22,
                    "Repairing an invented lattice commitment",
                    "https://eprint.iacr.org/2025/9003",
                    "2025-03-04",
                    Some("EUROCRYPT 2026"),
                    &["ajtai commitment"],
                ),
                paper(
                    23,
                    "An invented lattice commitment",
                    "https://eprint.iacr.org/2023/9004",
                    "2023-01-05",
                    Some("CRYPTO 2025"),
                    &["ajtai commitment"],
                ),
                paper(24, "A note kept on a home page", "https://example.org/note", "2022", None, &["survey"]),
            ],
            tags: vec![
                json!({ "name": "proof system", "count": 0, "total": 2, "label": null, "parents": [], "aliases": [] }),
                json!({ "name": "snark", "count": 1, "total": 2, "label": "Succinct non-interactive argument of knowledge",
                        "parents": ["proof system"], "aliases": ["zk-snark"] }),
                json!({ "name": "folding", "count": 1, "total": 1, "label": null, "parents": ["snark"], "aliases": ["accumulation"] }),
                json!({ "name": "hash-based", "count": 1, "total": 1, "label": null, "parents": [], "aliases": [] }),
                json!({ "name": "lattice", "count": 0, "total": 2, "label": null, "parents": [], "aliases": [] }),
                json!({ "name": "ajtai commitment", "count": 2, "total": 2, "label": null, "parents": ["lattice"], "aliases": [] }),
                json!({ "name": "attack", "count": 1, "total": 1, "label": null, "parents": [], "aliases": [] }),
                json!({ "name": "survey", "count": 1, "total": 1, "label": null, "parents": [], "aliases": [] }),
            ],
            ..Site::default()
        };
        site.edit("add", 1, 21, "breaks", 20, Some("ada"));
        site.edit("add", 2, 21, "breaks", 23, Some("blaise"));
        site.edit("add", 3, 22, "fixes", 23, Some("ada"));
        // Recorded by mistake, and taken back.
        site.edit("add", 4, 21, "breaks", 12, Some("mallory"));
        site.edit("withdraw", 4, 21, "breaks", 12, Some("mallory"));
        site.comments.insert(
            12,
            json!([{
                "id": 1, "paper_id": 12, "user_id": 2, "parent_id": null, "content": "Where is the bound used?",
                "kind": "question", "anchor": "Lemma 4.2", "deleted": 0, "created_at": "2025-08-31T08:00:00Z",
                "updated_at": null, "username": "blaise",
                "replies": [{ "id": 2, "paper_id": 12, "user_id": 1, "parent_id": 1, "content": "In the last hop.",
                              "kind": null, "anchor": null, "deleted": 0, "created_at": "2025-09-01T08:00:00Z",
                              "updated_at": null, "username": "ada", "replies": [] }]
            }]),
        );
        site.comments.insert(
            20,
            json!([{
                "id": 3, "paper_id": 20, "user_id": 2, "parent_id": null, "content": "The union bound looks off by a factor.",
                "kind": "correctness", "anchor": "§3.1", "deleted": 0, "created_at": "2025-07-01T08:00:00Z",
                "updated_at": null, "username": "blaise", "replies": []
            }]),
        );
        site.row(20)["comment_count"] = json!(1);
        site.row(20)["last_comment_at"] = json!("2025-07-01T08:00:00Z");
        site
    }

    /// The row of a paper.
    pub fn row(&mut self, id: u64) -> &mut Value {
        self.papers.iter_mut().find(|p| p["id"] == json!(id)).unwrap()
    }

    /// Logs an edit of a relation, and keeps the marks on the rows in step.
    pub fn edit(&mut self, action: &str, relation: u64, source: u64, kind: &str, target: u64, by: Option<&str>) {
        let title = |id: u64| self.papers.iter().find(|p| p["id"] == json!(id)).map(|p| p["title"].clone());
        self.edits.push(json!({
            "id": self.edits.len() + 1, "created_at": format!("2025-06-{:02}T09:00:00Z", self.edits.len() + 1),
            "username": by, "action": action, "relation": relation, "source": source, "source_title": title(source),
            "kind": kind, "target": target, "target_title": title(target),
            "evidence": format!("https://example.org/evidence/{relation}"), "note": null
        }));
        self.mark();
    }

    /// Deletes a paper, and with it its relations. The log keeps them.
    pub fn delete(&mut self, id: u64) {
        self.papers.retain(|p| p["id"] != json!(id));
        self.mark();
    }

    fn mark(&mut self) {
        let mut marks: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        for e in self.standing() {
            marks.entry(e["target"].as_u64().unwrap()).or_default().push(e["kind"].as_str().unwrap().to_string());
        }
        for p in &mut self.papers {
            let mut m = marks.remove(&p["id"].as_u64().unwrap()).unwrap_or_default();
            m.sort();
            m.dedup();
            p["incoming_relations"] = json!(m);
        }
    }

    fn standing(&self) -> Vec<&Value> {
        let mut m: BTreeMap<u64, &Value> = BTreeMap::new();
        for e in &self.edits {
            let id = e["relation"].as_u64().unwrap();
            match e["action"].as_str().unwrap() {
                "add" | "restore" => m.insert(id, e),
                _ => m.remove(&id),
            };
        }
        let exists = |id: &Value| self.papers.iter().any(|p| p["id"] == *id);
        m.into_values().filter(|e| exists(&e["source"]) && exists(&e["target"])).collect()
    }

    /// Answers a request for a path with its query, as status and body.
    pub fn answer(&self, target: &str) -> (u16, Value) {
        if let Some((_, status)) = self.failing.iter().find(|(p, _)| target.starts_with(p.as_str())) {
            return (*status, json!({ "error": "Internal server error" }));
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let get = |name: &str| {
            query.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name)).map(|(_, v)| v.to_string())
        };
        let number = |name: &str, default: usize| get(name).and_then(|v| v.parse().ok()).unwrap_or(default);
        let not_found = (404, json!({ "error": "Not found" }));
        let brief = |id: u64| {
            let p = self.papers.iter().find(|p| p["id"] == json!(id)).unwrap();
            json!({ "id": id, "title": p["title"], "url": p["url"], "published_date": p["published_date"], "conference": p["conference"] })
        };
        match path {
            "/api/papers" => {
                let (limit, offset) = (number("limit", 30).clamp(1, 1000), number("offset", 0));
                let mut all: Vec<&Value> = self.papers.iter().collect();
                all.sort_by(|a, b| {
                    let key = |p: &Value| (p["published_date"].as_str().map(String::from), p["id"].as_u64());
                    key(b).cmp(&key(a))
                });
                let page: Vec<&Value> = all.iter().skip(offset).take(limit).copied().collect();
                (
                    200,
                    json!({ "papers": page, "pagination": {
                        "total": all.len(), "limit": limit, "offset": offset, "hasMore": offset + limit < all.len()
                    }}),
                )
            }
            "/api/papers/tags" => (200, json!(self.tags)),
            "/api/relations/history" => {
                let (limit, offset) = (number("limit", 50).clamp(1, 200), number("offset", 0));
                (200, json!(self.edits.iter().rev().skip(offset).take(limit).collect::<Vec<_>>()))
            }
            "/api/relations" => {
                let id = number("paper", 0) as u64;
                let of = |e: &&Value| e["source"] == json!(id) || e["target"] == json!(id);
                let list: Vec<Value> = self
                    .standing()
                    .into_iter()
                    .filter(of)
                    .map(|e| {
                        let out = e["source"] == json!(id);
                        let other = if out { &e["target"] } else { &e["source"] };
                        json!({
                            "id": e["relation"], "source_id": e["source"], "kind": e["kind"], "target_id": e["target"],
                            "evidence": e["evidence"], "note": e["note"], "username": e["username"],
                            "created_at": e["created_at"], "direction": if out { "out" } else { "in" },
                            "other": brief(other.as_u64().unwrap())
                        })
                    })
                    .collect();
                (200, json!({ "relations": list }))
            }
            "/api/open-problems" => {
                let concerns: Vec<Value> = self
                    .comments
                    .iter()
                    .flat_map(|(id, list)| list.as_array().unwrap().iter().map(move |c| (*id, c)))
                    .filter(|(_, c)| c["replies"].as_array().unwrap().is_empty())
                    .filter(|(_, c)| ["question", "correctness"].contains(&c["kind"].as_str().unwrap_or("")))
                    .map(|(id, c)| {
                        json!({
                            "comment_id": c["id"], "kind": c["kind"], "anchor": c["anchor"], "content": c["content"],
                            "username": c["username"], "created_at": c["created_at"], "paper": brief(id)
                        })
                    })
                    .collect();
                let n = concerns.len();
                (200, json!({ "broken": [], "concerns": concerns, "total": { "broken": 0, "concerns": n } }))
            }
            _ => {
                let id = path.strip_prefix("/api/papers/").and_then(|r| r.strip_suffix("/comments"));
                match id.and_then(|id| id.parse::<u64>().ok()) {
                    Some(id) if self.papers.iter().any(|p| p["id"] == json!(id)) => {
                        (200, self.comments.get(&id).cloned().unwrap_or(json!([])))
                    }
                    _ => not_found,
                }
            }
        }
    }
}

/// Serves a site over HTTP on this machine, and returns its origin. The
/// site can be changed while it is being served.
pub fn serve(site: std::sync::Arc<std::sync::Mutex<Site>>) -> String {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let first = lines.next().and_then(Result::ok).unwrap_or_default();
            // The rest of the head; these requests have no body.
            for l in lines.map_while(Result::ok) {
                if l.is_empty() {
                    break;
                }
            }
            let target = first.split(' ').nth(1).unwrap_or("/").to_string();
            let (status, body) = site.lock().unwrap().answer(&target);
            let body = body.to_string();
            let mut stream = stream;
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Status\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    origin
}
