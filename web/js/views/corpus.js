// Corpus: papers from news.snark.express and other sources, searchable by
// knowledge-base concept, with sync, import and statistics.

import { api, h, mount, loading, errorBox, badge, conceptLink, refLink, empty, toast, ago, fmtDate, query as qs, clear, plural } from "../ui.js";
import { refreshStatus } from "../app.js";

function snarkExpressUrl(p) {
  if (p.snark_express_id === undefined || p.snark_express_id === null) return null;
  const host = (p.sources || []).find((x) => x.endsWith("snark.express")) || "news.snark.express";
  return `https://${host}/paper/${p.snark_express_id}`;
}

const BREAKS = new Set(["breaks"]);
export function relationBadges(p) {
  const inc = p.incoming || [];
  return [
    inc.some((k) => BREAKS.has(k)) ? badge("reported broken", "bad", "A paper on SNARK Express is recorded as breaking this one") : null,
    inc.includes("supersedes") ? badge("superseded", "warn") : null,
    inc.includes("fixes") ? badge("has a fix", "accent") : null,
  ];
}

function relationList(p) {
  const rels = p.relations || [];
  if (!rels.length) return null;
  return h(
    "div",
    { class: "card" },
    h("h3", null, "Relations on SNARK Express"),
    h("p", { class: "muted small" }, "Recorded by SNARK Express users, each with a link to the evidence. These are reports, not knowledge-base facts."),
    h(
      "ul",
      null,
      rels.map((r) => {
        const verb = r.direction === "in" ? { breaks: "Broken by", fixes: "Fixed by", improves: "Improved by", implements: "Implemented by", supersedes: "Superseded by" }[r.kind] || r.kind : `${r.kind[0].toUpperCase()}${r.kind.slice(1)}`;
        return h(
          "li",
          { style: { marginBottom: "6px" } },
          r.direction === "in" && r.kind === "breaks" ? badge("breaks this paper", "bad") : badge(r.kind, r.kind === "breaks" ? "bad" : "accent"),
          " ",
          `${verb} `,
          r.other_url ? h("a", { href: r.other_url, target: "_blank", rel: "noopener" }, r.other_title) : r.other_title,
          r.evidence ? [" (", h("a", { href: r.evidence, target: "_blank", rel: "noopener" }, "evidence"), ")"] : null,
          r.note ? h("div", { class: "small muted" }, r.note) : null,
        );
      }),
    ),
  );
}

function paperLinks(p) {
  const se = snarkExpressUrl(p);
  return [
    se ? h("a", { href: se, target: "_blank", rel: "noopener" }, `SNARK Express${p.votes !== undefined && p.votes !== null ? ` (${p.votes} votes)` : ""}`) : null,
    p.url ? h("a", { href: p.url, target: "_blank", rel: "noopener" }, p.eprint ? `ePrint ${p.eprint}` : p.arxiv ? `arXiv ${p.arxiv}` : "page") : null,
    p.pdf_url ? h("a", { href: p.pdf_url, target: "_blank", rel: "noopener" }, "PDF") : null,
    p.doi ? h("a", { href: `https://doi.org/${p.doi}`, target: "_blank", rel: "noopener" }, "DOI") : null,
    p.kb_ref ? h("span", null, "cited in the knowledge base as ", refLink(p.kb_ref)) : null,
  ]
    .filter(Boolean)
    .flatMap((x, i) => (i ? [" · ", x] : [x]));
}

function hitView(hit, names) {
  const p = hit.paper;
  return h(
    "div",
    { class: "result" },
    h("h4", null, h("a", { href: `#/corpus/paper?id=${encodeURIComponent(p.id)}` }, p.title), " ", relationBadges(p)),
    h("div", { class: "meta" }, [p.authors.slice(0, 6).join(", ") + (p.authors.length > 6 ? ", et al." : ""), p.date ? fmtDate(p.date) : null, p.venue].filter(Boolean).join(" · ")),
    hit.snippet ? h("div", { class: "snip" }, hit.snippet) : p.abstract ? h("div", { class: "snip" }, p.abstract.length > 280 ? p.abstract.slice(0, 280) + "…" : p.abstract) : null,
    p.topics && p.topics.length
      ? h("div", { class: "chips", style: { margin: "5px 0" } }, p.topics.slice(0, 7).map((t) => h("a", { class: "chip", href: `#/concept/${encodeURIComponent(t)}` }, (names && names[t]) || t)))
      : null,
    h("div", { class: "small muted" }, paperLinks(p)),
  );
}

