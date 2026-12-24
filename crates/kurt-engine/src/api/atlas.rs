//! The atlas: the knowledge base as one map.
//!
//! Every concept that takes part in a relation is a node; the facts of the
//! theory are the edges. Nodes carry a rank (how far above the weakest
//! objects of their region they sit: constructions flow downwards, classes
//! grow upwards), so that the interface can lay the map out the same way
//! every time. Under hypotheses, nodes that then exist or cannot exist are
//! marked, classes that collapse are merged, and the worlds that remain are
//! reported, each with a kernel-checked derivation.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::Json;
use axum::extract::State;
use kurt_kb::maps;
use kurt_kb::reason::{self, Proof};
use kurt_kb::{Kind, KnowledgeBase, nl};
use kurt_kernel::{Justification, Term};
use kurt_logic::Model;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;
use crate::error::{ApiError, ApiResult, blocking};

#[derive(Clone, Debug, Serialize)]
pub struct AtlasNode {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// `crypto`, `complexity` or `notions`.
    pub region: &'static str,
    /// Height within the region; `None` for satellites (constructions,
    /// problems, questions), which sit next to what they relate to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    /// Nodes with the same group are equivalent (or equal classes).
    pub group: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    pub tags: Vec<String>,
    pub summary: String,
    /// How many facts mention the concept.
    pub weight: u32,
    /// `broken`, `vulnerable` or `plausible` against quantum adversaries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantum: Option<&'static str>,
    /// The place on the map (see [`place`]), y growing downwards.
    pub x: f64,
    pub y: f64,
    /// The radius of the dot, from the weight.
    pub r: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct AtlasEdge {
    pub from: String,
    pub to: String,
    /// The predicate: `implies_bb`, `implies`, `bb_separated`, `subset`,
    /// `not_subset`, `achieves`, `based_on`, `uses`, `proved_in`,
    /// `notion_implies`, `notion_separated`, `barrier`, `concerns`,
    /// `member`, `complete`, `pq_alternative`, `formalized`.
    pub kind: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cite: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A construction from several objects together: `and(io, owf) ⇒ pke`.
#[derive(Clone, Debug, Serialize)]
pub struct Joint {
    pub id: String,
    pub inputs: Vec<String>,
    pub output: String,
    pub cite: Vec<String>,
}

/// The part of the atlas that does not depend on hypotheses.
#[derive(Clone, Debug, Serialize)]
pub struct AtlasBase {
    pub digest: String,
    pub nodes: Vec<AtlasNode>,
    pub edges: Vec<AtlasEdge>,
    pub joints: Vec<Joint>,
}

const EDGE_PREDICATES: [&str; 17] = [
    "implies_bb",
    "implies",
    "bb_separated",
    "subset",
    "not_subset",
    "achieves",
    "based_on",
    "uses",
    "proved_in",
    "notion_implies",
    "notion_separated",
    "barrier",
    "concerns",
    "member",
    "complete",
    "pq_alternative",
    "formalized",
];

fn sym(t: &Term) -> Option<&str> {
    match t {
        Term::Sym(s) => Some(s.as_ref()),
        _ => None,
    }
}

fn atom(p: &str, a: &str, b: &str) -> Term {
    Term::app(p, vec![Term::sym(a), Term::sym(b)])
}

/// Ranks for a region. `same` says two nodes are equivalent (they then
/// share a group and a rank); `edges` are pairs (a, b) with a above b.
///
/// A group's rank is the length of the longest chain below it. A group
/// with nothing below it would land at the very bottom however strong it
/// is, merely because the knowledge base records no consequence of it; such
/// a group is placed right under the lowest group above it instead. Groups
/// related to nothing have no rank.
fn ranks(n: usize, same: &dyn Fn(usize, usize) -> bool, edges: &[(usize, usize)]) -> (Vec<Option<u32>>, Vec<u32>) {
    let mut group = vec![u32::MAX; n];
    let mut count = 0u32;
    for a in 0..n {
        if group[a] != u32::MAX {
            continue;
        }
        group[a] = count;
        #[allow(clippy::needless_range_loop)]
        for b in a + 1..n {
            if group[b] == u32::MAX && same(a, b) {
                group[b] = count;
            }
        }
        count += 1;
    }
    let g = count as usize;
    let mut below: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); g];
    for &(a, b) in edges {
        let (ga, gb) = (group[a] as usize, group[b] as usize);
        if ga != gb {
            below[ga].insert(gb);
        }
    }
    // Longest chain below each group; an edge that closes a cycle is
    // ignored (only joint constructions can produce one).
    fn longest(v: usize, below: &[BTreeSet<usize>], state: &mut [u8], lo: &mut [u32]) -> u32 {
        if state[v] == 2 {
            return lo[v];
        }
        state[v] = 1;
        let mut r = 0;
        for &w in &below[v] {
            if state[w] == 1 {
                continue;
            }
            r = r.max(1 + longest(w, below, state, lo));
        }
        state[v] = 2;
        lo[v] = r;
        r
    }
    let mut state = vec![0u8; g];
    let mut lo = vec![0u32; g];
    for v in 0..g {
        longest(v, &below, &mut state, &mut lo);
    }
    let mut above: Vec<Vec<usize>> = vec![Vec::new(); g];
    for (v, set) in below.iter().enumerate() {
        for &w in set {
            above[w].push(v);
        }
    }
    let rank: Vec<Option<u32>> = (0..g)
        .map(|v| match (below[v].is_empty(), above[v].is_empty()) {
            (true, true) => None,
            (true, false) => above[v].iter().map(|&p| lo[p]).min().map(|m| m.saturating_sub(1)),
            _ => Some(lo[v]),
        })
        .collect();
    ((0..n).map(|a| rank[group[a] as usize]).collect(), group)
}

