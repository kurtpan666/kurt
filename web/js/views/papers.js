// Papers: the library of analysed PDFs and the reader, which shows a PDF
// next to Kurt's analysis of it.

import { api, h, mount, loading, errorBox, badge, conceptLink, refLink, empty, toast, modal, codeBlock, tabs, plural, ago, store, clear } from "../ui.js";
import { graphView } from "../graph.js";
import { proofView } from "../proof.js";
import { refreshStatus } from "../app.js";

// ------------------------------------------------------------------ library

export async function renderLibrary(main) {
  const list = h("div", null, loading("Loading"));
  const fileInput = h("input", { type: "file", accept: "application/pdf,.pdf", class: "hidden" });
  const drop = h(
    "div",
    { class: "dropzone" },
    h("div", { style: { fontFamily: "var(--serif)", fontSize: "1.15rem", color: "var(--ink)" } }, "Drop a PDF here"),
    h("div", { class: "small", style: { margin: "6px 0 10px" } }, "or"),
    h("button", { type: "button", onclick: () => fileInput.click() }, "Choose a file"),
    fileInput,
  );
  const urlInput = h("input", { type: "url", placeholder: "https://eprint.iacr.org/2016/260.pdf", style: { flex: "1" }, "aria-label": "PDF address" });
  const status = h("div");

  const upload = async (file) => {
    if (!file) return;
    mount(status, loading(`Reading ${file.name}`));
    try {
      const r = await api.post("/api/papers", await file.arrayBuffer(), { "X-Filename": encodeURIComponent(file.name), "Content-Type": "application/pdf" });
      refreshStatus();
      location.hash = `#/papers/${r.entry.id}`;
    } catch (e) {
      mount(status, errorBox(e));
    }
  };
  fileInput.addEventListener("change", () => upload(fileInput.files[0]));
  drop.addEventListener("dragover", (e) => {
    e.preventDefault();
    drop.classList.add("over");
  });
  drop.addEventListener("dragleave", () => drop.classList.remove("over"));
  drop.addEventListener("drop", (e) => {
    e.preventDefault();
    drop.classList.remove("over");
    upload(e.dataTransfer.files[0]);
  });
  const fetchUrl = async () => {
    const url = urlInput.value.trim();
    if (!url) return;
    mount(status, loading(`Downloading ${url}`));
    try {
      const r = await api.post("/api/papers/fetch", { url });
      refreshStatus();
      location.hash = `#/papers/${r.entry.id}`;
    } catch (e) {
      mount(status, errorBox(e));
    }
  };
  const example = async () => {
    mount(status, loading("Reading the example paper"));
    try {
      const r = await api.post("/api/papers/example", {});
      refreshStatus();
      location.hash = `#/papers/${r.entry.id}`;
    } catch (e) {
      mount(status, errorBox(e));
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
        h("h1", null, "Papers"),
        h(
          "p",
          { class: "lede" },
          "Kurt reads a paper's structure (sections, definitions, theorems, proofs and how they depend on each other), recognizes the concepts of the knowledge base, extracts what each theorem claims, checks the claims against what is known, and suggests where to take the work next.",
        ),
      ),
    ),
    h(
      "div",
      { class: "grid2" },
      drop,
      h(
        "div",
        { class: "card" },
        h("h3", null, "From the web"),
        h("div", { class: "row" }, urlInput, h("button", { type: "button", onclick: fetchUrl }, "Fetch")),
        h("p", { class: "muted small", style: { marginTop: "8px" } }, "Papers in the ", h("a", { href: "#/corpus" }, "corpus"), " can be opened directly when their PDF is reachable from where Kurt runs."),
        h("hr"),
        h("h3", null, "Example"),
        h("p", { class: "small" }, "A short synthetic paper in which one theorem claims a black-box construction that the literature rules out."),
        h("button", { type: "button", onclick: example }, "Open the example paper"),
      ),
    ),
    status,
    h("h2", { style: { marginTop: "26px" } }, "Library"),
    list,
  );

  try {
    const papers = await api.get("/api/papers");
    if (!papers.length) {
      mount(list, empty("No papers yet."));
    } else {
      mount(
        list,
        h(
          "div",
          { class: "cards" },
          papers.map((p) =>
            h(
              "div",
              { class: "card" },
              h("h3", null, h("a", { href: `#/papers/${p.id}` }, p.title || p.filename)),
              h("div", { class: "muted small" }, (p.authors || []).join(", ")),
              h("div", { class: "small", style: { marginTop: "6px" } }, `${plural(p.pages, "page")}, ${plural(p.elements, "numbered statement")}`),
              h(
                "div",
                { class: "spread", style: { marginTop: "8px" } },
                h("span", { class: "muted small" }, `added ${ago(p.added)}`),
                h(
                  "button",
                  {
                    class: "small danger ghost",
                    type: "button",
                    onclick: async () => {
                      if (!confirm(`Remove "${p.title}" from the library?`)) return;
                      await api.del(`/api/papers/${p.id}`);
                      refreshStatus();
                      renderLibrary(main);
                    },
                  },
                  "Remove",
                ),
              ),
            ),
          ),
        ),
      );
    }
  } catch (e) {
    mount(list, errorBox(e));
  }
}

