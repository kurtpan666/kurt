//! # kurt-viz
//!
//! Layered graph drawing in the Sugiyama style, used for the map of
//! primitives, the inclusion diagram of complexity classes, proof DAGs and
//! the dependency graphs of papers.
//!
//! 1. Cycles are broken by reversing a small set of edges, chosen with the
//!    greedy heuristic of Eades, Lin and Smyth.
//! 2. Nodes are assigned to layers by longest path, then sources are pulled
//!    towards their successors.
//! 3. Edges spanning several layers get dummy nodes.
//! 4. Crossings are reduced with barycenter sweeps and adjacent transposition,
//!    keeping the best ordering seen.
//! 5. Horizontal coordinates minimize the squared distance of every node to
//!    the mean of its neighbours subject to the ordering and minimum gaps,
//!    solved exactly per layer by isotonic regression (pool adjacent
//!    violators); dummy chains are weighted so that long edges straighten.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LNode {
    pub id: String,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LEdge {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Layers from top to bottom; edges point down.
    #[default]
    TopDown,
    /// Layers from bottom to top; edges point up (inclusion diagrams).
    BottomUp,
    /// Layers from left to right.
    LeftRight,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Options {
    /// Gap between layers.
    pub layer_gap: f64,
    /// Minimum gap between neighbouring nodes of a layer.
    pub node_gap: f64,
    pub direction: Direction,
    /// Crossing-reduction sweeps.
    pub sweeps: usize,
    /// Coordinate relaxation rounds.
    pub rounds: usize,
    pub margin: f64,
    /// Bound on the total node width of a layer: nodes that do not fit move
    /// to a later layer (as in Coffman-Graham layering), which trades width
    /// for height on graphs with many sources.
    #[serde(default)]
    pub max_layer_width: Option<f64>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            layer_gap: 64.0,
            node_gap: 22.0,
            direction: Direction::TopDown,
            sweeps: 24,
            rounds: 12,
            margin: 16.0,
            max_layer_width: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub id: String,
    /// Centre.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub layer: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub from: String,
    pub to: String,
    /// From the border of `from` to the border of `to`, through the dummy
    /// nodes of long edges.
    pub points: Vec<(f64, f64)>,
    /// The edge was reversed to break a cycle.
    pub reversed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub nodes: Vec<Placed>,
    pub edges: Vec<Route>,
    pub width: f64,
    pub height: f64,
    pub crossings: usize,
}

/// Width of a box for a label of `chars` characters (about 7 px each).
pub fn label_width(label: &str) -> f64 {
    (label.chars().count() as f64 * 7.0 + 20.0).clamp(36.0, 320.0)
}

pub fn layout(nodes: &[LNode], edges: &[LEdge], opts: &Options) -> Layout {
    let n = nodes.len();
    if n == 0 {
        return Layout { nodes: Vec::new(), edges: Vec::new(), width: 0.0, height: 0.0, crossings: 0 };
    }
    let transpose = opts.direction == Direction::LeftRight;
    // Work top-down; transpose sizes for left-to-right.
    let size: Vec<(f64, f64)> =
        nodes.iter().map(|v| if transpose { (v.height, v.width) } else { (v.width, v.height) }).collect();
    let index: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, v)| (v.id.as_str(), i)).collect();
    // Edges between known, distinct nodes; duplicates are drawn once.
    let mut es: Vec<(usize, usize)> = Vec::new();
    for e in edges {
        if let (Some(&a), Some(&b)) = (index.get(e.from.as_str()), index.get(e.to.as_str()))
            && a != b
            && !es.contains(&(a, b))
        {
            es.push((a, b));
        }
    }

    // 1. Cycle removal.
    let order = greedy_fas_order(n, &es);
    let mut pos = vec![0usize; n];
    for (i, &v) in order.iter().enumerate() {
        pos[v] = i;
    }
    let dag: Vec<(usize, usize, bool)> =
        es.iter().map(|&(a, b)| if pos[a] < pos[b] { (a, b, false) } else { (b, a, true) }).collect();

    // 2. Layering.
    let mut layer_of = assign_layers(n, &dag);
    if let Some(w) = opts.max_layer_width {
        let widths: Vec<f64> = size.iter().map(|s| s.0).collect();
        layer_of = bound_width(n, &dag, &layer_of, &widths, w, opts.node_gap);
    }
    let nlayers = layer_of.iter().copied().max().unwrap_or(0) + 1;

    // 3. Dummy nodes. Vertices 0..n are real; the rest are dummies.
    let mut vlayer = layer_of.clone();
    let mut vsize = size.clone();
    let mut chains: Vec<Vec<usize>> = Vec::with_capacity(dag.len());
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut pred: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b, _) in &dag {
        let mut chain = vec![a];
        let mut prev = a;
        for l in layer_of[a] + 1..layer_of[b] {
            let d = vlayer.len();
            vlayer.push(l);
            vsize.push((0.0, 0.0));
            succ.push(Vec::new());
            pred.push(Vec::new());
            succ[prev].push(d);
            pred[d].push(prev);
            chain.push(d);
            prev = d;
        }
        succ[prev].push(b);
        pred[b].push(prev);
        chain.push(b);
        chains.push(chain);
    }
    let total = vlayer.len();

    // 4. Ordering.
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); nlayers];
    // Initial order: depth-first from the roots, so that related nodes start
    // close together.
    let mut seen = vec![false; total];
    let mut roots: Vec<usize> = (0..total).filter(|&v| pred[v].is_empty()).collect();
    roots.sort_by_key(|&v| (vlayer[v], v));
    for r in roots {
        let mut stack = vec![r];
        while let Some(v) = stack.pop() {
            if seen[v] {
                continue;
            }
            seen[v] = true;
            layers[vlayer[v]].push(v);
            for &w in succ[v].iter().rev() {
                if !seen[w] {
                    stack.push(w);
                }
            }
        }
    }
    for v in 0..total {
        if !seen[v] {
            layers[vlayer[v]].push(v);
        }
    }
    let mut best = layers.clone();
    let mut best_cross = count_all(&layers, &succ, total);
    for sweep in 0..opts.sweeps {
        if best_cross == 0 {
            break;
        }
        let down = sweep % 2 == 0;
        let mut position = positions(&layers, total);
        let range: Vec<usize> =
            if down { (1..nlayers).collect() } else { (0..nlayers.saturating_sub(1)).rev().collect() };
        for l in range {
            let fixed = if down { &pred } else { &succ };
            let mut keyed: Vec<(f64, usize, usize)> = layers[l]
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    let ns = &fixed[v];
                    let key = if ns.is_empty() {
                        i as f64
                    } else {
                        ns.iter().map(|&w| position[w] as f64).sum::<f64>() / ns.len() as f64
                    };
                    (key, i, v)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            layers[l] = keyed.into_iter().map(|(_, _, v)| v).collect();
            for (i, &v) in layers[l].iter().enumerate() {
                position[v] = i;
            }
        }
        transpose_pass(&mut layers, &succ, &pred, total);
        let c = count_all(&layers, &succ, total);
        if c < best_cross {
            best_cross = c;
            best = layers.clone();
        } else if sweep % 4 == 3 {
            // Restart from the best ordering to avoid drifting.
            layers = best.clone();
        }
    }
    let layers = best;

    // 5. Coordinates.
    let mut x = vec![0.0f64; total];
    for layer in &layers {
        let mut cur = 0.0;
        for &v in layer {
            let w = vsize[v].0;
            x[v] = cur + w / 2.0;
            cur += w + opts.node_gap;
        }
    }
    let gap = |a: usize, b: usize| -> f64 {
        let dummy_gap = opts.node_gap / 2.0;
        let g = if a >= n && b >= n { dummy_gap } else { opts.node_gap };
        (vsize[a].0 + vsize[b].0) / 2.0 + g
    };
    for round in 0..opts.rounds {
        let order: Vec<usize> = if round % 2 == 0 { (0..nlayers).collect() } else { (0..nlayers).rev().collect() };
        for l in order {
            let layer = &layers[l];
            if layer.is_empty() {
                continue;
            }
            let desired: Vec<(f64, f64)> = layer
                .iter()
                .map(|&v| {
                    let mut sum = 0.0;
                    let mut wsum = 0.0;
                    for &w in pred[v].iter().chain(succ[v].iter()) {
                        // Dummy-to-dummy links pull hardest: long edges
                        // should run straight.
                        let weight = match (v >= n, w >= n) {
                            (true, true) => 8.0,
                            (true, false) | (false, true) => 2.0,
                            _ => 1.0,
                        };
                        sum += weight * x[w];
                        wsum += weight;
                    }
                    if wsum > 0.0 { (sum / wsum, wsum) } else { (x[v], 0.1) }
                })
                .collect();
            let gaps: Vec<f64> = layer.windows(2).map(|p| gap(p[0], p[1])).collect();
            let placed = isotonic_with_gaps(&desired, &gaps);
            for (i, &v) in layer.iter().enumerate() {
                x[v] = placed[i];
            }
        }
    }

    // Normalize and compute y.
    let min_x = (0..total).map(|v| x[v] - vsize[v].0 / 2.0).fold(f64::INFINITY, f64::min);
    for xv in x.iter_mut() {
        *xv += opts.margin - min_x;
    }
    let mut layer_y = Vec::with_capacity(nlayers);
    let mut cur = opts.margin;
    for layer in &layers {
        let h = layer.iter().map(|&v| vsize[v].1).fold(0.0, f64::max).max(1.0);
        layer_y.push(cur + h / 2.0);
        cur += h + opts.layer_gap;
    }
    let height = cur - opts.layer_gap + opts.margin;
    let width = (0..total).map(|v| x[v] + vsize[v].0 / 2.0).fold(0.0, f64::max) + opts.margin;
    let flip_y = |y: f64| if opts.direction == Direction::BottomUp { height - y } else { y };

    let mut placed: Vec<Placed> = (0..n)
        .map(|v| {
            let (px, py) = (x[v], flip_y(layer_y[vlayer[v]]));
            let (px, py) = if transpose { (py, px) } else { (px, py) };
            Placed {
                id: nodes[v].id.clone(),
                x: round2(px),
                y: round2(py),
                width: nodes[v].width,
                height: nodes[v].height,
                layer: vlayer[v],
            }
        })
        .collect();
    placed.sort_by_key(|p| index[p.id.as_str()]);

    let routes = dag
        .iter()
        .zip(&chains)
        .map(|(&(a, b, reversed), chain)| {
            let half = |v: usize| vsize[v].1 / 2.0;
            let mut pts: Vec<(f64, f64)> = Vec::with_capacity(chain.len());
            for (k, &v) in chain.iter().enumerate() {
                let y = layer_y[vlayer[v]];
                let y = if k == 0 {
                    y + half(v)
                } else if k + 1 == chain.len() {
                    y - half(v)
                } else {
                    y
                };
                let y = flip_y(y);
                let p = if transpose { (y, x[v]) } else { (x[v], y) };
                pts.push((round2(p.0), round2(p.1)));
            }
            let (from, to) = if reversed {
                pts.reverse();
                (nodes[b].id.clone(), nodes[a].id.clone())
            } else {
                (nodes[a].id.clone(), nodes[b].id.clone())
            };
            Route { from, to, points: pts, reversed }
        })
        .collect();
    let (width, height) = if transpose { (height, width) } else { (width, height) };
    Layout { nodes: placed, edges: routes, width: round2(width), height: round2(height), crossings: best_cross }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Eades-Lin-Smyth: a vertex order in which few edges point backwards.
