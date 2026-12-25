//! # kurt-kb
//!
//! The knowledge base: concepts (`kb/concepts/*.toml`), the bibliography
//! (`kb/refs.toml`), Kurt Logic rules (`kb/rules/*.kl`), advice templates
//! (`kb/advice.toml`) and hypothesis profiles (`kb/profiles.toml`). The files
//! are embedded at compile time; extra rule and concept files can be layered
//! on top at runtime.
//!
//! Loading also generates the facts `kind(C, K)`, `tagged(C, T)` and
//! `in_world(C, W)` from concept metadata so that rules can refer to them.

pub mod advice;
pub mod card;
pub mod concepts;
pub mod evidence;
pub mod lexicon;
pub mod lint;
pub mod maps;
pub mod nl;
pub mod reason;
pub mod refs;
pub mod verdict;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use kurt_kernel::{Certificate, CheckError, Checked, Status, Term, Theory};
use kurt_logic::{Annotations, Clause, ClauseKind, Diagnostic, EngineError, Limits, Model, Pos, Program};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};

pub use advice::{AdviceTemplate, Severity, Words};
pub use concepts::{Concept, Kind, Refines};
pub use lexicon::{AliasClash, Lexicon, Mention, normalize};
pub use refs::{Link, Reference};

#[derive(RustEmbed)]
#[folder = "../../kb/"]
#[include = "*.toml"]
#[include = "**/*.toml"]
#[include = "**/*.kl"]
struct EmbeddedKb;

