//! The workspace: an ordinary folder on disk.
//!
//! Kurt works on the files of one folder (papers, LaTeX sources, proofs,
//! protocol descriptions) and keeps everything it derives (builds, analysis
//! caches, the trash) in its own data directory, so the folder stays what
//! it was: something that fits under Git and that other tools can use.

use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

use kurt_tex::encoding::{self, Encoding};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::error::ApiError;

#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    /// Relative to the workspace, with `/` separators.
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// Seconds since the epoch.
    pub modified: u64,
}

#[derive(Debug)]
pub struct Workspace {
    root: PathBuf,
    data: PathBuf,
}

/// Directories that are never listed.
const SKIP_DIRS: [&str; 12] = [
    "node_modules",
    "target",
    "build",
    "dist",
    "__pycache__",
    "_build",
    "venv",
    "out",
    "auto",
    "_minted",
    "svg-inkscape",
    "lake-packages",
];

/// LaTeX by-products, hidden from listings.
const SKIP_EXT: [&str; 22] = [
    "aux",
    "log",
    "out",
    "toc",
    "lof",
    "lot",
    "fls",
    "fdb_latexmk",
    "bbl",
    "blg",
    "bcf",
    "nav",
    "snm",
    "vrb",
    "xdv",
    "run.xml",
    "synctex.gz",
    "synctex",
    "idx",
    "ilg",
    "ind",
    "vo",
];

const MAX_ENTRIES: usize = 6000;
const MAX_DEPTH: usize = 8;

pub fn version_of(meta: &std::fs::Metadata) -> String {
    let m = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{m:x}-{:x}", meta.len())
}