// ------------------------------------------------------------------- reader

let pdfjsPromise = null;
function pdfjs() {
  if (!pdfjsPromise) {
    pdfjsPromise = import("/vendor/pdfjs/polyfill.mjs")
      .then(() => import("/vendor/pdfjs/pdf.min.mjs"))
      .then((lib) => {
        lib.GlobalWorkerOptions.workerSrc = "/vendor/pdfjs/worker.mjs";
        return lib;
      });
  }
  return pdfjsPromise;
}

const STATUS_BADGE = { known: ["known", "ok"], separated: ["separated", "bad"], open: ["open", "warn"] };
const SEVERITY = { info: "", suggestion: "accent", caution: "warn", warning: "warn", critical: "bad" };

export async function renderReader(main, [id]) {
  const pagesBox = h("div", { class: "pages" });
  const side = h("div", { class: "reader-side" }, loading("Loading the analysis"));
  const title = h("span", { class: "title" }, "");
  const pageInput = h("input", { type: "number", min: "1", value: "1", style: { width: "64px" }, "aria-label": "Page" });
  const pageCount = h("span", { class: "muted small" });
  const zoomLabel = h("span", { class: "muted small", style: { minWidth: "44px", textAlign: "center" } });
  const bar = h(
    "div",
    { class: "reader-bar" },
    h("a", { class: "btn small", href: "#/papers" }, "Library"),
    title,
    h("span", { class: "grow" }),
    h("button", { class: "small", type: "button", title: "Zoom out", onclick: () => setZoom(zoom / 1.15) }, "−"),
    zoomLabel,
    h("button", { class: "small", type: "button", title: "Zoom in", onclick: () => setZoom(zoom * 1.15) }, "+"),
    h("button", { class: "small", type: "button", title: "Fit width", onclick: () => setZoom(null) }, "Fit"),
    h("span", { class: "muted small" }, "Page"),
    pageInput,
    pageCount,
  );
  mount(main, h("div", { class: "reader" }, h("div", { class: "reader-pdf" }, bar, pagesBox), side));

  let doc = null;
  let zoom = 1;
  let fit = true;
  const pages = []; // { el, page, w, h, rendered, task }
  let observer = null;
  let disposed = false;

  const renderPage = async (p) => {
    if (p.rendered || !doc || disposed) return;
    p.rendered = true;
    const lib = await pdfjs();
    const page = await doc.getPage(p.n);
    const viewport = page.getViewport({ scale: zoom });
    const dpr = window.devicePixelRatio || 1;
    const canvas = h("canvas", { width: Math.floor(viewport.width * dpr), height: Math.floor(viewport.height * dpr), style: { width: `${viewport.width}px`, height: `${viewport.height}px` } });
    const textDiv = h("div", { class: "textLayer" });
    textDiv.style.setProperty("--total-scale-factor", String(zoom));
    textDiv.style.setProperty("--scale-round-x", "1px");
    textDiv.style.setProperty("--scale-round-y", "1px");
    clear(p.el);
    p.el.append(canvas, textDiv, h("span", { class: "pnum" }, String(p.n)));
    try {
      p.task = page.render({ canvasContext: canvas.getContext("2d"), viewport, transform: dpr !== 1 ? [dpr, 0, 0, dpr, 0, 0] : null });
      await p.task.promise;
      const tl = new lib.TextLayer({ textContentSource: page.streamTextContent(), container: textDiv, viewport });
      await tl.render();
    } catch (e) {
      if (e && e.name !== "RenderingCancelledException") console.warn(e);
    }
  };

  const layoutPages = () => {
    if (observer) observer.disconnect();
    observer = new IntersectionObserver(
      (entries) => {
        for (const en of entries) {
          if (en.isIntersecting) renderPage(pages[Number(en.target.dataset.i)]);
        }
      },
      { root: pagesBox, rootMargin: "600px 0px" },
    );
    for (const p of pages) {
      if (p.task) {
        try {
          p.task.cancel();
        } catch (e) {}
      }
      p.rendered = false;
      clear(p.el);
      p.el.style.width = `${p.w * zoom}px`;
      p.el.style.height = `${p.h * zoom}px`;
      p.el.append(h("span", { class: "pnum" }, String(p.n)));
      observer.observe(p.el);
    }
    zoomLabel.textContent = `${Math.round(zoom * 100)}%`;
  };

  const setZoom = (z) => {
    const current = currentPage();
    if (z === null) {
      fit = true;
      const avail = pagesBox.clientWidth - 40;
      zoom = pages.length ? Math.max(0.4, Math.min(3, avail / pages[0].w)) : 1;
    } else {
      fit = false;
      zoom = Math.max(0.4, Math.min(4, z));
    }
    layoutPages();
    jumpTo(current, false);
  };

  const currentPage = () => {
    const top = pagesBox.scrollTop + 40;
    let best = 1;
    for (const p of pages) if (p.el.offsetTop <= top) best = p.n;
    return best;
  };
  pagesBox.addEventListener("scroll", () => {
    pageInput.value = String(currentPage());
  });
  const jumpTo = (n, flash = true) => {
    const p = pages[Math.max(0, Math.min(pages.length - 1, n - 1))];
    if (!p) return;
    pagesBox.scrollTop = p.el.offsetTop - 12;
    if (flash) {
      p.el.classList.add("flash");
      setTimeout(() => p.el.classList.remove("flash"), 1200);
    }
  };
  pageInput.addEventListener("change", () => jumpTo(Number(pageInput.value)));

  // Selection: ask Kurt about a passage.
  const pop = h("div", { class: "select-pop hidden" }, h("button", { class: "primary small", type: "button", onclick: () => askSelection() }, "Ask Kurt"));
  document.body.append(pop);
  let selected = "";
  const onMouseUp = () => {
    const sel = window.getSelection();
    const text = sel ? sel.toString().trim() : "";
    if (text.length < 4 || !sel.rangeCount || !pagesBox.contains(sel.anchorNode)) {
      pop.classList.add("hidden");
      return;
    }
    selected = text;
    const r = sel.getRangeAt(0).getBoundingClientRect();
    pop.style.left = `${Math.min(window.innerWidth - 120, r.right + 6)}px`;
    pop.style.top = `${Math.max(8, r.top - 34)}px`;
    pop.classList.remove("hidden");
  };
  document.addEventListener("mouseup", onMouseUp);
  const askSelection = async () => {
    pop.classList.add("hidden");
    const body = h("div", null, loading("Reading the passage"));
    modal("Kurt on the selected passage", body);
    try {
      const r = await api.post("/api/snippet", { text: selected });
      mount(body, snippetView(r));
    } catch (e) {
      mount(body, errorBox(e));
    }
  };

  // Analysis.
  let data;
  try {
    data = await api.get(`/api/papers/${id}`);
  } catch (e) {
    mount(side, errorBox(e));
    return () => pop.remove();
  }
  title.textContent = data.analysis.title || data.entry.filename;
  title.title = title.textContent;
  mount(side, analysisView(data, (n) => jumpTo(n)));

  // PDF.
  try {
    const lib = await pdfjs();
    doc = await lib.getDocument({ url: `/api/papers/${id}/pdf`, standardFontDataUrl: "/vendor/pdfjs/standard_fonts/", isEvalSupported: false }).promise;
    pageCount.textContent = `of ${doc.numPages}`;
    pageInput.max = String(doc.numPages);
    for (let n = 1; n <= doc.numPages; n++) {
      const page = await doc.getPage(n);
      const vp = page.getViewport({ scale: 1 });
      const el = h("div", { class: "pdf-page", dataset: { i: String(n - 1) } });
      pages.push({ n, el, w: vp.width, h: vp.height, rendered: false });
      pagesBox.append(el);
    }
    setZoom(null);
  } catch (e) {
    mount(pagesBox, errorBox(e));
  }
  const onResize = () => {
    if (fit) setZoom(null);
  };
  window.addEventListener("resize", onResize);
  return () => {
    disposed = true;
    pop.remove();
    document.removeEventListener("mouseup", onMouseUp);
    window.removeEventListener("resize", onResize);
    if (observer) observer.disconnect();
    if (doc) doc.destroy();
  };
}

