// The map of primitives and the inclusion diagram of complexity classes,
// evaluated under the working assumptions.

import { api, h, mount, loading, errorBox, badge, conceptLink, refLink, clear } from "../ui.js";
import { assumeBar, getHypotheses } from "../state.js";
import { graphView } from "../graph.js";
import { proofView } from "../proof.js";

const KINDS = ["primitive", "assumption", "construction", "protocol", "model", "notion"];

async function conceptPanel(id, extra) {
  const panel = h("div", { class: "card side-panel" }, loading("Loading"));
  try {
    const c = await api.get(`/api/kb/concept/${encodeURIComponent(id)}`);
    const card = c.card;
    const facts = Object.entries(card.facts || {});
    mount(
      panel,
      h("div", { class: "muted small" }, card.concept.kind, card.concept.world ? ` · ${card.concept.world}` : ""),
      h("h3", null, conceptLink(card.concept.id, card.concept.name)),
      h("p", null, card.concept.summary),
      extra || null,
      h(
        "div",
        { class: "row", style: { margin: "8px 0" } },
        h("a", { class: "btn small", href: `#/ask?q=${encodeURIComponent(`What follows from ${card.concept.name}?`)}` }, "What follows"),
        h("a", { class: "btn small", href: `#/ask?q=${encodeURIComponent(`implies(X, ${card.concept.id})`)}` }, "What yields it"),
        h("a", { class: "btn small", href: `#/concept/${encodeURIComponent(card.concept.id)}` }, "Everything"),
      ),
      facts.slice(0, 6).map(([pred, list]) =>
        h(
          "div",
          { style: { marginTop: "8px" } },
          h("h4", { class: "mono small" }, pred),
          h(
            "ul",
            { style: { margin: 0, paddingLeft: "18px" } },
            list.slice(0, 8).map((f) => h("li", { class: "small" }, f.text, f.direct ? null : h("span", { class: "muted" }, " (derived)"), f.cite && f.cite.length ? [" ", f.cite.map((k) => refLink(k))] : null)),
            list.length > 8 ? h("li", { class: "muted small" }, `${list.length - 8} more`) : null,
          ),
        ),
      ),
      c.corpus && c.corpus.total ? h("p", { class: "small", style: { marginTop: "10px" } }, h("a", { href: `#/concept/${encodeURIComponent(id)}` }, `${c.corpus.total} papers in the corpus`)) : null,
    );
  } catch (e) {
    mount(panel, errorBox(e));
  }
  return panel;
}

export async function renderPrimitives(main) {
  const graphBox = h("div", null, loading("Building the map"));
  const side = h("div", null, h("div", { class: "card side-panel muted" }, "Select a node to see what the knowledge base says about it."));
  const notes = h("div");
  const search = h("input", { type: "search", placeholder: "Find a primitive", "aria-label": "Find a primitive" });
  const kindBoxes = KINDS.map((k) => {
    const cb = h("input", { type: "checkbox", value: k });
    cb.checked = ["primitive", "assumption"].includes(k);
    return [k, cb];
  });
  let view = null;
  let data = null;
  const bar = assumeBar({ onChange: () => load() });

  const select = async (n) => {
    if (!n || n.id.startsWith("joint:")) return;
    view.focus(n.id);
    const status = n.status && n.status !== "unknown" ? h("p", null, badge(n.status === "holds" ? "holds under the assumptions" : n.status === "fails" ? "fails under the assumptions" : "both holds and fails: contradiction", n.status === "holds" ? "ok" : "bad")) : null;
    mount(side, await conceptPanel(n.id, status));
  };

  const load = async () => {
    mount(graphBox, loading("Building the map"));
    const kinds = kindBoxes.filter(([, cb]) => cb.checked).map(([k]) => k);
    try {
      data = await api.post("/api/map/crypto", { hypotheses: getHypotheses(), kinds });
      const g = data.graph;
      view = graphView({
        nodes: g.nodes,
        edges: g.edges.map((e) => ({ ...e, title: `${e.kind.replace("_", " ")}${e.cite.length ? ` [${e.cite.join(", ")}]` : ""}${e.hypothetical ? " (from your assumptions)" : ""}` })),
        layout: data.layout,
        height: Math.max(560, window.innerHeight - 260),
        nodeClass: (n) => `k-${n.kind} s-${n.status} ${n.id.startsWith("joint:") ? "joint" : ""}`,
        edgeClass: (e) => `e-${e.kind} ${e.hypothetical ? "hyp" : ""}`,
        title: (n) => (n.id.startsWith("joint:") ? `joint construction: ${n.label}` : `${n.label} (${n.kind}${n.status !== "unknown" ? `, ${n.status}` : ""})`),
        onNodeClick: select,
        onBackgroundClick: () => view && view.focus(null),
        legend: [
          ["black-box construction", "1.5px solid var(--muted)"],
          ["construction (not known black-box)", "1.5px dashed var(--muted)"],
          ["black-box separation", "1.5px dotted var(--bad)"],
          ["holds", "node:var(--ok)"],
          ["fails", "node:var(--bad)"],
        ],
      });
      mount(graphBox, view);
      clear(notes);
      if (data.contradictions.length) {
        notes.append(h("div", { class: "card" }, h("h3", null, "The assumptions are contradictory"), data.contradictions.map((p) => proofView(p))));
      }
    } catch (e) {
      mount(graphBox, errorBox(e));
    }
  };

  search.addEventListener("input", () => {
    if (!view || !data) return;
    const q = search.value.trim().toLowerCase();
    const ids = new Set(q ? data.graph.nodes.filter((n) => n.label.toLowerCase().includes(q) || n.id.includes(q)).map((n) => n.id) : []);
    view.mark(ids);
  });
  search.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || !data) return;
    const q = search.value.trim().toLowerCase();
    const n = data.graph.nodes.find((x) => x.label.toLowerCase().includes(q) || x.id === q);
    if (n) {
      view.center(n.id);
      select(n);
    }
  });
  for (const [, cb] of kindBoxes) cb.addEventListener("change", load);

  mount(
    main,
    h(
      "div",
      { class: "page-head" },
      h(
        "div",
        null,
        h("h1", null, "Primitives"),
        h("p", { class: "lede" }, "Black-box constructions, other constructions and black-box separations between primitives and assumptions, as stated in the knowledge base. Add assumptions to see what then holds or fails."),
      ),
      h("div", { class: "row" }, search),
    ),
    bar,
    h("div", { class: "row", style: { margin: "10px 0" } }, h("span", { class: "muted small" }, "Show"), kindBoxes.map(([k, cb]) => h("label", { class: "inline" }, cb, k))),
    h("div", { class: "grid-side" }, h("div", null, graphBox, notes), side),
  );
  await load();
  return () => bar.dispose();
}