/// Builds the hypothesis-independent atlas.
pub fn build(kb: &KnowledgeBase) -> AtlasBase {
    let base = kb.base();
    let mut edges: Vec<AtlasEdge> = Vec::new();
    let mut joints: Vec<Joint> = Vec::new();
    let mut weight: HashMap<String, u32> = HashMap::new();
    let mut touched: BTreeSet<String> = BTreeSet::new();

    for f in kb.theory().facts() {
        let Some((pred, arity)) = f.atom.functor() else { continue };
        let args = f.atom.args();
        for a in args {
            let mut stack = vec![a];
            while let Some(t) = stack.pop() {
                match t {
                    Term::Sym(s) if kb.concept(s).is_some() && !matches!(pred, "kind" | "tagged" | "in_world") => {
                        *weight.entry(s.to_string()).or_insert(0) += 1;
                    }
                    Term::App(_, inner) => stack.extend(inner.iter()),
                    _ => {}
                }
            }
        }
        if pred == "joint_implies" && arity == 2 {
            let (Term::App(_, parts), Some(out)) = (&args[0], sym(&args[1])) else { continue };
            let inputs: Vec<String> = parts.iter().filter_map(sym).map(str::to_string).collect();
            if inputs.len() == parts.len()
                && inputs.iter().all(|i| kb.concept(i).is_some())
                && kb.concept(out).is_some()
            {
                touched.extend(inputs.iter().cloned());
                touched.insert(out.to_string());
                joints.push(Joint {
                    id: format!("joint:{}", args[0]),
                    inputs,
                    output: out.to_string(),
                    cite: f.meta.cite.clone(),
                });
            }
            continue;
        }
        if arity != 2 || !EDGE_PREDICATES.contains(&pred) {
            continue;
        }
        let (Some(a), Some(b)) = (sym(&args[0]), sym(&args[1])) else { continue };
        if kb.concept(a).is_none() || kb.concept(b).is_none() {
            continue;
        }
        touched.insert(a.to_string());
        touched.insert(b.to_string());
        edges.push(AtlasEdge {
            from: a.to_string(),
            to: b.to_string(),
            kind: pred.to_string(),
            cite: f.meta.cite.clone(),
            note: f.meta.note.clone(),
        });
    }

    // Regions and ranks.
    let of_kind = |kinds: &[Kind]| -> Vec<String> {
        kb.concepts()
            .iter()
            .filter(|c| kinds.contains(&c.kind) && touched.contains(&c.id))
            .map(|c| c.id.clone())
            .collect()
    };
    // Primitives, assumptions and the idealised models that constructions
    // start from.
    let crypto: Vec<String> = kb
        .concepts()
        .iter()
        .filter(|c| touched.contains(&c.id))
        .filter(|c| {
            matches!(c.kind, Kind::Primitive | Kind::Assumption)
                || (c.kind == Kind::Model
                    && edges.iter().any(|e| {
                        matches!(e.kind.as_str(), "implies_bb" | "implies" | "bb_separated")
                            && (e.from == c.id || e.to == c.id)
                    }))
        })
        .map(|c| c.id.clone())
        .collect();
    let index_of =
        |ids: &[String]| -> HashMap<String, usize> { ids.iter().enumerate().map(|(k, id)| (id.clone(), k)).collect() };
    let pairs = |ids: &[String], rel: &dyn Fn(&str, &str) -> bool| -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for a in 0..ids.len() {
            for b in 0..ids.len() {
                if a != b && rel(&ids[a], &ids[b]) {
                    out.push((a, b));
                }
            }
        }
        out
    };

    let implies = |a: &str, b: &str| base.holds(&atom("implies", a, b));
    let crypto_index = index_of(&crypto);
    let mut crypto_edges = pairs(&crypto, &implies);
    // A joint construction places one input above its output: the rarest
    // one, the input fewest other objects yield (obfuscation rather than
    // one-way functions in `iO + OWF`), unless the output yields it anyway.
    let commonness = |id: &str| crypto.iter().filter(|x| implies(x, id)).count();
    for j in &joints {
        let Some(&out) = crypto_index.get(&j.output) else { continue };
        let carrier = j
            .inputs
            .iter()
            .filter(|i| crypto_index.contains_key(*i) && !implies(&j.output, i))
            .min_by_key(|i| commonness(i));
        if let Some(i) = carrier {
            crypto_edges.push((crypto_index[i], out));
        }
    }
    let (crypto_rank, crypto_group) =
        ranks(crypto.len(), &|a, b| implies(&crypto[a], &crypto[b]) && implies(&crypto[b], &crypto[a]), &crypto_edges);

    let classes = of_kind(&[Kind::Class]);
    // A ⊆ B puts B above A.
    let subset = |a: &str, b: &str| base.holds(&atom("subset", a, b));
    let class_edges = pairs(&classes, &|a, b| subset(b, a));
    let (class_rank, class_group) = ranks(
        classes.len(),
        &|a, b| subset(&classes[a], &classes[b]) && subset(&classes[b], &classes[a]),
        &class_edges,
    );

    let notions = of_kind(&[Kind::Notion]);
    let notion_implies = |a: &str, b: &str| base.holds(&atom("notion_implies", a, b));
    let notion_edges = pairs(&notions, &notion_implies);
    let (notion_rank, notion_group) = ranks(
        notions.len(),
        &|a, b| notion_implies(&notions[a], &notions[b]) && notion_implies(&notions[b], &notions[a]),
        &notion_edges,
    );

    let mut placed: BTreeMap<String, (&'static str, Option<u32>, u32)> = BTreeMap::new();
    let mut offset = 0u32;
    for (ids, rank, group, region) in [
        (&crypto, &crypto_rank, &crypto_group, "crypto"),
        (&classes, &class_rank, &class_group, "complexity"),
        (&notions, &notion_rank, &notion_group, "notions"),
    ] {
        for (k, id) in ids.iter().enumerate() {
            placed.insert(id.clone(), (region, rank[k], offset + group[k]));
        }
        offset += group.iter().copied().max().map(|m| m + 1).unwrap_or(0);
    }

    // Satellites take the region of what they are attached to.
    let mut nodes: Vec<AtlasNode> = Vec::new();
    for c in kb.concepts() {
        if !touched.contains(&c.id) || c.kind == Kind::World {
            continue;
        }
        let (region, rank, group) = match placed.get(&c.id) {
            Some(p) => *p,
            None => {
                let neighbour_region = edges
                    .iter()
                    .filter_map(|e| {
                        if e.from == c.id {
                            Some(&e.to)
                        } else if e.to == c.id {
                            Some(&e.from)
                        } else {
                            None
                        }
                    })
                    .filter_map(|n| placed.get(n).map(|p| p.0))
                    .next();
                let region = neighbour_region.unwrap_or(match c.kind {
                    Kind::Problem | Kind::Barrier | Kind::Question => "complexity",
                    _ => "crypto",
                });
                offset += 1;
                (region, None, offset)
            }
        };
        let one = |p: &str| base.holds(&Term::app(p, vec![Term::sym(&c.id)]));
        let quantum = if one("broken_by_quantum") {
            Some("broken")
        } else if one("quantum_vulnerable") {
            Some("vulnerable")
        } else if one("pq_plausible") {
            Some("plausible")
        } else {
            None
        };
        nodes.push(AtlasNode {
            id: c.id.clone(),
            name: c.name.clone(),
            kind: c.kind,
            region,
            rank,
            group,
            world: c.world.clone(),
            tags: c.tags.clone(),
            summary: c.summary.clone(),
            weight: weight.get(&c.id).copied().unwrap_or(0),
            quantum,
            x: 0.0,
            y: 0.0,
            r: 0.0,
        });
    }
    // Tools appear only through `formalized` edges; keep those whose other
    // end is on the map.
    let on_map: BTreeSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    edges.retain(|e| on_map.contains(e.from.as_str()) && on_map.contains(e.to.as_str()));
    joints.retain(|j| on_map.contains(j.output.as_str()) && j.inputs.iter().all(|i| on_map.contains(i.as_str())));

    place(&mut nodes, &edges, &joints);
    AtlasBase { digest: kb.theory().digest().to_string(), nodes, edges, joints }
}