fn modified_secs(meta: &std::fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

/// Checks a workspace-relative path: `/`-separated, no `..`, not absolute.
pub fn clean(rel: &str) -> Result<String, ApiError> {
    if rel.contains(['\\', '\0']) {
        return Err(ApiError::BadRequest(format!("`{rel}` is not a valid path")));
    }
    let mut parts: Vec<&str> = Vec::new();
    for p in rel.split('/') {
        match p {
            "" | "." => {}
            ".." => return Err(ApiError::BadRequest("paths may not leave the workspace".into())),
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    // Drive prefixes and absolute paths never come out of the join above,
    // but check with the platform's own parser as well.
    if Path::new(&joined).components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(ApiError::BadRequest(format!("`{rel}` is not a valid path")));
    }
    Ok(joined)
}

impl Workspace {
    pub fn open(root: &Path, data: &Path) -> std::io::Result<Workspace> {
        std::fs::create_dir_all(root)?;
        std::fs::create_dir_all(data)?;
        Ok(Workspace { root: root.canonicalize()?, data: data.to_path_buf() })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn name(&self) -> String {
        self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "workspace".into())
    }

    /// The absolute path of a workspace-relative one.
    pub fn resolve(&self, rel: &str) -> Result<PathBuf, ApiError> {
        let rel = clean(rel)?;
        Ok(if rel.is_empty() { self.root.clone() } else { self.root.join(rel) })
    }

    /// The workspace-relative path of an absolute one inside the workspace.
    pub fn relative(&self, abs: &Path) -> Option<String> {
        let abs = abs.canonicalize().unwrap_or_else(|_| {
            // `dir/./file.tex`, as SyncTeX reports it.
            abs.components().filter(|c| !matches!(c, Component::CurDir)).collect()
        });
        let rel = abs.strip_prefix(&self.root).ok()?;
        Some(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
    }

    pub fn read_text(&self, rel: &str) -> Option<String> {
        encoding::read(&self.resolve(rel).ok()?).ok()
    }

    /// Every file and directory, depth first, directories before files.
    pub fn list(&self) -> (Vec<Entry>, bool) {
        let mut out = Vec::new();
        let mut truncated = false;
        self.walk(&self.root, "", 0, &mut out, &mut truncated);
        (out, truncated)
    }

    /// The `.tex` files directly in `dir`.
    pub fn tex_files_in(&self, dir: &str) -> Vec<String> {
        let Ok(abs) = self.resolve(dir) else { return Vec::new() };
        let Ok(rd) = std::fs::read_dir(abs) else { return Vec::new() };
        let mut out: Vec<String> = rd
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (name.ends_with(".tex") && !name.starts_with('.'))
                    .then(|| if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") })
            })
            .collect();
        out.sort();
        out
    }

    fn walk(&self, dir: &Path, prefix: &str, depth: usize, out: &mut Vec<Entry>, truncated: &mut bool) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut items: Vec<(String, std::fs::Metadata)> = rd
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                // Follow links: a linked figure directory is part of the paper.
                let meta = std::fs::metadata(e.path()).ok()?;
                Some((name, meta))
            })
            .filter(|(name, meta)| {
                if name.starts_with('.') {
                    return false;
                }
                if meta.is_dir() {
                    !SKIP_DIRS.contains(&name.as_str())
                } else {
                    !SKIP_EXT.iter().any(|x| name.ends_with(&format!(".{x}")))
                }
            })
            .collect();
        items.sort_by(|a, b| b.1.is_dir().cmp(&a.1.is_dir()).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        for (name, meta) in items {
            if out.len() >= MAX_ENTRIES {
                *truncated = true;
                return;
            }
            let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            let is_dir = meta.is_dir();
            out.push(Entry { path: path.clone(), dir: is_dir, size: meta.len(), modified: modified_secs(&meta) });
            if is_dir {
                if depth + 1 < MAX_DEPTH {
                    self.walk(&dir.join(&name), &path, depth + 1, out, truncated);
                } else {
                    *truncated = true;
                }
            }
        }
    }

    /// A name in `dir` that does not exist yet: `name.ext`, `name 2.ext`...
    pub fn free_name(&self, dir: &str, name: &str) -> Result<String, ApiError> {
        let name: String = name
            .chars()
            .map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c })
            .collect::<String>()
            .trim_matches(['.', ' '])
            .to_string();
        let name = if name.is_empty() { "untitled".to_string() } else { name };
        let dir = clean(dir)?;
        let abs = self.resolve(&dir)?;
        let free = first_free(&name, |n| abs.join(n).exists())
            .ok_or_else(|| ApiError::Internal("no free file name".into()))?;
        Ok(if dir.is_empty() { free } else { format!("{dir}/{free}") })
    }

    /// Where the build of the document rooted at `root_rel` goes.
    pub fn build_dir(&self, root_rel: &str) -> PathBuf {
        let mut h = Sha256::new();
        h.update(self.root.to_string_lossy().as_bytes());
        h.update(b"\0");
        h.update(root_rel.as_bytes());
        self.data.join("build").join(&hex(&h.finalize())[..16])
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.data.join("cache")
    }

    /// Moves a file or directory to Kurt's trash; nothing is deleted.
    pub fn trash(&self, rel: &str) -> Result<PathBuf, ApiError> {
        let rel = clean(rel)?;
        if rel.is_empty() {
            return Err(ApiError::BadRequest("the workspace itself cannot be removed".into()));
        }
        let from = self.resolve(&rel)?;
        if !from.exists() {
            return Err(ApiError::NotFound(format!("no `{rel}`")));
        }
        let trash = self.data.join("trash");
        std::fs::create_dir_all(&trash).map_err(ApiError::internal)?;
        let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let name = rel.replace('/', "__");
        let mut to = trash.join(format!("{stamp}-{name}"));
        let mut n = 1;
        while to.exists() {
            n += 1;
            to = trash.join(format!("{stamp}-{n}-{name}"));
        }
        // A rename works within one file system; copy otherwise.
        if std::fs::rename(&from, &to).is_err() {
            copy_tree(&from, &to).map_err(ApiError::internal)?;
            if from.is_dir() {
                std::fs::remove_dir_all(&from).map_err(ApiError::internal)?;
            } else {
                std::fs::remove_file(&from).map_err(ApiError::internal)?;
            }
        }
        Ok(to)
    }
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// `name`, or the first of `name 2.ext`, `name 3.ext`... that is not taken.
pub fn first_free(name: &str, taken: impl Fn(&str) -> bool) -> Option<String> {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    let numbered = (2..1000).map(|n| format!("{stem} {n}{ext}"));
    std::iter::once(name.to_string()).chain(numbered).find(|n| !taken(n))
}

/// The turn to write. It is taken before a file is read that is to be
/// written again, so that nothing written through Kurt gets lost in between.
#[derive(Debug)]
pub struct Turn {
    _held: MutexGuard<'static, ()>,
}

pub fn turn() -> Turn {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    Turn { _held: ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner) }
}

impl Turn {
    /// Writes a file and says which version it is now.
    pub fn write(&self, abs: &Path, bytes: &[u8]) -> std::io::Result<String> {
        write(abs, bytes)
    }