fn greedy_fas_order(n: usize, es: &[(usize, usize)]) -> Vec<usize> {
    let mut out_n: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_n: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b) in es {
        out_n[a].push(b);
        in_n[b].push(a);
    }
    let mut alive = vec![true; n];
    let mut outdeg: Vec<usize> = out_n.iter().map(Vec::len).collect();
    let mut indeg: Vec<usize> = in_n.iter().map(Vec::len).collect();
    let mut s1 = Vec::with_capacity(n);
    let mut s2 = Vec::new();
    let mut remaining = n;
    let remove = |v: usize, alive: &mut Vec<bool>, outdeg: &mut Vec<usize>, indeg: &mut Vec<usize>| {
        alive[v] = false;
        for &w in &out_n[v] {
            indeg[w] = indeg[w].saturating_sub(1);
        }
        for &w in &in_n[v] {
            outdeg[w] = outdeg[w].saturating_sub(1);
        }
    };
    while remaining > 0 {
        let mut progress = true;
        while progress {
            progress = false;
            for v in 0..n {
                if alive[v] && outdeg[v] == 0 {
                    s2.push(v);
                    remove(v, &mut alive, &mut outdeg, &mut indeg);
                    remaining -= 1;
                    progress = true;
                }
            }
            for v in 0..n {
                if alive[v] && indeg[v] == 0 {
                    s1.push(v);
                    remove(v, &mut alive, &mut outdeg, &mut indeg);
                    remaining -= 1;
                    progress = true;
                }
            }
        }
        if remaining == 0 {
            break;
        }
        let pick =
            (0..n).filter(|&v| alive[v]).max_by_key(|&v| (outdeg[v] as i64 - indeg[v] as i64, std::cmp::Reverse(v)));
        if let Some(v) = pick {
            s1.push(v);
            remove(v, &mut alive, &mut outdeg, &mut indeg);
            remaining -= 1;
        }
    }
    s2.reverse();
    s1.extend(s2);
    s1
}