/// A source file of the knowledge base, kept for display and linting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceFile {
    pub path: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub description: String,
    pub hypotheses: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum KbError {
    #[error("{0}: {1}")]
    Toml(String, String),
    #[error("{0}")]
    Logic(#[from] Diagnostic),
    #[error("saturating the knowledge base failed: {0}")]
    Engine(#[from] EngineError),
    #[error("concept `{0}` is defined twice ({1} and {2})")]
    DuplicateConcept(String, String, String),
    #[error("concept id `{0}` in {1} is not a valid symbol")]
    BadConceptId(String, String),
    #[error("reading {0}: {1}")]
    Io(String, String),
}

/// The loaded and saturated knowledge base.
#[derive(Debug)]
pub struct KnowledgeBase {
    theory: Arc<Theory>,
    base: Arc<Model>,
    concepts: Vec<Concept>,
    concept_index: HashMap<String, usize>,
    refs: BTreeMap<String, Reference>,
    advice: BTreeMap<String, AdviceTemplate>,
    profiles: BTreeMap<String, Profile>,
    lexicon: Lexicon,
    alias_clashes: Vec<AliasClash>,
    sources: Vec<SourceFile>,
}

impl KnowledgeBase {
    /// Loads the embedded knowledge base.
    pub fn load() -> Result<KnowledgeBase, KbError> {
        Self::from_sources(embedded_sources())
    }

    /// Loads the embedded knowledge base plus every `.kl` and `.toml` file
    /// under `dir` (concept files must contain `[[concept]]` tables).
    pub fn load_with_extra(dir: &Path) -> Result<KnowledgeBase, KbError> {
        let mut files = embedded_sources();
        let mut extra = Vec::new();
        collect_dir(dir, dir, &mut extra)?;
        extra.sort_by(|a: &SourceFile, b| a.path.cmp(&b.path));
        files.extend(extra);
        Self::from_sources(files)
    }

    /// Builds a knowledge base from explicit sources. Paths decide the role
    /// of each file: `*.kl` are rules, `refs.toml`, `advice.toml` and
    /// `profiles.toml` are special, and any other `*.toml` holds concepts.
    pub fn from_sources(files: Vec<SourceFile>) -> Result<KnowledgeBase, KbError> {
        let mut concepts: Vec<Concept> = Vec::new();
        let mut concept_index: HashMap<String, usize> = HashMap::new();
        let mut refs = BTreeMap::new();
        let mut advice = BTreeMap::new();
        let mut profiles = BTreeMap::new();
        let mut program = Program::default();

        for f in &files {
            let name = f.path.rsplit('/').next().unwrap_or(&f.path);
            if f.path.ends_with(".kl") {
                program.add_file(&f.path, &f.text)?;
            } else if name == "refs.toml" {
                let table: BTreeMap<String, Reference> =
                    toml::from_str(&f.text).map_err(|e| KbError::Toml(f.path.clone(), e.to_string()))?;
                for (k, mut r) in table {
                    r.key = k.clone();
                    refs.insert(k, r);
                }
            } else if name == "advice.toml" {
                let table: BTreeMap<String, AdviceTemplate> =
                    toml::from_str(&f.text).map_err(|e| KbError::Toml(f.path.clone(), e.to_string()))?;
                for (k, mut a) in table {
                    a.key = k.clone();
                    advice.insert(k, a);
                }
            } else if name == "profiles.toml" {
                let table: BTreeMap<String, Profile> =
                    toml::from_str(&f.text).map_err(|e| KbError::Toml(f.path.clone(), e.to_string()))?;
                for (k, mut p) in table {
                    p.id = k.clone();
                    profiles.insert(k, p);
                }
            } else if f.path.ends_with(".toml") {
                let file: concepts::ConceptFile =
                    toml::from_str(&f.text).map_err(|e| KbError::Toml(f.path.clone(), e.to_string()))?;
                for mut c in file.concept {
                    if !kurt_kernel::is_symbol_name(&c.id) {
                        return Err(KbError::BadConceptId(c.id, f.path.clone()));
                    }
                    c.source = f.path.clone();
                    if let Some(&prev) = concept_index.get(&c.id) {
                        return Err(KbError::DuplicateConcept(c.id, concepts[prev].source.clone(), f.path.clone()));
                    }
                    concept_index.insert(c.id.clone(), concepts.len());
                    concepts.push(c);
                }
            }
        }

        // Generated facts from concept metadata.
        for c in &concepts {
            let meta = Annotations { status: Some(Status::Definition), ..Annotations::default() };
            let mut push = |atom: Term| {
                program.clauses.push((
                    c.source.clone(),
                    Clause { kind: ClauseKind::Fact { atom }, ann: meta.clone(), pos: Pos { line: 0, col: 0 } },
                ));
            };
            let id = Term::sym(&c.id);
            push(Term::app("kind", vec![id.clone(), Term::sym(c.kind.as_str())]));
            let tags: std::collections::BTreeSet<String> = c.tags.iter().map(|t| concepts::tag_symbol(t)).collect();
            for sym in tags {
                if kurt_kernel::is_symbol_name(&sym) {
                    push(Term::app("tagged", vec![id.clone(), Term::sym(&sym)]));
                }
            }
            if let Some(w) = &c.world
                && kurt_kernel::is_symbol_name(w)
            {
                push(Term::app("in_world", vec![id.clone(), Term::sym(w)]));
            }
        }

        let theory = Arc::new(program.into_theory()?);
        let base = Arc::new(Model::saturate(Arc::clone(&theory), Limits::default())?);
        let (lexicon, alias_clashes) = Lexicon::build(&concepts);

        Ok(KnowledgeBase {
            theory,
            base,
            concepts,
            concept_index,
            refs,
            advice,
            profiles,
            lexicon,
            alias_clashes,
            sources: files,
        })
    }

    pub fn theory(&self) -> &Arc<Theory> {
        &self.theory
    }

    /// The saturated model of the theory without hypotheses.
    pub fn base(&self) -> &Arc<Model> {
        &self.base
    }

    pub fn concepts(&self) -> &[Concept] {
        &self.concepts
    }

    pub fn concept(&self, id: &str) -> Option<&Concept> {
        self.concept_index.get(id).map(|&i| &self.concepts[i])
    }

    /// Concepts whose id, name, alias or acronym fits what was typed, best
    /// first: the id or name itself, then an alias or acronym, then names
    /// and words that begin with it, then names that contain it.
    pub fn search_concepts(&self, typed: &str) -> Vec<&Concept> {
        let needle = typed.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u32, &Concept)> = self
            .concepts
            .iter()
            .filter_map(|c| {
                let name = c.name.to_lowercase();
                let mut score = if c.id == needle || name == needle {
                    100
                } else if name.starts_with(&needle) {
                    70
                } else if name.split([' ', '-', '(']).any(|w| w.starts_with(&needle)) {
                    50
                } else if name.contains(&needle) {
                    30
                } else {
                    0
                };
                for form in c.aliases.iter().chain(c.acronyms.iter()).map(|a| a.to_lowercase()) {
                    let s = if form == needle {
                        95
                    } else if form.starts_with(&needle) {
                        60
                    } else if needle.len() >= 3 && form.contains(&needle) {
                        25
                    } else {
                        0
                    };
                    score = score.max(s);
                }
                (score > 0).then_some((score, c))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.name.len().cmp(&b.1.name.len())));
        found.into_iter().map(|(_, c)| c).collect()
    }

    /// The display name of a term: the concept name for concept symbols, the
    /// string for string literals, the pretty-printed term otherwise.
    pub fn display(&self, t: &Term) -> String {
        match t {
            Term::Sym(s) => self.concept(s).map(|c| c.name.clone()).unwrap_or_else(|| s.to_string()),
            Term::Str(s) => s.to_string(),
            Term::App(f, args) if f.as_ref() == "and" => {
                args.iter().map(|a| self.display(a)).collect::<Vec<_>>().join(" + ")
            }
            other => other.pretty(),
        }
    }

    pub fn refs(&self) -> &BTreeMap<String, Reference> {
        &self.refs
    }

    pub fn reference(&self, key: &str) -> Option<&Reference> {
        self.refs.get(key)
    }

    pub fn advice_templates(&self) -> &BTreeMap<String, AdviceTemplate> {
        &self.advice
    }

    pub fn profiles(&self) -> &BTreeMap<String, Profile> {
        &self.profiles
    }

    pub fn lexicon(&self) -> &Lexicon {
        &self.lexicon
    }

    pub fn alias_clashes(&self) -> &[AliasClash] {
        &self.alias_clashes
    }

    pub fn sources(&self) -> &[SourceFile] {
        &self.sources
    }

    /// Extends the base model with hypotheses.
    pub fn model_with(&self, hyps: &[Term]) -> Result<Model, EngineError> {
        if hyps.is_empty() {
            return Ok((*self.base).clone());
        }
        self.base.assume(hyps)
    }

    /// Re-checks a certificate with the kernel.
    pub fn check(&self, cert: &Certificate) -> Result<Checked, CheckError> {
        kurt_kernel::check(&self.theory, cert)
    }

    /// `implies_bb(x, y)` in the base model, or `x == y`.
    pub fn bb_implies(&self, x: &str, y: &str) -> bool {
        x == y || self.base.holds(&Term::app("implies_bb", vec![Term::sym(x), Term::sym(y)]))
    }

    pub fn holds(&self, atom: &Term) -> bool {
        self.base.holds(atom)
    }

    /// Statistics shown on the status page.
    pub fn stats(&self) -> KbStats {
        let derived = self.base.len() - self.theory.facts().len();
        let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
        for c in &self.concepts {
            *by_kind.entry(c.kind.as_str().to_string()).or_default() += 1;
        }
        KbStats {
            digest: self.theory.digest().to_string(),
            concepts: self.concepts.len(),
            concepts_by_kind: by_kind,
            references: self.refs.len(),
            facts: self.theory.facts().len(),
            rules: self.theory.rules().len(),
            derived,
            rounds: self.base.rounds(),
            predicates: self.theory.signature().len(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct KbStats {
    pub digest: String,
    pub concepts: usize,
    pub concepts_by_kind: BTreeMap<String, usize>,
    pub references: usize,
    pub facts: usize,
    pub rules: usize,
    pub derived: usize,
    pub rounds: u32,
    pub predicates: usize,
}

fn embedded_sources() -> Vec<SourceFile> {
    let mut names: Vec<String> = EmbeddedKb::iter().map(|p| p.to_string()).collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|name| {
            let file = EmbeddedKb::get(&name)?;
            let text = String::from_utf8(file.data.into_owned()).ok()?;
            Some(SourceFile { path: format!("kb/{name}"), text })
        })
        .collect()
}

fn collect_dir(root: &Path, dir: &Path, out: &mut Vec<SourceFile>) -> Result<(), KbError> {
    let entries = std::fs::read_dir(dir).map_err(|e| KbError::Io(dir.display().to_string(), e.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|e| KbError::Io(dir.display().to_string(), e.to_string()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_dir(root, &path, out)?;
        } else if path.extension().is_some_and(|e| e == "kl" || e == "toml") {
            let text =
                std::fs::read_to_string(&path).map_err(|e| KbError::Io(path.display().to_string(), e.to_string()))?;
            let rel = path.strip_prefix(root).unwrap_or(&path);
            out.push(SourceFile { path: format!("extra/{}", rel.display()), text });
        }
    }
    Ok(())
}
