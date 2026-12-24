//! Citing a paper of the library in the document being written: its entry
//! goes into the document's bibliography, once, and the reader gets the key.

use axum::Json;
use axum::extract::State;
use kurt_corpus::{Paper, bibtex, normalize};
use kurt_tex::bib::{self, BibItem};
use kurt_tex::doc::{dir_of, join_path};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};

#[derive(Debug, Deserialize)]
pub struct CiteBody {
    /// The paper, by its corpus id.
    id: String,
    /// The document: its root, any file of it, or a `.bib` file.
    path: String,
    /// The editor's buffer, when it differs from the file on disk.
    #[serde(default)]
    text: Option<String>,
}

/// Lines the document still needs. They are given to the editor rather than
/// written, so that they can be undone like anything typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Insert {
    pub file: String,
    /// The 1-based line the text goes in front of.
    pub line: usize,
    pub text: String,
}

/// Whether a bibliography already has the paper, whatever its key there.
fn is_entry_of(item: &BibItem, p: &Paper) -> bool {
    let all = format!("{} {}", item.text, item.url);
    let eprint = normalize::parse_eprint(&item.url).or_else(|| normalize::eprint_from_text(&all));
    if let (Some(a), Some(b)) = (&eprint, &p.eprint) {
        return a == b;
    }
    let arxiv = normalize::arxiv_from_text(&all);
    if arxiv.is_some() && arxiv == p.arxiv {
        return true;
    }
    let doi = normalize::doi_from_text(&all).map(|d| d.to_lowercase());
    if doi.is_some() && doi == p.doi.as_ref().map(|d| d.to_lowercase()) {
        return true;
    }
    let title = normalize::title_key(&item.title);
    !title.is_empty() && title == normalize::title_key(&p.title)
}

/// The first line on which `needle` occurs outside a comment.
fn line_of(text: &str, needle: &str) -> Option<usize> {
    text.lines().position(|l| l.find(needle).is_some_and(|at| !l[..at].contains('%') || l[..at].contains("\\%")))
}

pub async fn cite(State(s): State<Shared>, Json(b): Json<CiteBody>) -> ApiResult<Value> {
    let path = crate::workspace::clean(&b.path)?;
    blocking(move || {
        let p = {
            let c = s.corpus.read().map_err(ApiError::internal)?;
            c.get(&b.id).cloned().ok_or_else(|| ApiError::NotFound(format!("no corpus paper `{}`", b.id)))?
        };
        let load = |f: &str| match &b.text {
            Some(t) if f == path => Some(t.clone()),
            _ => s.workspace.read_text(f),
        };
        let answer = |key: &str, file: Option<&str>, added: bool, inserts: Vec<Insert>| {
            Ok(Json(json!({
                "key": key, "command": format!("\\cite{{{key}}}"), "file": file, "added": added, "inserts": inserts,
            })))
        };
        if path.ends_with(".bib") {
            let items = bib::parse(&load(&path).unwrap_or_default());
            if let Some(i) = items.iter().find(|i| is_entry_of(i, &p)) {
                return answer(&i.key, Some(&path), false, Vec::new());
            }
            let key = bibtex::suggest_key(&p, |k| items.iter().any(|i| i.key == k));
            append(&s, &path, &bibtex::entry(&p, &key))?;
            return answer(&key, Some(&path), true, Vec::new());
        }
        if !path.ends_with(".tex") {
            return Err(ApiError::BadRequest("open the LaTeX document to cite the paper in".into()));
        }

        let text = load(&path).ok_or_else(|| ApiError::NotFound(format!("no file `{path}`")))?;
        let root = kurt_tex::find_root(&path, &text, &|dir| s.workspace.tex_files_in(dir), &load);
        let root_text = if root == path { text } else { load(&root).unwrap_or(text) };
        let doc = kurt_tex::parse(&root, &root_text, &load);
        let dir = dir_of(&root).to_string();
        let files: Vec<String> = doc.bib_files.iter().filter_map(|f| join_path(&dir, f)).collect();
        if let Some(i) = doc.bibliography.iter().find(|i| is_entry_of(i, &p)) {
            return answer(&i.key, files.first().map(String::as_str), false, Vec::new());
        }
        let key = bibtex::suggest_key(&p, |k| doc.bibliography.iter().any(|i| i.key == k));

        // A bibliography kept by hand: the item goes to its end.
        if files.is_empty()
            && let Some((file, line)) =
                doc.files.iter().find_map(|f| Some((f.clone(), line_of(&load(f)?, "\\end{thebibliography}")? + 1)))
        {
            let text = format!("\\bibitem{{{key}}}\n{}\n\n", item(&p));
            return answer(&key, None, true, vec![Insert { file, line, text }]);
        }
        if let Some(file) = files.iter().find(|f| s.workspace.read_text(f).is_some()).or(files.first()) {
            append(&s, file, &bibtex::entry(&p, &key))?;
            return answer(&key, Some(file), true, Vec::new());
        }

        // No bibliography yet: a file beside the document, and the lines
        // that bring it in.
        let file = join_path(&dir, "refs.bib").unwrap_or_else(|| "refs.bib".into());
        append(&s, &file, &bibtex::entry(&p, &key))?;
        let mut inserts = Vec::new();
        let mut put = |before: &str, text: &str| {
            if let Some(line) = line_of(&root_text, before) {
                inserts.push(Insert { file: root.clone(), line: line + 1, text: text.into() });
            }
        };
        if doc.packages.iter().any(|x| x == "biblatex") {
            put("\\begin{document}", "\\addbibresource{refs.bib}\n");
            put("\\end{document}", "\\printbibliography\n");
        } else {
            put("\\end{document}", "\\bibliographystyle{alpha}\n\\bibliography{refs}\n");
        }
        answer(&key, Some(&file), true, inserts)
    })
    .await
}