export async function render(main, _params, query) {
  const statsBox = h("div", null, loading("Loading"));
  const results = h("div");
  const syncBox = h("div");
  const q = h("input", { type: "search", placeholder: "Search titles, abstracts and concepts (try: IOP, folding schemes, Fiat-Shamir)", style: { flex: "1" }, "aria-label": "Search" });
  const area = h("select", { "aria-label": "Area" }, h("option", { value: "" }, "All areas"));
  const yearFrom = h("input", { type: "number", placeholder: "from", style: { width: "84px" }, min: "1900", max: "2100", "aria-label": "From year" });
  const yearTo = h("input", { type: "number", placeholder: "to", style: { width: "84px" }, min: "1900", max: "2100", "aria-label": "To year" });
  const sort = h("select", { "aria-label": "Sort" }, h("option", { value: "relevance" }, "Relevance"), h("option", { value: "newest" }, "Newest"), h("option", { value: "oldest" }, "Oldest"));
  let topic = query.get("topic") || "";
  const topicChip = h("span");
  let names = {};
  let offset = 0;

  const search = async (append = false) => {
    if (!append) offset = 0;
    const params = { q: q.value.trim(), area: area.value, topic, year_from: yearFrom.value, year_to: yearTo.value, sort: sort.value, limit: 25, offset };
    history.replaceState(null, "", `#/corpus?${qs({ q: params.q, topic })}`);
    if (!append) mount(results, loading("Searching"));
    try {
      const r = await api.get("/api/corpus/search", params);
      if (!append) clear(results);
      else results.querySelector(".more")?.remove();
      if (!append) {
        results.append(
          h(
            "div",
            { class: "spread", style: { margin: "6px 0" } },
            h("span", { class: "muted small" }, `${plural(r.total, "paper")}`, r.concepts.length ? ["; expanded with ", r.concepts.map((c, i) => [i ? ", " : "", conceptLink(c, names[c])])] : null),
          ),
        );
      }
      for (const hit of r.hits) results.append(hitView(hit, names));
      offset += r.hits.length;
      if (offset < r.total) results.append(h("div", { class: "more", style: { textAlign: "center", marginTop: "12px" } }, h("button", { type: "button", onclick: () => search(true) }, "More")));
      if (!r.total) results.append(empty("Nothing found."));
    } catch (e) {
      mount(results, errorBox(e));
    }
  };
  let timer = null;
  q.addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(() => search(), 250);
  });
  for (const el of [area, sort, yearFrom, yearTo]) el.addEventListener("change", () => search());

  const renderTopicChip = () => {
    mount(topicChip, topic ? h("span", { class: "chip" }, `concept: ${names[topic] || topic}`, h("button", { class: "x", type: "button", onclick: () => ((topic = ""), renderTopicChip(), search()) }, "×")) : null);
  };

  const loadStats = async () => {
    try {
      const d = await api.get("/api/corpus/stats");
      const st = d.stats;
      for (const t of st.topics) names[t.id] = t.name;
      if (area.options.length === 1) for (const a of d.areas) area.append(h("option", { value: a.id }, a.name));
      mount(syncBox, syncPanel(d, () => (loadStats(), search(), refreshStatus())));
      mount(statsBox, statsView(st, (t) => ((topic = t), renderTopicChip(), search()), (a) => ((area.value = a), search())));
      renderTopicChip();
    } catch (e) {
      mount(statsBox, errorBox(e));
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
        h("h1", null, "Corpus"),
        h(
          "p",
          { class: "lede" },
          "Papers from news.snark.express and other paper sites, together with every paper the knowledge base cites. Each paper is classified by the concepts it is about, so a search for a concept finds the papers however they name it.",
        ),
      ),
    ),
    syncBox,
    h(
      "div",
      { class: "grid-side", style: { marginTop: "16px" } },
      h("div", null, h("div", { class: "row" }, q, area, yearFrom, yearTo, sort), h("div", { style: { marginTop: "8px" } }, topicChip), results),
      statsBox,
    ),
  );
  q.value = query.get("q") || "";
  await loadStats();
  await search();
}