/// Longest-path layering of a DAG, with sources moved down next to their
/// successors.
fn assign_layers(n: usize, dag: &[(usize, usize, bool)]) -> Vec<usize> {
    let mut indeg = vec![0usize; n];
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut inc: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b, _) in dag {
        indeg[b] += 1;
        out[a].push(b);
        inc[b].push(a);
    }
    let mut layer = vec![0usize; n];
    let mut queue: Vec<usize> = (0..n).filter(|&v| indeg[v] == 0).collect();
    let mut topo = Vec::with_capacity(n);
    let mut deg = indeg.clone();
    while let Some(v) = queue.pop() {
        topo.push(v);
        for &w in &out[v] {
            layer[w] = layer[w].max(layer[v] + 1);
            deg[w] -= 1;
            if deg[w] == 0 {
                queue.push(w);
            }
        }
    }
    for &v in topo.iter().rev() {
        if inc[v].is_empty()
            && let Some(m) = out[v].iter().map(|&w| layer[w]).min()
        {
            layer[v] = m.saturating_sub(1);
        }
    }
    layer
}

/// Re-layers so that no layer is wider than `max` (unless a single node is):
/// nodes are placed in order of their longest-path layer, each on the first
/// layer below all its predecessors that still has room.
fn bound_width(
    n: usize,
    dag: &[(usize, usize, bool)],
    natural: &[usize],
    widths: &[f64],
    max: f64,
    gap: f64,
) -> Vec<usize> {
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b, _) in dag {
        preds[b].push(a);
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&v| (natural[v], v));
    let mut layer = vec![usize::MAX; n];
    let mut used: Vec<f64> = Vec::new();
    for v in order {
        // Predecessors come first in `order` because their natural layer is
        // smaller.
        let mut l = preds[v].iter().map(|&p| layer[p].wrapping_add(1)).max().unwrap_or(0);
        loop {
            if used.len() <= l {
                used.resize(l + 1, 0.0);
            }
            if used[l] == 0.0 || used[l] + gap + widths[v] <= max {
                break;
            }
            l += 1;
        }
        used[l] += if used[l] == 0.0 { widths[v] } else { gap + widths[v] };
        layer[v] = l;
    }
    layer
}