    /// Writes a text in the encoding its file has. A character that this one
    /// lacks makes the file UTF-8.
    pub fn write_text(&self, abs: &Path, text: &str, e: Encoding) -> std::io::Result<Written> {
        match encoding::encode(text, e) {
            Ok(bytes) => Ok(Written { version: write(abs, &bytes)?, encoding: e.name(), lacked: None }),
            Err(c) => {
                let version = write(abs, text.as_bytes())?;
                Ok(Written { version, encoding: Encoding::Utf8.name(), lacked: Some(c) })
            }
        }
    }
}

/// A text as it is on disk now.
#[derive(Clone, Debug, Serialize)]
pub struct Written {
    pub version: String,
    pub encoding: &'static str,
    /// The character that made the file change its encoding.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lacked: Option<char>,
}

/// Writes beside the file and renames, so that a crash never leaves half of
/// it. A link stays a link: what it leads to is written, as when a `.bib`
/// file is shared by several papers.
fn write(abs: &Path, bytes: &[u8]) -> std::io::Result<String> {
    if let Some(parent) = abs.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let abs = &abs.canonicalize().unwrap_or_else(|_| abs.to_path_buf());
    let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = abs.with_file_name(format!(".{name}.{}.kurt-tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    // Starting from a copy keeps the permissions and, on a Mac, the tags and
    // comments of the Finder. A file that is protected stays as it is.
    let copied = if abs.is_file() { std::fs::copy(abs, &tmp).map(|_| ()) } else { Ok(()) };
    let put = || {
        std::fs::write(&tmp, bytes)?;
        let version = version_of(&std::fs::metadata(&tmp)?);
        std::fs::rename(&tmp, abs)?;
        Ok(version)
    };
    copied.and_then(|()| put()).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex(&h.finalize())
}

/// The example bundled with Kurt: a short paper with a correct theorem, a
/// false one, a game-hopping proof and a protocol.
pub const EXAMPLE: [(&str, &[u8]); 5] = [
    ("paper.tex", include_bytes!("../../../examples/desk/paper.tex")),
    ("refs.bib", include_bytes!("../../../examples/desk/refs.bib")),
    ("paper.pdf", include_bytes!("../../../examples/desk/paper.pdf")),
    ("hiding.hop", include_bytes!("../../../examples/desk/hiding.hop")),
    ("handshake.anb", include_bytes!("../../../examples/desk/handshake.anb")),
];

/// Starting points for new files, by extension or name.
pub fn template(kind: &str, title: &str) -> Option<String> {
    Some(match kind {
        "paper" | "tex" => format!(
            r"\documentclass[11pt]{{article}}
\usepackage[margin=1.15in]{{geometry}}
\usepackage{{amsmath,amssymb,amsthm}}
\usepackage{{hyperref}}
\usepackage[capitalise]{{cleveref}}

\newtheorem{{theorem}}{{Theorem}}[section]
\newtheorem{{lemma}}[theorem]{{Lemma}}
\newtheorem{{corollary}}[theorem]{{Corollary}}
\theoremstyle{{definition}}
\newtheorem{{definition}}[theorem]{{Definition}}
\newtheorem{{construction}}[theorem]{{Construction}}

\newcommand{{\bits}}{{\{{0,1\}}}}
\newcommand{{\secpar}}{{\lambda}}
\newcommand{{\negl}}{{\mathsf{{negl}}}}
\newcommand{{\adv}}{{\mathcal{{A}}}}

\title{{{title}}}
\author{{}}
\date{{}}

\begin{{document}}
\maketitle

\begin{{abstract}}

\end{{abstract}}

\section{{Introduction}}

\section{{Preliminaries}}

\begin{{definition}}[One-way function]\label{{def:owf}}
A polynomial-time computable $f\colon \bits^* \to \bits^*$ is \emph{{one-way}} if
for every PPT adversary $\adv$,
\[
  \Pr_{{x \gets \bits^n}}\bigl[ f(\adv(1^n, f(x))) = f(x) \bigr] \le \negl(n).
\]
\end{{definition}}

\section{{Results}}

\begin{{theorem}}\label{{thm:main}}

\end{{theorem}}
\begin{{proof}}

\end{{proof}}

\end{{document}}
"
        ),
        "hop" => format!(
            r#"# A proof by a sequence of games. Kurt chains the hops, adds the bounds
# exactly and compares the total with the claim.

proof {name} {{
  title "{title}"
  adversary A
  assume DDH

  game G0 "the real experiment"
  game G1 "..."

  hop G0 -> G1 : reduction DDH by B "B embeds its challenge"

  final G1 = 1/2
  advantage = |Pr[G0] - 1/2|
  claim Adv[DDH](B)
}}
"#,
            name = symbol(title)
        ),
        "anb" => format!(
            r#"# A protocol in Alice-and-Bob notation. Kurt compiles it to ProVerif,
# Tamarin and Verifpal models with dishonest participants.

protocol {name} {{
  title "{title}"
  roles A, B
  A knows skA, pk(skB)
  B knows skB, pk(skA)

  A -> B : aenc(<na, A>, pk(skB))
  B -> A : aenc(<na, nb, B>, pk(skA))
  A -> B : aenc(nb, pk(skB))

  secret nb of A, B
  authenticate A -> B on na
  authenticate B -> A on nb
}}
"#,
            name = symbol(title)
        ),
        "bib" => "% BibTeX entries.\n".to_string(),
        other => kurt_formal::templates::template(tool_for_extension(other)?).map(|(_, text)| text.to_string())?,
    })
}

fn symbol(title: &str) -> String {
    let s: String = title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    if s.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) { s } else { format!("p_{s}") }
}

/// The formal tool that checks files with this extension.
pub fn tool_for_extension(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "v" => "coq",
        "lean" => "lean",
        "thy" => "isabelle",
        "ec" => "easycrypt",
        "pv" => "proverif",
        "spthy" => "tamarin",
        "vp" => "verifpal",
        "smt2" => "z3",
        "fst" => "fstar",
        "ocv" | "cv" => "cryptoverif",
        "sp" => "squirrel",
        "dps" => "deepsec",
        "maude" => "maude",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside() {
        assert_eq!(clean("a/./b//c.tex").unwrap(), "a/b/c.tex");
        assert_eq!(clean("").unwrap(), "");
        assert!(clean("../x").is_err());
        assert!(clean("a/../../x").is_err());
        assert!(clean("a\\b").is_err());
        assert_eq!(clean("/etc/passwd").unwrap(), "etc/passwd");
    }

    #[test]
    fn a_file_is_replaced_and_nothing_around_it() {
        let dir = tempfile::tempdir().unwrap();
        let (file, linked) = (dir.path().join("shared/refs.bib"), dir.path().join("paper/refs.bib"));
        turn().write(&file, b"one").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |m| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(m)).unwrap();
            mode(0o664);
            std::fs::create_dir_all(linked.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink("../shared/refs.bib", &linked).unwrap();
            turn().write(&linked, b"two").unwrap();
            assert!(std::fs::symlink_metadata(&linked).unwrap().is_symlink());
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o664);
        }
        #[cfg(not(unix))]
        turn().write(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "no temporary file stays");
    }

    #[test]
    fn listing_and_trash() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ws");
        let ws = Workspace::open(&root, &dir.path().join("data")).unwrap();
        std::fs::create_dir_all(root.join("sec")).unwrap();
        std::fs::write(root.join("main.tex"), "x").unwrap();
        std::fs::write(root.join("main.aux"), "x").unwrap();
        std::fs::write(root.join(".hidden"), "x").unwrap();
        std::fs::write(root.join("sec/a.tex"), "xy").unwrap();
        std::fs::create_dir_all(root.join("node_modules/x")).unwrap();
        let (entries, truncated) = ws.list();
        assert!(!truncated);
        let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["sec", "sec/a.tex", "main.tex"]);
        assert_eq!(ws.free_name("", "main.tex").unwrap(), "main 2.tex");
        assert_eq!(ws.free_name("sec", "b.tex").unwrap(), "sec/b.tex");
        assert_eq!(ws.tex_files_in("sec"), vec!["sec/a.tex"]);
        assert_eq!(ws.relative(&root.join("sec/./a.tex")).as_deref(), Some("sec/a.tex"));

        let gone = ws.trash("sec").unwrap();
        assert!(!root.join("sec").exists());
        assert!(gone.join("a.tex").is_file());
        assert!(ws.trash("").is_err());
        assert_ne!(ws.build_dir("main.tex"), ws.build_dir("other.tex"));
    }

    #[test]
    fn templates_are_valid() {
        let hop = template("hop", "My proof").unwrap();
        assert!(hop.contains("proof my_proof {"));
        assert!(template("paper", "T").unwrap().contains("\\title{T}"));
        assert!(template("v", "x").unwrap().contains("Theorem"));
        assert!(template("xyz", "x").is_none());
    }
}