function syncPanel(d, done) {
  const url = h("input", { type: "url", value: d.default_url, style: { flex: "1", minWidth: "260px" }, "aria-label": "Paper site" });
  const enrich = h("input", { type: "checkbox" });
  const out = h("div");
  const btn = h("button", { class: "primary", type: "button" }, "Sync");
  const file = h("input", { type: "file", class: "hidden", accept: ".xml,.rss,.atom,.json,.html,.htm,.txt" });
  btn.addEventListener("click", async () => {
    btn.disabled = true;
    mount(out, loading(`Contacting ${url.value}`));
    try {
      const r = await api.post("/api/corpus/sync", { url: url.value, enrich: enrich.checked });
      mount(out, syncResult(r));
      done();
    } catch (e) {
      mount(out, errorBox(e));
    } finally {
      btn.disabled = false;
    }
  });
  file.addEventListener("change", async () => {
    const f = file.files[0];
    if (!f) return;
    mount(out, loading(`Importing ${f.name}`));
    try {
      const r = await api.post(`/api/corpus/import?name=${encodeURIComponent(f.name)}`, await f.text(), { "Content-Type": f.type || "text/plain" });
      mount(out, h("div", { class: "notice ok" }, `${f.name}: read as ${r.format}, ${plural(r.received, "record")}, ${r.merge.added} new, ${r.merge.updated} updated. The corpus has ${r.total} papers.`));
      done();
    } catch (e) {
      mount(out, errorBox(e));
    }
  });
  const last = d.stats.last_sync;
  return h(
    "div",
    { class: "card" },
    h("div", { class: "row" }, h("b", null, "Source"), url, h("label", { class: "inline", title: "Fetch abstracts from arXiv and IACR ePrint landing pages" }, enrich, "fill in abstracts"), btn, h("button", { type: "button", onclick: () => file.click() }, "Import a file"), file),
    h(
      "p",
      { class: "muted small", style: { margin: "8px 0 0" } },
      "Kurt finds the site's feeds by itself (RSS, Atom, JSON Feed or a JSON API) and otherwise reads the paper links on its pages. If the site cannot be reached from where Kurt runs, save its feed or page in a browser and import the file.",
    ),
    last ? h("div", { class: `small ${last.error ? "" : "muted"}`, style: { marginTop: "6px" } }, last.error ? h("div", { class: "notice warn" }, `Last sync ${ago(last.at)}: ${last.error}`) : `Last sync ${ago(last.at)}: ${last.received} papers from ${last.endpoint || last.source}, ${last.added} new, ${last.updated} updated.`) : null,
    out,
  );
}

function syncResult(r) {
  const s = r.site;
  return h(
    "div",
    { class: "stack", style: { marginTop: "10px" } },
    h("div", { class: `notice ${r.received ? "ok" : s.reachable ? "warn" : "bad"}` }, r.summary, r.received ? `. ${r.merge.added} new, ${r.merge.updated} updated; the corpus has ${r.total} papers.` : ""),
    r.enrich ? h("div", { class: "small muted" }, `Abstracts filled in for ${r.enrich.enriched} of ${r.enrich.requested} papers.`, r.enrich.errors.length ? ` ${r.enrich.errors[0]}` : "") : null,
    h(
      "details",
      null,
      h("summary", { class: "small" }, `${s.attempts.length} requests`),
      h(
        "table",
        null,
        h("tbody", null, s.attempts.map((a) => h("tr", null, h("td", { class: "mono small" }, a.url), h("td", { class: "small" }, a.error ? h("span", { style: { color: "var(--bad)" } }, describeError(a.error)) : `${a.format}, ${plural(a.papers, "paper")}`)))),
      ),
    ),
  );
}

function describeError(e) {
  switch (e.kind) {
    case "host_not_found":
      return `${e.host} could not be resolved (network policy?)`;
    case "blocked":
      return `refused by the network proxy (${e.detail})`;
    case "status":
      return `HTTP ${e.status}`;
    case "connection":
      return `connection failed: ${e.detail}`;
    default:
      return e.detail || e.kind;
  }
}

function statsView(st, onTopic, onArea) {
  const maxArea = Math.max(1, ...st.areas.map((a) => a.count));
  const years = st.years.filter((y) => Number(y.id) >= 1975);
  const maxYear = Math.max(1, ...years.map((y) => y.count));
  return h(
    "div",
    { class: "stack" },
    h(
      "div",
      { class: "card" },
      h("div", { class: "big" }, st.papers),
      h("div", { class: "muted small" }, `papers; ${st.with_abstract} with abstracts, ${st.with_pdf} with a PDF link`),
      h("div", { class: "chips", style: { marginTop: "8px" } }, st.sources.map((s) => h("span", { class: "chip plain" }, `${s.id === "kb" ? "bibliography" : s.id}: ${s.count}`))),
    ),
    h(
      "div",
      { class: "card" },
      h("h4", null, "Areas"),
      h(
        "div",
        { class: "bars" },
        st.areas.map((a) =>
          h("div", { class: "bar", onclick: () => onArea(a.id), title: `Show ${a.name}` }, h("div", { class: "track" }, h("div", { class: "fill", style: { width: `${(100 * a.count) / maxArea}%` } }), h("span", { class: "lbl" }, a.name)), h("span", { class: "num" }, a.count)),
        ),
      ),
    ),
    years.length
      ? h(
          "div",
          { class: "card" },
          h("h4", null, "Papers by year"),
          h("div", { class: "hist", title: "papers per year" }, years.map((y) => h("div", { style: { height: `${(100 * y.count) / maxYear}%` }, title: `${y.id}: ${y.count}` }))),
          h("div", { class: "hist-axis" }, h("span", null, years[0].id), h("span", null, years[years.length - 1].id)),
        )
      : null,
    st.rising.length
      ? h("div", { class: "card" }, h("h4", null, "Rising in the last twelve months"), h("div", { class: "chips" }, st.rising.map((t) => h("button", { class: "chip", type: "button", onclick: () => onTopic(t.id) }, `${t.name} (${t.count})`))))
      : null,
    h("div", { class: "card" }, h("h4", null, "Most frequent concepts"), h("div", { class: "chips" }, st.topics.slice(0, 30).map((t) => h("button", { class: "chip", type: "button", onclick: () => onTopic(t.id) }, `${t.name} (${t.count})`)))),
  );
}

