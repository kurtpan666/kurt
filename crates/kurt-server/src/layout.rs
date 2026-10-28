//! Layouts for the graphs the interface draws.

use kurt_kb::KnowledgeBase;
use kurt_kb::maps::Graph;
use kurt_kernel::{Certificate, Justification};
use kurt_paper::DepGraph;
use kurt_viz::{Direction, LEdge, LNode, Layout, Options, label_width, layout};
use serde::Serialize;

const NODE_H: f64 = 30.0;
/// Labels longer than this many characters wrap onto a second line.
const LINE_CHARS: usize = 22;
const WRAP_W: f64 = 176.0;

/// The box for a label: one line, or up to three wrapped lines at a fixed
/// width (the interface wraps the label the same way).
pub fn node_box(label: &str) -> (f64, f64) {
    node_box_with(label, LINE_CHARS, WRAP_W)
}

pub fn node_box_with(label: &str, line_chars: usize, wrap_w: f64) -> (f64, f64) {
    let n = label.chars().count();
    if n <= line_chars {
        (label_width(label), NODE_H)
    } else {
        let lines = n.div_ceil(line_chars).min(3) as f64;
        (wrap_w, 16.0 + 14.0 * lines)
    }
}

pub fn graph_layout(g: &Graph, direction: Direction, max_layer_width: Option<f64>) -> Layout {
    let nodes: Vec<LNode> = g
        .nodes
        .iter()
        .map(|n| {
            let joint = n.id.starts_with("joint:");
            let (w, h) = if joint { (14.0, 14.0) } else { node_box(&n.label) };
            LNode { id: n.id.clone(), width: w, height: h }
        })
        .collect();
    let edges: Vec<LEdge> = g
        .edges
        .iter()
        // Separations are drawn, but do not shape the layering.
        .filter(|e| e.kind != kurt_kb::maps::EdgeKind::Separation)
        .map(|e| LEdge { from: e.from.clone(), to: e.to.clone() })
        .collect();
    let opts = Options { direction, layer_gap: 56.0, node_gap: 18.0, max_layer_width, ..Options::default() };
    layout(&nodes, &edges, &opts)
}

pub fn dep_layout(g: &DepGraph) -> Layout {
    let nodes: Vec<LNode> = g
        .nodes
        .iter()
        .map(|n| {
            let (width, height) = node_box(&n.label);
            LNode { id: n.id.clone(), width, height }
        })
        .collect();
    // An edge `from -> to` means `from` is used by `to`.
    let edges: Vec<LEdge> = g.edges.iter().map(|e| LEdge { from: e.from.clone(), to: e.to.clone() }).collect();
    layout(&nodes, &edges, &Options { direction: Direction::TopDown, ..Options::default() })
}

#[derive(Clone, Debug, Serialize)]
pub struct ProofNode {
    pub id: String,
    pub index: usize,
    pub label: String,
    pub text: String,
    /// "axiom", "hypothesis", "builtin" or "rule".
    pub by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub goal: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProofGraph {
    pub nodes: Vec<ProofNode>,
    pub layout: Layout,
}

/// The derivation as a DAG: premises above, the goal at the bottom.
pub fn proof_graph(kb: &KnowledgeBase, cert: &Certificate) -> ProofGraph {
    let mut nodes = Vec::with_capacity(cert.lines.len());
    let mut lnodes = Vec::with_capacity(cert.lines.len());
    let mut edges = Vec::new();
    let last = cert.lines.len().saturating_sub(1);
    for (i, line) in cert.lines.iter().enumerate() {
        let label = kurt_kb::maps::render_fact(kb, &line.atom);
        let (by, name) = match &line.by {
            Justification::Axiom { fact } => ("axiom", Some(fact.clone())),
            Justification::Hypothesis => ("hypothesis", None),
            Justification::Builtin => ("builtin", None),
            Justification::Rule { rule, from, .. } => {
                for &j in from {
                    edges.push(LEdge { from: format!("l{j}"), to: format!("l{i}") });
                }
                ("rule", Some(rule.clone()))
            }
        };
        let (width, height) = node_box_with(&label, 36, 270.0);
        lnodes.push(LNode { id: format!("l{i}"), width, height });
        nodes.push(ProofNode {
            id: format!("l{i}"),
            index: i + 1,
            text: line.atom.pretty(),
            label,
            by: by.to_string(),
            name,
            goal: i == last,
        });
    }
    let layout =
        layout(&lnodes, &edges, &Options { direction: Direction::TopDown, layer_gap: 44.0, ..Options::default() });
    ProofGraph { nodes, layout }
}