fn positions(layers: &[Vec<usize>], total: usize) -> Vec<usize> {
    let mut p = vec![0usize; total];
    for layer in layers {
        for (i, &v) in layer.iter().enumerate() {
            p[v] = i;
        }
    }
    p
}

/// Crossings between two adjacent layers.
fn crossings_between(upper: &[usize], lower: &[usize], succ: &[Vec<usize>], pos: &[usize]) -> usize {
    let lower_set: std::collections::HashSet<usize> = lower.iter().copied().collect();
    let mut segs: Vec<(usize, usize)> = Vec::new();
    for &u in upper {
        for &w in &succ[u] {
            if lower_set.contains(&w) {
                segs.push((pos[u], pos[w]));
            }
        }
    }
    segs.sort_unstable();
    // Count inversions of the lower endpoints (merge sort).
    let mut ys: Vec<usize> = segs.into_iter().map(|(_, y)| y).collect();
    inversions(&mut ys)
}

fn inversions(v: &mut [usize]) -> usize {
    let n = v.len();
    if n < 2 {
        return 0;
    }
    let mid = n / 2;
    let mut count = inversions(&mut v[..mid]) + inversions(&mut v[mid..]);
    let mut merged = Vec::with_capacity(n);
    let (mut i, mut j) = (0, mid);
    while i < mid && j < n {
        if v[i] <= v[j] {
            merged.push(v[i]);
            i += 1;
        } else {
            merged.push(v[j]);
            count += mid - i;
            j += 1;
        }
    }
    merged.extend_from_slice(&v[i..mid]);
    merged.extend_from_slice(&v[j..n]);
    v.copy_from_slice(&merged);
    count
}