/// The height of a row of ranked concepts.
const ROW: f64 = 92.0;

fn region_x(region: &str) -> f64 {
    match region {
        "complexity" => 2300.0,
        "notions" => -1500.0,
        _ => 0.0,
    }
}

/// A number in [0, 1) that depends only on the text (FNV-1a), so that the
/// map is the same every time.
fn hash01(s: &str) -> f64 {
    let mut x: u32 = 2166136261;
    for c in s.encode_utf16() {
        x = (x ^ u32::from(c)).wrapping_mul(16777619);
    }
    f64::from(x % 100000) / 100000.0
}

/// Places the concepts: a force layout in which ranked concepts keep to
/// their row, so that height carries meaning (what is higher yields what is
/// lower), equivalent concepts cluster and satellites sit beside what they
/// are attached to. Deterministic, so that places can be learnt.
pub fn place(nodes: &mut [AtlasNode], edges: &[AtlasEdge], joints: &[Joint]) {
    let index: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); nodes.len()];
    // Every link with its kind; joint constructions link each input to the output.
    let pairs = edges
        .iter()
        .map(|e| (e.from.as_str(), e.to.as_str(), e.kind.as_str()))
        .chain(joints.iter().flat_map(|j| j.inputs.iter().map(move |i| (i.as_str(), j.output.as_str(), "joint"))));
    let mut links: Vec<(usize, usize, &str)> = Vec::new();
    for (a, b, kind) in pairs {
        let (Some(&i), Some(&j)) = (index.get(a), index.get(b)) else { continue };
        if i != j {
            adj[i].insert(j);
            adj[j].insert(i);
            links.push((i, j, kind));
        }
    }
    let mut max_rank: HashMap<&'static str, u32> = HashMap::new();
    for n in nodes.iter() {
        if let Some(r) = n.rank {
            let m = max_rank.entry(n.region).or_insert(0);
            *m = (*m).max(r);
        }
    }
    let target_y =
        |n: &AtlasNode| n.rank.map(|r| (f64::from(*max_rank.get(n.region).unwrap_or(&0)) / 2.0 - f64::from(r)) * ROW);
    for n in nodes.iter_mut() {
        n.x = region_x(n.region) + (hash01(&n.id) - 0.5) * 1500.0;
        n.y = target_y(n).unwrap_or((hash01(&format!("{}y", n.id)) - 0.5) * 700.0);
        n.r = 3.2 + 7.0_f64.min(f64::from(n.weight).sqrt() * 1.15);
    }
    // Satellites start next to what they are attached to.
    for _ in 0..3 {
        for i in 0..nodes.len() {
            if nodes[i].rank.is_some() || adj[i].is_empty() {
                continue;
            }
            let (mut sx, mut sy) = (0.0, 0.0);
            for &j in &adj[i] {
                sx += nodes[j].x;
                sy += nodes[j].y;
            }
            let k = adj[i].len() as f64;
            let id = nodes[i].id.clone();
            nodes[i].x = sx / k + (hash01(&id) - 0.5) * 160.0;
            nodes[i].y = sy / k + (hash01(&format!("{id}y")) - 0.5) * 120.0;
        }
    }
    let strong: Vec<(usize, usize)> = links
        .iter()
        .filter(|(_, _, k)| {
            !matches!(*k, "bb_separated" | "not_subset" | "notion_separated" | "pq_alternative" | "formalized")
        })
        .map(|&(a, b, _)| (a, b))
        .collect();
    const ITERATIONS: usize = 420;
    let n = nodes.len();
    for it in 0..ITERATIONS {
        let alpha = 1.0 - it as f64 / ITERATIONS as f64;
        for i in 0..n {
            for j in i + 1..n {
                if nodes[i].region != nodes[j].region {
                    continue;
                }
                let mut dx = nodes[j].x - nodes[i].x;
                let dy = nodes[j].y - nodes[i].y;
                if dy.abs() > 150.0 || dx.abs() > 520.0 {
                    continue;
                }
                if dx == 0.0 {
                    dx = 0.5;
                }
                let d2 = dx * dx + dy * dy * 6.0 + 60.0;
                // Equivalent concepts cluster; others keep a label's width apart.
                let f = (if nodes[i].group == nodes[j].group { 15000.0 } else { 30000.0 }) / d2 * alpha;
                let d = d2.sqrt();
                let ux = dx / d;
                nodes[i].x -= ux * f;
                nodes[j].x += ux * f;
                if nodes[i].rank.is_none() {
                    nodes[i].y -= dy / d * f * 0.6;
                }
                if nodes[j].rank.is_none() {
                    nodes[j].y += dy / d * f * 0.6;
                }
            }
        }
        for &(a, b) in &strong {
            let k = (if nodes[a].group == nodes[b].group { 0.03 } else { 0.014 }) * alpha;
            let dx = (nodes[b].x - nodes[a].x) * k;
            nodes[a].x += dx;
            nodes[b].x -= dx;
            let dy = (nodes[b].y - nodes[a].y) * k;
            if nodes[a].rank.is_none() {
                nodes[a].y += dy * 2.0;
            }
            if nodes[b].rank.is_none() {
                nodes[b].y -= dy * 2.0;
            }
        }
        for node in nodes.iter_mut() {
            if let Some(y) = target_y(node) {
                node.y += (y - node.y) * 0.3;
            }
            node.x += (region_x(node.region) - node.x) * 0.0035 * alpha;
        }
    }
    for node in nodes.iter_mut() {
        node.x = node.x.round();
        node.y = node.y.round();
        node.r = (node.r * 100.0).round() / 100.0;
    }
}