function pageLink(n, jump) {
  return h("button", { class: "ghost small", type: "button", title: `Go to page ${n}`, onclick: () => jump(n) }, `p. ${n}`);
}

function conceptChips(ids, names) {
  if (!ids || !ids.length) return null;
  return h("div", { class: "chips", style: { marginTop: "4px" } }, ids.map((c) => h("a", { class: "chip", href: `#/concept/${encodeURIComponent(c)}` }, (names && names[c]) || c)));
}

function analysisView(data, jump) {
  const a = data.analysis;
  const names = Object.fromEntries((a.concepts || []).map((c) => [c.id, c.name]));
  const statusCount = { known: 0, separated: 0, open: 0 };
  for (const c of a.claims || []) for (const k of c.checks || []) statusCount[k.status] = (statusCount[k.status] || 0) + 1;

  const overview = () =>
    h(
      "div",
      { class: "stack" },
      h("div", null, h("h2", null, a.title || "Untitled"), h("div", { class: "muted" }, (a.authors || []).join(", "))),
      a.abstract_text ? h("div", { class: "card" }, h("h4", null, "Abstract"), h("p", { style: { fontFamily: "var(--serif)" } }, a.abstract_text)) : null,
      h(
        "dl",
        { class: "kv" },
        h("dt", null, "Pages"),
        h("dd", null, a.pages),
        h("dt", null, "Words"),
        h("dd", null, a.words),
        h("dt", null, "Statements"),
        h("dd", null, `${a.elements.length} numbered (${a.elements.filter((e) => e.proof).length} with proofs)`),
        h("dt", null, "Text from"),
        h("dd", null, a.extraction),
        h("dt", null, "Claims"),
        h("dd", null, badge(`${statusCount.known} known`, "ok"), " ", badge(`${statusCount.separated} separated`, "bad"), " ", badge(`${statusCount.open} open`, "warn")),
        h("dt", null, "Checked against"),
        h("dd", { class: "digest" }, a.kb_digest),
      ),
      (a.warnings || []).map((w) => h("div", { class: "notice warn small" }, w)),
      data.corpus && (data.corpus.relations || []).length
        ? h(
            "div",
            { class: `notice ${(data.corpus.incoming || []).includes("breaks") ? "bad" : ""}` },
            h("b", null, "On SNARK Express: "),
            data.corpus.relations.map((r, i) => [
              i ? "; " : "",
              r.direction === "in" ? `${{ breaks: "broken by", fixes: "fixed by", improves: "improved by", implements: "implemented by", supersedes: "superseded by" }[r.kind] || r.kind} ` : `${r.kind} `,
              r.other_url ? h("a", { href: r.other_url, target: "_blank", rel: "noopener" }, r.other_title) : r.other_title,
              r.evidence ? [" (", h("a", { href: r.evidence, target: "_blank", rel: "noopener" }, "evidence"), ")"] : null,
            ]),
            " ",
            h("a", { href: `#/corpus/paper?id=${encodeURIComponent(data.corpus.id)}` }, "corpus record"),
          )
        : null,
      a.facts && a.facts.length ? h("div", null, h("h4", null, "What the paper asserts, as hypotheses for Kurt"), h("div", { class: "chips" }, a.facts.map((f) => h("span", { class: "chip plain mono" }, f)))) : null,
    );

  const structure = () =>
    h(
      "div",
      null,
      a.sections.length
        ? h("div", { class: "card tight" }, h("h4", null, "Sections"), h("ol", { style: { margin: 0, paddingLeft: "20px" } }, a.sections.map((s) => h("li", { value: Number.parseInt(s.number) || undefined }, `${s.number ? s.number + " " : ""}${s.title} `, pageLink(s.page, jump)))))
        : null,
      h(
        "div",
        { style: { marginTop: "12px" } },
        a.elements.map((e) =>
          h(
            "div",
            { class: "result" },
            h(
              "div",
              { class: "spread" },
              h("h4", null, e.heading),
              h("div", { class: "row" }, e.proof ? (e.proof.sketch ? badge("proof sketch", "") : null) : badge("no proof found", "warn"), pageLink(e.page, jump)),
            ),
            h("div", { class: "snip" }, e.snippet),
            conceptChips(e.concepts, names),
            e.techniques && e.techniques.length ? h("div", { class: "small muted", style: { marginTop: "4px" } }, "techniques: ", e.techniques.join(", ")) : null,
            e.games && e.games.length ? h("div", { class: "small muted" }, "games: ", e.games.join(", ")) : null,
          ),
        ),
      ),
    );

  const graph = () => {
    if (!data.graph_layout || !a.graph.nodes.length) return empty("No dependencies between numbered statements were recognized.");
    return h(
      "div",
      null,
      h("p", { class: "muted small" }, "An arrow from A to B means B's statement or proof refers to A. Click a node to see it in the PDF."),
      graphView({
        nodes: a.graph.nodes,
        edges: a.graph.edges,
        layout: data.graph_layout,
        height: 520,
        nodeClass: (n) => `k-${n.kind === "definition" ? "assumption" : n.kind === "theorem" ? "class" : "primitive"} ${n.proved ? "" : "s-fails"}`,
        title: (n) => `${n.label} (page ${n.page})${n.proved ? "" : ", no proof found"}`,
        onNodeClick: (n) => jump(n.page),
      }),
    );
  };

  const concepts = () =>
    h(
      "table",
      null,
      h("thead", null, h("tr", null, h("th", null, "Concept"), h("th", null, "Kind"), h("th", { class: "right" }, "Mentions"), h("th", null, "Pages"))),
      h(
        "tbody",
        null,
        a.concepts.map((c) =>
          h(
            "tr",
            null,
            h("td", null, conceptLink(c.id, c.name), c.in_statements ? h("span", { class: "muted small" }, ` in ${c.in_statements} statements`) : null),
            h("td", { class: "muted" }, c.kind),
            h("td", { class: "right" }, c.count),
            h("td", null, c.pages.slice(0, 12).map((p) => pageLink(p, jump))),
          ),
        ),
      ),
    );

  const claims = () =>
    a.claims.length
      ? h(
          "div",
          { class: "stack" },
          h("p", { class: "muted small" }, "For each theorem Kurt extracts what it assumes and what it achieves, then asks the knowledge base whether that implication is known, ruled out by a black-box separation, or open."),
          a.claims.map((c) =>
            h(
              "div",
              { class: "card" },
              h("h4", null, c.claim.element),
              h(
                "div",
                { class: "small" },
                c.claim.assumptions.length ? ["assumes ", c.claim.assumptions.map((x, i) => [i ? ", " : "", conceptLink(x, names[x])])] : "no recognized assumptions",
                c.claim.achieves.length ? ["; achieves ", c.claim.achieves.map((x, i) => [i ? ", " : "", conceptLink(x, names[x])])] : null,
                c.claim.black_box === true ? "; black-box" : c.claim.black_box === false ? "; non-black-box" : null,
              ),
              (c.checks || []).map((k) =>
                h(
                  "div",
                  { style: { marginTop: "10px" } },
                  h("div", { class: "row" }, badge(...STATUS_BADGE[k.status]), h("span", null, `${names[k.source] || k.source} → ${names[k.target] || k.target}`)),
                  h("p", { class: "small", style: { margin: "4px 0" } }, k.note),
                  k.proof ? h("details", null, h("summary", { class: "small" }, "derivation"), proofView(k.proof, { compact: true })) : null,
                ),
              ),
            ),
          ),
        )
      : empty("No claims of the form “assuming X, we construct Y” were recognized.");

  const advice = () =>
    a.advice.length
      ? h(
          "div",
          { class: "stack" },
          a.advice.map((x) =>
            h(
              "div",
              { class: "card" },
              h("div", { class: "spread" }, h("h4", null, x.title), badge(x.severity, SEVERITY[x.severity] || "")),
              h("p", null, x.text),
              x.refs && x.refs.length ? h("div", { class: "small muted" }, "See ", x.refs.map((r, i) => [i ? "; " : "", refLink(r.key), ` ${r.citation}`])) : null,
              h("details", null, h("summary", { class: "small" }, "why Kurt says this"), proofView(x.proof, { compact: true })),
            ),
          ),
        )
      : empty("No advice.");

  const directions = () =>
    a.directions.length
      ? h(
          "div",
          { class: "stack" },
          h("p", { class: "muted small" }, "Ways to extend the work suggested by the knowledge base: stronger assumptions that would suffice, weaker ones that are open, related constructions and barriers to keep in mind."),
          a.directions.map((d) =>
            h(
              "div",
              { class: "card" },
              h("div", { class: "spread" }, h("h4", null, d.title), badge(d.kind.replace(/_/g, " "), "accent")),
              h("p", null, d.text),
              conceptChips(d.concepts, names),
              d.proof ? h("details", null, h("summary", { class: "small" }, "derivation"), proofView(d.proof, { compact: true })) : null,
            ),
          ),
        )
      : empty("No directions.");

  const games = () =>
    a.game_sketches.length
      ? h(
          "div",
          { class: "stack" },
          a.game_sketches.map((g) =>
            h(
              "div",
              { class: "card" },
              h("h4", null, g.element),
              h("div", { class: "small muted" }, `games: ${g.games.join(", ")}`),
              g.hints.map((x) => h("p", { class: "small" }, x)),
              codeBlock(g.draft, {
                name: `${g.element}.hop`,
                actions: [
                  h(
                    "button",
                    {
                      class: "small primary",
                      type: "button",
                      onclick: () => {
                        store.set("gamesDraft", g.draft);
                        location.hash = "#/games";
                      },
                    },
                    "Open in Games",
                  ),
                ],
              }),
            ),
          ),
        )
      : empty("No game-based proofs were recognized.");

  const refs = () =>
    a.bibliography.length ? h("ol", { class: "small", style: { paddingLeft: "22px" } }, a.bibliography.map((b) => h("li", { style: { marginBottom: "6px" } }, h("span", { class: "mono muted" }, `[${b.key}] `), b.text))) : empty("No bibliography was recognized.");

  return tabs(
    [
      { id: "overview", label: "Overview", render: overview },
      { id: "structure", label: "Structure", count: a.elements.length, render: structure },
      { id: "graph", label: "Dependencies", render: graph },
      { id: "concepts", label: "Concepts", count: a.concepts.length, render: concepts },
      { id: "claims", label: "Claims", count: a.claims.length, render: claims },
      { id: "advice", label: "Advice", count: a.advice.length, render: advice },
      { id: "directions", label: "Directions", count: a.directions.length, render: directions },
      { id: "games", label: "Games", count: a.game_sketches.length, render: games },
      { id: "refs", label: "References", count: a.bibliography.length, render: refs },
    ],
    store.get("readerTab", "overview"),
    (id) => store.set("readerTab", id),
  );
}

