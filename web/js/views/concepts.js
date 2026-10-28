// Concepts and references of the knowledge base.

import { api, h, mount, loading, errorBox, badge, conceptLink, refLink, empty, fmtDate, plural } from "../ui.js";

const KIND_ORDER = ["primitive", "assumption", "construction", "protocol", "notion", "model", "technique", "class", "problem", "world", "barrier", "question", "tool"];

export async function renderList(main, _params, query) {
  const q = h("input", { type: "search", placeholder: "Filter by name, alias or acronym", "aria-label": "Filter", value: query.get("q") || "" });
  const kind = h("select", { "aria-label": "Kind" }, h("option", { value: "" }, "All kinds"), KIND_ORDER.map((k) => h("option", { value: k }, k)));
  const out = h("div", null, loading("Loading"));
  let all = [];
  const draw = () => {
    const needle = q.value.trim().toLowerCase();
    const list = all.filter((c) => (!kind.value || c.kind === kind.value) && (!needle || c.name.toLowerCase().includes(needle) || c.id.includes(needle) || c.aliases.some((a) => a.toLowerCase().includes(needle))));
    const groups = new Map();
    for (const c of list) {
      if (!groups.has(c.kind)) groups.set(c.kind, []);
      groups.get(c.kind).push(c);
    }
    mount(
      out,
      list.length
        ? KIND_ORDER.filter((k) => groups.has(k)).map((k) =>
            h(
              "section",
              { style: { marginBottom: "22px" } },
              h("h2", null, `${k[0].toUpperCase()}${k.slice(1)}s`, h("span", { class: "muted small" }, ` ${groups.get(k).length}`)),
              h(
                "div",
                { class: "cards" },
                groups
                  .get(k)
                  .sort((a, b) => a.name.localeCompare(b.name))
                  .map((c) => h("a", { class: "card tight", href: `#/concept/${encodeURIComponent(c.id)}`, style: { color: "inherit", textDecoration: "none" } }, h("b", null, c.name), h("div", { class: "small muted" }, c.summary.length > 140 ? c.summary.slice(0, 140) + "…" : c.summary))),
              ),
            ),
          )
        : empty("No concept matches."),
    );
  };
  q.addEventListener("input", draw);
  kind.addEventListener("change", draw);
  mount(
    main,
    h("div", { class: "page-head" }, h("div", null, h("h1", null, "Concepts"), h("p", { class: "lede" }, "Everything the knowledge base knows by name: primitives, assumptions, constructions, security notions, idealized models, proof techniques, complexity classes, Impagliazzo's worlds, barriers, open questions and formal tools.")), h("div", { class: "row" }, q, kind)),
    out,
  );
  try {
    all = await api.get("/api/kb/concepts");
    draw();
  } catch (e) {
    mount(out, errorBox(e));
  }
}