#[derive(Debug, Deserialize, Default)]
pub struct AtlasBody {
    #[serde(default)]
    hypotheses: Vec<String>,
}

/// The map. Without hypotheses the answer is the same until the knowledge
/// base changes; the interface keeps its layout.
pub async fn atlas(State(s): State<Shared>, Json(b): Json<AtlasBody>) -> ApiResult<Value> {
    blocking(move || {
        let base = s.atlas.get_or_init(|| build(&s.kb));
        let hyps = reason::parse_hypotheses(&b.hypotheses).map_err(ApiError::bad)?;
        let model = s.kb.model_with(&hyps).map_err(ApiError::bad)?;
        Ok(Json(json!({ "base": base, "state": state(&s.kb, base, &model, hyps.is_empty()) })))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct StateBody {
    #[serde(default)]
    hypotheses: Vec<String>,
    /// One more assumption, in words or as an atom: `P = NP`, `holds(io)`.
    assume: Option<String>,
}

/// Only the part that depends on the hypotheses, with `assumed`, the
/// hypotheses and what they say.
pub async fn atlas_state(State(s): State<Shared>, Json(b): Json<StateBody>) -> ApiResult<Value> {
    blocking(move || {
        let base = s.atlas.get_or_init(|| build(&s.kb));
        let mut hyps = reason::parse_hypotheses(&b.hypotheses).map_err(ApiError::bad)?;
        if let Some(text) = &b.assume {
            let more = nl::read_assumptions(&s.kb, text).map_err(|part| {
                ApiError::bad(format!("“{part}” is no assumption Kurt can read. Try “P = NP” or “LWE is easy”."))
            })?;
            hyps.extend(more);
        }
        let mut seen = BTreeSet::new();
        hyps.retain(|h| seen.insert(h.pretty()));
        let model = s.kb.model_with(&hyps).map_err(ApiError::bad)?;
        let mut out = state(&s.kb, base, &model, hyps.is_empty());
        out["assumed"] = super::kb::assumed(&s.kb, &hyps).into();
        Ok(Json(out))
    })
    .await
}

fn state(kb: &KnowledgeBase, base: &AtlasBase, model: &Model, plain: bool) -> Value {
    let base_model = kb.base();
    // Existence under the hypotheses.
    let mut status: BTreeMap<&str, &'static str> = BTreeMap::new();
    if !plain {
        for n in &base.nodes {
            let holds = model.holds(&Term::app("holds", vec![Term::sym(&n.id)]));
            let fails = model.holds(&Term::app("fails", vec![Term::sym(&n.id)]));
            let st = match (holds, fails) {
                (true, true) => "conflict",
                (true, false) => "holds",
                (false, true) => "fails",
                (false, false) => continue,
            };
            status.insert(&n.id, st);
        }
    }
    // Relations that only the hypotheses give.
    let mut gained: Vec<Value> = Vec::new();
    let mut merged: BTreeMap<String, String> = BTreeMap::new();
    if !plain {
        let ids: BTreeSet<&str> = base.nodes.iter().map(|n| n.id.as_str()).collect();
        for (pred, limit) in
            [("implies_bb", 60), ("implies", 60), ("bb_separated", 40), ("subset", 80), ("not_subset", 40)]
        {
            let mut count = 0;
            for t in model.facts_of(pred, 2) {
                let (Some(a), Some(b)) = (sym(&t.args()[0]), sym(&t.args()[1])) else { continue };
                if a == b || !ids.contains(a) || !ids.contains(b) || base_model.holds(t) {
                    continue;
                }
                gained.push(json!({ "from": a, "to": b, "kind": pred }));
                count += 1;
                if count >= limit {
                    break;
                }
            }
        }
        let map = maps::complexity_map(kb, model, None);
        for g in &map.collapses {
            if let Some(rep) = g.first() {
                for m in g.iter().skip(1) {
                    merged.insert(m.clone(), rep.clone());
                }
            }
        }
    }
    let worlds = maps::worlds(kb, model);
    let contradictions: Vec<Proof> = if plain { Vec::new() } else { reason::contradictions(kb, model) };
    json!({
        "status": status,
        "gained": gained,
        "merged": merged,
        "worlds": worlds,
        "contradictions": contradictions,
        "facts": model.len(),
    })
}

#[derive(Debug, Deserialize)]
pub struct RelationBody {
    from: String,
    to: String,
    #[serde(default)]
    hypotheses: Vec<String>,
}

#[derive(Debug, Serialize)]
struct Known {
    atom: String,
    text: String,
    /// The fact goes from `from` to `to` (rather than the other way).
    forward: bool,
    proof: Proof,
    /// The edges of the atlas the derivation walks along.
    via: Vec<(String, String, String)>,
}

/// The binary facts a derivation rests on, as edges of the atlas.
fn via(proof: &Proof) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    for line in &proof.certificate.lines {
        if !matches!(line.by, Justification::Axiom { .. } | Justification::Hypothesis) {
            continue;
        }
        let Some((pred, 2)) = line.atom.functor() else { continue };
        let args = line.atom.args();
        match (pred, &args[0], sym(&args[1])) {
            ("joint_implies", Term::App(_, parts), Some(out_id)) => {
                for p in parts.iter().filter_map(sym) {
                    out.push((p.to_string(), out_id.to_string(), "joint".into()));
                }
            }
            (p, Term::Sym(a), Some(b)) if EDGE_PREDICATES.contains(&p) => {
                out.push((a.to_string(), b.to_string(), p.to_string()));
            }
            _ => {}
        }
    }
    out
}

fn mentions(t: &Term, s: &str) -> bool {
    match t {
        Term::Sym(x) => x.as_ref() == s,
        Term::App(_, args) => args.iter().any(|a| mentions(a, s)),
        _ => false,
    }
}

/// Everything the knowledge base derives about two concepts, each with its
/// certificate, and what it cannot decide.
pub async fn relation(State(s): State<Shared>, Json(b): Json<RelationBody>) -> ApiResult<Value> {
    blocking(move || {
        let kb = &s.kb;
        let (a, z) = (b.from.as_str(), b.to.as_str());
        let ca = kb.concept(a).ok_or_else(|| ApiError::NotFound(format!("no concept `{a}`")))?;
        let cz = kb.concept(z).ok_or_else(|| ApiError::NotFound(format!("no concept `{z}`")))?;
        let hyps = reason::parse_hypotheses(&b.hypotheses).map_err(ApiError::bad)?;
        let model = kb.model_with(&hyps).map_err(ApiError::bad)?;

        const SKIP: [&str; 6] = ["kind", "tagged", "in_world", "complement", "neq", "advise"];
        let mut known: Vec<Known> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (id, e) in model.entries().iter().enumerate() {
            let Some((pred, _)) = e.atom.functor() else { continue };
            if SKIP.contains(&pred) || !mentions(&e.atom, a) || !mentions(&e.atom, z) {
                continue;
            }
            let text = e.atom.pretty();
            if !seen.insert(text.clone()) {
                continue;
            }
            let forward = e.atom.args().first().is_some_and(|t| mentions(t, a));
            let proof = reason::prove(kb, &model, id);
            known.push(Known { text: maps::render_fact(kb, &e.atom), atom: text, forward, via: via(&proof), proof });
            if known.len() >= 24 {
                break;
            }
        }
        // The strongest statements first.
        let order = |k: &Known| {
            let p = k.atom.split('(').next().unwrap_or("");
            let rank = [
                "equivalent",
                "equal",
                "implies_bb",
                "implies",
                "subset",
                "proper_subset",
                "bb_separated",
                "not_subset",
            ]
            .iter()
            .position(|x| *x == p)
            .unwrap_or(9);
            (rank, !k.forward)
        };
        known.sort_by_key(order);

        // What is not decided, for primitives and assumptions.
        let constructive = |c: &kurt_kb::Concept| matches!(c.kind, Kind::Primitive | Kind::Assumption);
        let mut open: Vec<Value> = Vec::new();
        if constructive(ca) && constructive(cz) {
            for (x, y) in [(a, z), (z, a)] {
                let implied = model.holds(&atom("implies", x, y));
                let separated = model.holds(&atom("bb_separated", x, y));
                if !implied && !separated {
                    open.push(json!({
                        "from": x,
                        "to": y,
                        "text": format!(
                            "The knowledge base has neither a construction of {} from {} nor a separation.",
                            maps::noun(kb, &Term::sym(y)).0,
                            maps::noun(kb, &Term::sym(x)).0
                        ),
                    }));
                }
            }
        }
        Ok(Json(json!({
            "from": { "id": a, "name": ca.name },
            "to": { "id": z, "name": cz.name },
            "known": known,
            "open": open,
        })))
    })
    .await
}

#[derive(Debug, Deserialize)]
pub struct FrontierBody {
    concepts: Vec<String>,
    #[serde(default)]
    limit: Option<usize>,
}

/// Questions the knowledge base cannot answer about the given concepts:
/// pairs with neither a construction nor a black-box separation. These are
/// leads, not theorems: the literature may know more than Kurt does.
pub async fn frontier(State(s): State<Shared>, Json(b): Json<FrontierBody>) -> ApiResult<Value> {
    blocking(move || Ok(Json(json!({ "open": open_questions(&s.kb, &b.concepts, b.limit.unwrap_or(12).min(60)) }))))
        .await
}

pub fn open_questions(kb: &KnowledgeBase, concepts: &[String], limit: usize) -> Vec<Value> {
    let base = kb.base();
    let constructive = |id: &str| kb.concept(id).is_some_and(|c| matches!(c.kind, Kind::Primitive | Kind::Assumption));
    let focus: Vec<&str> = concepts.iter().map(String::as_str).filter(|c| constructive(c)).collect();
    let all: Vec<&str> =
        kb.concepts().iter().filter(|c| matches!(c.kind, Kind::Primitive)).map(|c| c.id.as_str()).collect();
    let mut out: Vec<(u32, Value)> = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for &x in &focus {
        // Among the focus first, then against every primitive.
        for &y in focus.iter().chain(all.iter()) {
            if x == y || !seen.insert((x.to_string(), y.to_string())) {
                continue;
            }
            let fwd = base.holds(&atom("implies", x, y));
            let sep = base.holds(&atom("bb_separated", x, y));
            if fwd || sep {
                continue;
            }
            let back = base.holds(&atom("implies", y, x));
            let same_world = kb.concept(x).and_then(|c| c.world.as_ref())
                == kb.concept(y).and_then(|c| c.world.as_ref())
                && kb.concept(x).is_some_and(|c| c.world.is_some());
            let both_focus = focus.contains(&y);
            // A known converse makes the question sharp; an assumption as
            // the target is rarely meaningful.
            let mut score = 0;
            if back {
                score += 4;
            }
            if both_focus {
                score += 3;
            }
            if same_world {
                score += 1;
            }
            if kb.concept(y).is_some_and(|c| c.kind == Kind::Assumption) {
                continue;
            }
            if score == 0 {
                continue;
            }
            let ((nx, many_x), (ny, many_y)) = (maps::noun(kb, &Term::sym(x)), maps::noun(kb, &Term::sym(y)));
            let text = if back {
                format!(
                    "{} {} {nx}. {} {nx} yield {ny}? No construction and no black-box separation is recorded.",
                    maps::sentence(&ny),
                    if many_y { "yield" } else { "yields" },
                    if many_x { "Do" } else { "Does" },
                )
            } else {
                format!("Is there a construction of {ny} from {nx}, or a separation? Neither is recorded.")
            };
            out.push((score, json!({ "from": x, "to": y, "converse_known": back, "text": text })));
        }
    }
    out.sort_by_key(|x| std::cmp::Reverse(x.0));
    out.into_iter().take(limit).map(|(_, v)| v).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_is_ranked() {
        let kb = KnowledgeBase::load().unwrap();
        let a = build(&kb);
        let node = |id: &str| a.nodes.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("no node {id}"));
        // One-way functions and what is equivalent to them share a group at
        // the bottom; public-key encryption is above, obfuscation above it.
        assert_eq!(node("owf").region, "crypto");
        assert_eq!(node("owf").group, node("prg").group);
        assert_eq!(node("owf").rank, node("prf").rank);
        assert!(node("pke").rank > node("owf").rank);
        assert!(node("io").rank > node("pke").rank);
        assert!(node("lwe").rank > node("pke").rank);
        assert!(node("fe").rank > node("owf").rank);
        // Classes grow upwards.
        assert_eq!(node("p").region, "complexity");
        assert!(node("np").rank > node("p").rank);
        assert!(node("pspace").rank > node("np").rank);
        assert_eq!(node("ip").group, node("pspace").group);
        // Constructions are satellites of what they achieve.
        assert_eq!(node("groth16").rank, None);
        assert_eq!(node("groth16").region, "crypto");
        assert!(a.edges.iter().any(|e| e.kind == "bb_separated" && e.from == "owp" && e.to == "key_agreement"));
        assert!(a.joints.iter().any(|j| j.output == "pke" && j.inputs.contains(&"io".to_string())));
        assert!(a.nodes.iter().all(|n| n.kind != Kind::World));
        // Every edge joins two nodes of the map.
        let ids: BTreeSet<&str> = a.nodes.iter().map(|n| n.id.as_str()).collect();
        assert!(a.edges.iter().all(|e| ids.contains(e.from.as_str()) && ids.contains(e.to.as_str())));
    }

    #[test]
    fn hypotheses_change_the_state() {
        let kb = KnowledgeBase::load().unwrap();
        let a = build(&kb);
        let plain = state(&kb, &a, kb.base(), true);
        assert!(plain["status"].as_object().unwrap().is_empty());
        let hyps = reason::parse_hypotheses(&["holds(io)".into(), "holds(owf)".into()]).unwrap();
        let m = kb.model_with(&hyps).unwrap();
        let st = state(&kb, &a, &m, false);
        assert_eq!(st["status"]["pke"], "holds");
        assert_eq!(st["status"]["prg"], "holds");
        let hyps = reason::parse_hypotheses(&["subset(np, p)".into()]).unwrap();
        let m = kb.model_with(&hyps).unwrap();
        let st = state(&kb, &a, &m, false);
        assert!(
            st["merged"].as_object().unwrap().values().any(|v| v == "p")
                || st["merged"]["np"] == "p"
                || st["merged"]["p"] == "np",
            "{}",
            st["merged"]
        );
        assert!(st["worlds"].as_array().unwrap().iter().any(|w| w["excluded"].is_object()));
    }

    #[test]
    fn open_questions_are_undecided() {
        let kb = KnowledgeBase::load().unwrap();
        let qs = open_questions(&kb, &["owf".into(), "pke".into(), "owp".into()], 20);
        assert!(!qs.is_empty());
        for q in &qs {
            let (x, y) = (q["from"].as_str().unwrap(), q["to"].as_str().unwrap());
            assert!(!kb.base().holds(&atom("implies", x, y)));
            assert!(!kb.base().holds(&atom("bb_separated", x, y)));
        }
        // OWF to PKE is separated, hence not an open question.
        assert!(!qs.iter().any(|q| q["from"] == "owf" && q["to"] == "pke"));
    }
}