fn count_all(layers: &[Vec<usize>], succ: &[Vec<usize>], total: usize) -> usize {
    let pos = positions(layers, total);
    layers.windows(2).map(|w| crossings_between(&w[0], &w[1], succ, &pos)).sum()
}

/// Swaps neighbours while that reduces crossings with both adjacent layers.
fn transpose_pass(layers: &mut [Vec<usize>], succ: &[Vec<usize>], pred: &[Vec<usize>], total: usize) {
    let nl = layers.len();
    let mut improved = true;
    let mut guard = 0;
    while improved && guard < 8 {
        improved = false;
        guard += 1;
        for l in 0..nl {
            let len = layers[l].len();
            for i in 0..len.saturating_sub(1) {
                let pos = positions(layers, total);
                let (a, b) = (layers[l][i], layers[l][i + 1]);
                let pair = |x: usize, y: usize| -> usize {
                    // Crossings among edges of x and y with each neighbour
                    // layer, x left of y.
                    let mut c = 0;
                    for ns in [&pred, &succ] {
                        for &p in &ns[x] {
                            for &q in &ns[y] {
                                if pos[p] > pos[q] {
                                    c += 1;
                                }
                            }
                        }
                    }
                    c
                };
                if pair(b, a) < pair(a, b) {
                    layers[l].swap(i, i + 1);
                    improved = true;
                }
            }
        }
    }
}