/// The paper as an item of a hand-written bibliography.
fn item(p: &Paper) -> String {
    let mut parts = Vec::new();
    if !p.authors.is_empty() {
        parts.push(p.authors.join(", "));
    }
    parts.push(p.title.clone());
    match (&p.venue, p.year()) {
        (Some(v), Some(y)) if !v.contains(&y.to_string()) => parts.push(format!("{v}, {y}")),
        (Some(v), _) => parts.push(v.clone()),
        (None, Some(y)) => parts.push(y.to_string()),
        _ => {}
    }
    let mut out = parts.iter().map(|x| x.trim_end_matches('.')).collect::<Vec<_>>().join(". ") + ".";
    if let Some(e) = &p.eprint {
        out.push_str(&format!(" Cryptology ePrint Archive, Paper {e}."));
    } else if let Some(u) = &p.url {
        out.push_str(&format!(" \\url{{{u}}}"));
    }
    out
}

/// Adds an entry at the end of a `.bib` file, creating it when needed.
fn append(s: &Shared, rel: &str, entry: &str) -> Result<(), ApiError> {
    let abs = s.workspace.resolve(rel)?;
    let mut text = match std::fs::read_to_string(&abs) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        // Never rewrite a file that could not be read as text.
        Err(e) => return Err(ApiError::BadRequest(format!("`{rel}` cannot be added to: {e}"))),
    };
    if !text.is_empty() {
        text.truncate(text.trim_end().len());
        text.push_str("\n\n");
    }
    text.push_str(entry.trim());
    text.push('\n');
    crate::workspace::write_atomically(&abs, text.as_bytes()).map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_recognised_under_any_key() {
        let p = Paper {
            title: "PLONK: Permutations over Lagrange-bases".into(),
            eprint: Some("2019/953".into()),
            doi: Some("10.1000/xyz".into()),
            ..Paper::default()
        };
        let items = bib::parse(
            "@misc{a, title={Plonk: permutations over {L}agrange-bases}}
             @misc{b, title={X}, howpublished={Cryptology {ePrint} Archive, Paper 2019/953}}
             @misc{c, title={X}, url={https://eprint.iacr.org/2019/953.pdf}}
             @misc{d, title={X}, doi={10.1000/XYZ}}
             @misc{e, title={Another paper}}
             @misc{f, title={PLONK: Permutations over Lagrange-bases}, url={https://eprint.iacr.org/2020/1}}",
        );
        let same: Vec<&str> = items.iter().filter(|i| is_entry_of(i, &p)).map(|i| i.key.as_str()).collect();
        assert_eq!(same, ["a", "b", "c", "d"]);
    }

    #[test]
    fn comments_do_not_count() {
        let t = "\\begin{document}\n% \\end{document}\nhi 5\\% \\end{document}\n";
        assert_eq!(line_of(t, "\\end{document}"), Some(2));
        assert_eq!(line_of(t, "\\end{thebibliography}"), None);
    }
}