export async function renderComplexity(main) {
  const graphBox = h("div", null, loading("Building the diagram"));
  const worldsBox = h("div");
  const notes = h("div");
  const side = h("div");
  let view = null;
  const bar = assumeBar({ onChange: () => load() });

  const load = async () => {
    mount(graphBox, loading("Building the diagram"));
    try {
      const d = await api.post("/api/map/complexity", { hypotheses: getHypotheses() });
      const g = d.map.graph;
      view = graphView({
        nodes: g.nodes,
        edges: g.edges.map((e) => ({ ...e, title: `${e.from} ${e.kind === "proper" ? "⊊" : "⊆"} ${e.to}${e.cite.length ? ` [${e.cite.join(", ")}]` : ""}${e.hypothetical ? " (from your assumptions)" : ""}` })),
        layout: d.layout,
        height: Math.max(600, window.innerHeight - 240),
        nodeClass: (n) => `k-class ${n.changed ? "changed" : ""}`,
        edgeClass: (e) => `e-${e.kind} ${e.hypothetical ? "hyp" : ""}`,
        title: (n) => (n.members && n.members.length ? `${n.label}: equal under the assumptions` : n.label),
        onNodeClick: async (n) => {
          view.focus(n.id);
          mount(side, await conceptPanel(n.id, n.members && n.members.length ? h("p", null, badge(`equal: ${n.members.join(" = ")}`, "hyp")) : null));
        },
        onBackgroundClick: () => view && view.focus(null),
        legend: [
          ["⊆ (inclusion)", "1.5px solid var(--muted)"],
          ["⊊ (known proper)", "2.5px solid var(--ink-2)"],
          ["from your assumptions", "2px solid var(--hyp)"],
          ["merged by a collapse", "node:var(--hyp)"],
        ],
      });
      mount(graphBox, view);
      clear(notes);
      if (d.map.collapses.length) {
        notes.append(
          h(
            "div",
            { class: "notice hyp", style: { marginTop: "12px" } },
            h("b", null, "Collapses under your assumptions: "),
            d.map.collapses.map((c, i) => [i ? "; " : "", c.join(" = ")]),
          ),
        );
      }
      if (d.map.contradictions.length) {
        notes.append(h("div", { class: "card" }, h("h3", null, "Contradiction"), d.map.contradictions.map((p) => proofView(p))));
      }
      mount(worldsBox, worldsView(d.worlds));
    } catch (e) {
      mount(graphBox, errorBox(e));
    }
  };

  mount(
    main,
    h(
      "div",
      { class: "page-head" },
      h(
        "div",
        null,
        h("h1", null, "Complexity"),
        h("p", { class: "lede" }, "The inclusion diagram of complexity classes (larger classes above), with known separations, and Impagliazzo's five worlds plus Obfustopia. Assume P = NP, NP ⊆ P/poly or a counterfactual such as NP-complete graph isomorphism, and see what collapses."),
      ),
    ),
    bar,
    h("div", { class: "grid-side", style: { marginTop: "12px" } }, h("div", null, graphBox, notes), h("div", null, worldsBox, h("div", { style: { marginTop: "14px" } }, side))),
  );
  await load();
  return () => bar.dispose();
}

function worldsView(worlds) {
  return h(
    "div",
    { class: "card" },
    h("h3", null, "Impagliazzo's worlds"),
    h("p", { class: "muted small" }, "Which worlds the assumptions rule out, and which they guarantee we are at least in."),
    worlds.map((w) => {
      const state = w.excluded ? badge("excluded", "bad") : w.at_least ? badge("at least", "ok") : badge("open", "");
      const proof = w.excluded || w.at_least;
      const det = proof ? h("details", null, h("summary", { class: "small" }, "proof"), proofView(proof, { compact: true })) : null;
      return h("div", { style: { padding: "8px 0", borderTop: "1px solid var(--rule)" } }, h("div", { class: "spread" }, h("b", null, conceptLink(w.id, w.name)), state), h("div", { class: "small muted" }, w.summary), det);
    }),
  );
}