export async function renderPaper(main, _params, query) {
  const id = query.get("id");
  mount(main, loading("Loading"));
  let d;
  try {
    d = await api.get("/api/corpus/paper", { id });
  } catch (e) {
    mount(main, errorBox(e));
    return;
  }
  const p = d.paper;
  const openBox = h("div");
  const open = async () => {
    mount(openBox, loading("Downloading and reading the PDF"));
    try {
      const r = await api.post("/api/papers/fetch", { corpus_id: p.id });
      refreshStatus();
      location.hash = `#/papers/${r.entry.id}`;
    } catch (e) {
      mount(
        openBox,
        h(
          "div",
          { class: "notice warn" },
          e.message,
          h("div", { class: "small", style: { marginTop: "6px" } }, "You can download the PDF yourself and drop it on the ", h("a", { href: "#/papers" }, "Papers"), " page."),
        ),
      );
    }
  };
  const names = Object.fromEntries((d.topics || []).map((t) => [t.id, t.name]));
  mount(
    main,
    h("div", { class: "muted small" }, h("a", { href: "#/corpus" }, "Corpus"), " / ", p.id),
    h("h1", { style: { marginTop: "6px" } }, p.title, " ", relationBadges(p)),
    h("div", { class: "muted" }, p.authors.join(", ")),
    h("div", { class: "small", style: { margin: "6px 0 14px" } }, [p.date ? fmtDate(p.date) : null, p.venue].filter(Boolean).join(" · "), " ", paperLinks(p)),
    h(
      "div",
      { class: "grid-side" },
      h(
        "div",
        { class: "stack" },
        p.abstract ? h("div", { class: "card" }, h("h4", null, "Abstract"), h("p", { style: { fontFamily: "var(--serif)", fontSize: "1.02rem" } }, p.abstract)) : h("div", { class: "notice" }, "No abstract is known. Syncing with “fill in abstracts” retrieves it from arXiv or ePrint when they can be reached."),
        h(
          "div",
          { class: "row" },
          d.analyzed ? h("a", { class: "btn primary", href: `#/papers/${d.analyzed}` }, "Open the analysed PDF") : p.pdf_url ? h("button", { class: "primary", type: "button", onclick: open }, "Read and analyse the PDF") : null,
        ),
        openBox,
        (p.incoming || []).includes("breaks") ? h("div", { class: "notice bad" }, "SNARK Express users report that another paper breaks this one. See the relations below before building on it.") : null,
        relationList(p),
        d.facts.length
          ? h(
              "div",
              { class: "card" },
              h("h3", null, "In the knowledge base"),
              h("p", { class: "muted small" }, "Statements of the knowledge base whose source is this paper:"),
              h("ul", null, d.facts.map((f) => h("li", null, f.display, " ", h("span", { class: "mono muted small" }, f.statement)))),
              d.reference ? h("p", { class: "small muted" }, d.reference.citation) : null,
            )
          : null,
        d.related.length ? h("div", { class: "card" }, h("h3", null, "Related papers"), d.related.map((hit) => hitView(hit, names))) : null,
      ),
      h(
        "div",
        { class: "card side-panel" },
        h("h4", null, "Concepts"),
        d.topics.length ? h("div", { class: "chips" }, d.topics.map((t) => h("a", { class: "chip", href: `#/concept/${encodeURIComponent(t.id)}` }, t.name))) : h("p", { class: "muted small" }, "None recognized."),
        p.areas.length ? h("div", { style: { marginTop: "12px" } }, h("h4", null, "Areas"), h("div", { class: "chips" }, p.areas.map((a) => h("span", { class: "chip plain" }, a)))) : null,
        p.tags && p.tags.length ? h("div", { style: { marginTop: "12px" } }, h("h4", null, "Tags from the source"), h("div", { class: "chips" }, p.tags.map((t) => h("span", { class: "chip plain" }, t)))) : null,
        h("div", { style: { marginTop: "12px" } }, h("h4", null, "Sources"), h("div", { class: "small" }, p.sources.map((s) => (s === "kb" ? "the knowledge base's bibliography" : s)).join(", "))),
      ),
    ),
  );
}