export async function renderConcept(main, [id]) {
  mount(main, loading("Loading"));
  let d;
  try {
    d = await api.get(`/api/kb/concept/${encodeURIComponent(id)}`);
  } catch (e) {
    mount(main, errorBox(e));
    return;
  }
  const c = d.card.concept;
  const facts = Object.entries(d.card.facts || {});
  const corpus = d.corpus;
  const maxYear = corpus ? Math.max(1, ...corpus.by_year.map((y) => y.count)) : 1;
  mount(
    main,
    h("div", { class: "muted small" }, h("a", { href: "#/concepts" }, "Concepts"), ` / ${c.kind}`),
    h("h1", { style: { marginTop: "6px" } }, c.name),
    h(
      "div",
      { class: "row", style: { marginBottom: "10px" } },
      badge(c.kind, "accent"),
      c.world ? badge(c.world, "") : null,
      (d.areas || []).map((a) => badge(a, "")),
      [...(c.aliases || []), ...(c.acronyms || [])].length ? h("span", { class: "muted small" }, `also: ${[...(c.aliases || []), ...(c.acronyms || [])].join(", ")}`) : null,
    ),
    h("p", { style: { fontFamily: "var(--serif)", fontSize: "1.12rem", maxWidth: "80ch" } }, c.summary),
    h(
      "div",
      { class: "row", style: { margin: "6px 0 18px" } },
      h("a", { class: "btn small", href: `#/ask?q=${encodeURIComponent(`What follows from ${c.name}?`)}` }, "What follows from it"),
      h("a", { class: "btn small", href: `#/ask?q=${encodeURIComponent(`implies(X, ${c.id})`)}` }, "What yields it"),
      h("a", { class: "btn small", href: `#/corpus?topic=${encodeURIComponent(c.id)}` }, "Papers about it"),
      h("span", { class: "mono muted small" }, c.id),
    ),
    h(
      "div",
      { class: "grid-side" },
      h(
        "div",
        { class: "stack" },
        facts.length
          ? h(
              "div",
              { class: "card" },
              h("h3", null, "What the knowledge base says"),
              h("p", { class: "muted small" }, "Statements mentioning this concept: stated with a source, or derived (and then provable on the Ask page)."),
              facts.map(([pred, list]) =>
                h(
                  "div",
                  { style: { marginTop: "10px" } },
                  h("h4", { class: "mono small" }, pred),
                  h(
                    "ul",
                    { style: { margin: 0, paddingLeft: "18px" } },
                    list.map((f) =>
                      h(
                        "li",
                        { class: "small", title: f.note || "" },
                        f.text,
                        f.direct ? (f.cite.length ? [" ", f.cite.map((k, i) => [i ? ", " : "", refLink(k)])] : null) : [" ", h("a", { class: "muted", href: `#/ask?q=${encodeURIComponent(f.atom)}` }, "(derived: proof)")],
                      ),
                    ),
                  ),
                ),
              ),
            )
          : h("div", { class: "notice" }, "The knowledge base has no statements about this concept yet."),
        corpus && corpus.total
          ? h(
              "div",
              { class: "card" },
              h("div", { class: "spread" }, h("h3", null, `${plural(corpus.total, "paper")} in the corpus`), h("a", { class: "small", href: `#/corpus?topic=${encodeURIComponent(c.id)}` }, "search")),
              corpus.by_year.length > 1 ? h("div", null, h("div", { class: "hist", style: { height: "60px" } }, corpus.by_year.map((y) => h("div", { style: { height: `${(100 * y.count) / maxYear}%` }, title: `${y.id}: ${y.count}` }))), h("div", { class: "hist-axis" }, h("span", null, corpus.by_year[0].id), h("span", null, corpus.by_year[corpus.by_year.length - 1].id))) : null,
              corpus.papers.slice(0, 15).map((p) =>
                h("div", { class: "result" }, h("h4", null, h("a", { href: `#/corpus/paper?id=${encodeURIComponent(p.id)}` }, p.title)), h("div", { class: "meta" }, [p.authors.slice(0, 5).join(", "), p.date ? fmtDate(p.date) : null].filter(Boolean).join(" · "))),
              ),
            )
          : null,
      ),
      h(
        "div",
        { class: "stack" },
        d.references.length
          ? h(
              "div",
              { class: "card" },
              h("h4", null, "References"),
              d.references.map((r) =>
                h("div", { class: "small", style: { marginBottom: "8px" } }, h("div", null, refLink(r.reference.key || ""), " ", r.citation), h("div", null, r.links.map((l, i) => [i ? " · " : "", h("a", { href: l.href, target: "_blank", rel: "noopener" }, l.label)]))),
              ),
            )
          : null,
        corpus && corpus.cooccurring.length
          ? h("div", { class: "card" }, h("h4", null, "Often studied with"), h("div", { class: "chips" }, corpus.cooccurring.map((t) => h("a", { class: "chip", href: `#/concept/${encodeURIComponent(t.id)}` }, `${t.name} (${t.count})`))))
          : null,
      ),
    ),
  );
}

export async function renderRef(main, [key]) {
  mount(main, loading("Loading"));
  try {
    const d = await api.get(`/api/kb/ref/${encodeURIComponent(key)}`);
    const r = d.reference;
    mount(
      main,
      h("div", { class: "muted small" }, h("a", { href: "#/concepts" }, "Knowledge base"), ` / reference ${key}`),
      h("h1", { style: { marginTop: "6px" } }, r.title),
      h("div", { class: "muted" }, r.authors.join(", ")),
      h("div", { class: "small", style: { margin: "6px 0 16px" } }, `${r.venue}, ${r.year}`, " · ", d.links.map((l, i) => [i ? " · " : "", h("a", { href: l.href, target: "_blank", rel: "noopener" }, l.label)])),
      h(
        "div",
        { class: "grid2" },
        h(
          "div",
          { class: "card" },
          h("h3", null, "Statements sourced from this paper"),
          d.facts.length ? h("ul", null, d.facts.map((f) => h("li", null, f.display, " ", h("span", { class: "mono muted small" }, f.rule ? `rule ${f.id}` : f.statement)))) : h("p", { class: "muted" }, "None directly; the paper is cited by concepts."),
        ),
        h(
          "div",
          { class: "card" },
          h("h3", null, "Concepts citing it"),
          d.concepts.length ? h("div", { class: "chips" }, d.concepts.map((c) => conceptLink(c)).map((a) => ((a.className = "chip"), a))) : h("p", { class: "muted" }, "None."),
          d.paper ? h("p", { style: { marginTop: "12px" } }, h("a", { href: `#/corpus/paper?id=${encodeURIComponent(d.paper.id)}` }, "In the corpus")) : null,
        ),
      ),
    );
  } catch (e) {
    mount(main, errorBox(e));
  }
}