/// Positions as close as possible (weighted least squares) to `desired`,
/// keeping the order and the minimum gaps: isotonic regression on
/// `x_i - offset_i`, solved by pooling adjacent violators.
fn isotonic_with_gaps(desired: &[(f64, f64)], gaps: &[f64]) -> Vec<f64> {
    let n = desired.len();
    let mut offset = vec![0.0f64; n];
    for i in 1..n {
        offset[i] = offset[i - 1] + gaps[i - 1];
    }
    // Blocks: (weighted mean, total weight, count).
    let mut blocks: Vec<(f64, f64, usize)> = Vec::with_capacity(n);
    for i in 0..n {
        let (d, w) = desired[i];
        let mut cur = (d - offset[i], w.max(1e-6), 1usize);
        while let Some(&(m, wt, c)) = blocks.last() {
            if m <= cur.0 {
                break;
            }
            blocks.pop();
            let tw = wt + cur.1;
            cur = ((m * wt + cur.0 * cur.1) / tw, tw, c + cur.2);
        }
        blocks.push(cur);
    }
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    for (m, _, c) in blocks {
        for _ in 0..c {
            out.push(m + offset[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(ids: &[&str], es: &[(&str, &str)]) -> (Vec<LNode>, Vec<LEdge>) {
        (
            ids.iter().map(|i| LNode { id: i.to_string(), width: 40.0, height: 20.0 }).collect(),
            es.iter().map(|(a, b)| LEdge { from: a.to_string(), to: b.to_string() }).collect(),
        )
    }

    fn node<'a>(l: &'a Layout, id: &str) -> &'a Placed {
        l.nodes.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("{id}"))
    }

    #[test]
    fn chain_and_diamond() {
        let (ns, es) = g(&["a", "b", "c", "d"], &[("a", "b"), ("a", "c"), ("b", "d"), ("c", "d")]);
        let l = layout(&ns, &es, &Options::default());
        assert_eq!(node(&l, "a").layer, 0);
        assert_eq!(node(&l, "d").layer, 2);
        assert!(node(&l, "a").y < node(&l, "b").y && node(&l, "b").y < node(&l, "d").y);
        assert_eq!(l.crossings, 0);
        // a sits between b and c.
        let (xa, xb, xc) = (node(&l, "a").x, node(&l, "b").x, node(&l, "c").x);
        assert!(xb.min(xc) <= xa && xa <= xb.max(xc));
        // Nodes in a layer do not overlap.
        assert!((xb - xc).abs() >= 40.0 + 22.0 - 1e-6);
    }

    #[test]
    fn cycles_and_long_edges() {
        let (ns, es) = g(&["a", "b", "c"], &[("a", "b"), ("b", "c"), ("c", "a"), ("a", "c")]);
        let l = layout(&ns, &es, &Options::default());
        assert_eq!(l.edges.len(), 4);
        assert_eq!(l.edges.iter().filter(|e| e.reversed).count(), 1);
        // Every route starts at its source and ends at its target.
        for e in &l.edges {
            let (s, t) = (node(&l, &e.from), node(&l, &e.to));
            let first = e.points.first().unwrap();
            let last = e.points.last().unwrap();
            assert!((first.0 - s.x).abs() < 1e-6, "{e:?}");
            assert!((last.0 - t.x).abs() < 1e-6, "{e:?}");
        }
        let long = l.edges.iter().find(|e| e.from == "a" && e.to == "c").unwrap();
        assert_eq!(long.points.len(), 3, "one dummy node on the long edge");
    }

    #[test]
    fn removes_avoidable_crossings() {
        // Two parallel chains given in an order that crosses.
        let (ns, es) = g(&["a", "b", "c", "d"], &[("a", "d"), ("b", "c")]);
        let l = layout(&ns, &es, &Options::default());
        assert_eq!(l.crossings, 0);
        let (ns, es) = g(
            &["r", "x1", "x2", "x3", "y1", "y2", "y3"],
            &[("r", "x1"), ("r", "x2"), ("r", "x3"), ("x1", "y3"), ("x2", "y2"), ("x3", "y1")],
        );
        let l = layout(&ns, &es, &Options::default());
        assert_eq!(l.crossings, 0);
    }

    #[test]
    fn directions() {
        let (ns, es) = g(&["a", "b"], &[("a", "b")]);
        let up = layout(&ns, &es, &Options { direction: Direction::BottomUp, ..Options::default() });
        assert!(node(&up, "a").y > node(&up, "b").y);
        let lr = layout(&ns, &es, &Options { direction: Direction::LeftRight, ..Options::default() });
        assert!(node(&lr, "a").x < node(&lr, "b").x);
        assert!((node(&lr, "a").y - node(&lr, "b").y).abs() < 1e-6);
    }

    #[test]
    fn bounded_width_layering() {
        let ids: Vec<String> = (0..10).map(|i| format!("s{i}")).collect();
        let mut ns: Vec<LNode> = ids.iter().map(|i| LNode { id: i.clone(), width: 100.0, height: 20.0 }).collect();
        ns.push(LNode { id: "t".into(), width: 100.0, height: 20.0 });
        let es: Vec<LEdge> = ids.iter().map(|i| LEdge { from: i.clone(), to: "t".into() }).collect();
        let wide = layout(&ns, &es, &Options::default());
        assert_eq!(node(&wide, "t").layer, 1);
        let narrow = layout(&ns, &es, &Options { max_layer_width: Some(500.0), ..Options::default() });
        let layers = narrow.nodes.iter().map(|p| p.layer).max().unwrap() + 1;
        assert!(layers >= 4, "{layers}");
        // Edges still point down.
        for e in &narrow.edges {
            assert!(node(&narrow, &e.from).layer < node(&narrow, &e.to).layer);
        }
        // Dummy nodes of the long edges take some room, but far less.
        assert!(narrow.width < 0.75 * wide.width, "{} vs {}", narrow.width, wide.width);
    }

    #[test]
    fn isotonic_respects_gaps() {
        let out = isotonic_with_gaps(&[(10.0, 1.0), (10.0, 1.0), (10.0, 1.0)], &[5.0, 5.0]);
        assert_eq!(out, vec![5.0, 10.0, 15.0]);
        let out = isotonic_with_gaps(&[(0.0, 1.0), (100.0, 1.0)], &[5.0]);
        assert_eq!(out, vec![0.0, 100.0]);
    }
}