function snippetView(r) {
  const a = r.analysis;
  const it = r.interpretation;
  const seen = new Set();
  const mentions = (a.mentions || []).filter((m) => !seen.has(m.concept) && seen.add(m.concept));
  return h(
    "div",
    { class: "stack" },
    h("blockquote", { style: { margin: 0, paddingLeft: "12px", borderLeft: "3px solid var(--rule-strong)", fontFamily: "var(--serif)" } }, a.text.length > 600 ? a.text.slice(0, 600) + "…" : a.text),
    mentions.length ? h("div", null, h("h4", null, "Concepts"), h("div", { class: "chips" }, mentions.map((m) => h("a", { class: "chip", href: `#/concept/${encodeURIComponent(m.concept)}` }, m.text)))) : h("p", { class: "muted" }, "No concepts of the knowledge base appear in the passage."),
    a.check && a.check.checks && a.check.checks.length
      ? h(
          "div",
          null,
          h("h4", null, "If this is a claim"),
          a.check.checks.map((k) => h("div", { style: { marginBottom: "8px" } }, h("div", { class: "row" }, badge(...STATUS_BADGE[k.status]), `${k.source} → ${k.target}`), h("p", { class: "small" }, k.note), k.proof ? proofView(k.proof, { compact: true }) : null)),
        )
      : null,
    (a.advice || []).length ? h("div", null, h("h4", null, "Advice"), a.advice.map((x) => h("div", { class: "notice small", style: { marginBottom: "6px" } }, h("b", null, x.title), ": ", x.text))) : null,
    it && it.query
      ? h(
          "div",
          { class: "card" },
          h("div", { class: "small muted" }, "As a question"),
          h("div", null, it.reading),
          h("div", { class: "row", style: { marginTop: "6px" } }, h("code", null, it.query), h("a", { class: "btn small primary", href: `#/ask?q=${encodeURIComponent(it.query)}` }, "Ask")),
        )
      : null,
  );
}
