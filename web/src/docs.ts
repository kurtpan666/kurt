// Documents: what a file becomes when it is opened. The kind of file and
// the place of the cursor decide which of Kurt's abilities show up.

import { Editor, type Mark } from "./editor";
import { adviceView, claimView, conceptLink, lens, nav, proofView, showConcept, showSnippet, sketchView } from "./lens";
import { PdfView } from "./pdf";
import { Renderer, type BibItem, type RenderResult } from "./tex/render";
import { scriptParts, type ScriptPart } from "./tex/scripts";
import { ApiError, api, basename, debounce, esc, ext, h, icon, mount, store, t, toast } from "./ui";

export interface Doc {
  el: HTMLElement;
  path: string;
  /** Buttons that belong in the top bar while this document is open. */
  actions: HTMLElement;
  commands(): { label: string; run: () => void }[];
  goto?(line: number): void;
  destroy(): void;
}

// ---------------------------------------------------------------- file text

/** A text file kept in step with the disk: saved as you type, reloaded when it changes underneath. */
class Buffer {
  version = "";
  dirty = false;
  private timer = 0;
  private poll = 0;
  status = h("span.save-state");
  onReload: ((text: string) => void) | null = null;
  private current: () => string = () => "";

  constructor(public path: string) {}

  async load(): Promise<string> {
    const res = await api.raw("GET", `/api/fs/read?${api.q({ path: this.path })}`);
    this.version = res.headers.get("x-kurt-version") ?? "";
    this.poll = window.setInterval(() => void this.check(), 3000);
    return res.text();
  }

  bind(current: () => string): void {
    this.current = current;
  }

  changed(): void {
    this.dirty = true;
    this.status.textContent = "";
    clearTimeout(this.timer);
    this.timer = window.setTimeout(() => void this.save(), 700);
  }

  async save(force = false): Promise<void> {
    if (!this.dirty && !force) return;
    clearTimeout(this.timer);
    const text = this.current();
    try {
      const res = await api.raw("PUT", `/api/fs/write?${api.q({ path: this.path, base: force ? undefined : this.version })}`, undefined, text);
      this.version = (await res.json()).version;
      this.dirty = this.current() !== text;
      this.status.textContent = t("Saved");
      this.status.classList.add("show");
      setTimeout(() => this.status.classList.remove("show"), 1200);
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) {
        toast(t("The file changed on disk"), "error", { label: t("Overwrite"), run: () => void this.save(true) });
      } else toast((e as Error).message, "error");
    }
  }

  private async check(): Promise<void> {
    if (this.dirty || document.hidden) return;
    try {
      const s = await api.get(`/api/fs/stat?${api.q({ path: this.path })}`);
      if (s.exists && s.version !== this.version) {
        const res = await api.raw("GET", `/api/fs/read?${api.q({ path: this.path })}`);
        this.version = res.headers.get("x-kurt-version") ?? "";
        this.onReload?.(await res.text());
      }
    } catch {}
  }

  close(): void {
    clearInterval(this.poll);
    if (this.dirty) void this.save();
  }
}

// ------------------------------------------------------------ concept hover

interface Lexicon {
  folded: Record<string, string>;
  exact: Record<string, string>;
  concepts: Record<string, { name: string; kind: string; summary: string }>;
}
let lexicon: Promise<Lexicon> | null = null;
export function getLexicon(): Promise<Lexicon> {
  return (lexicon ??= api.get<Lexicon>("/api/kb/lexicon"));
}

/** Resting the pointer on a term Kurt knows shows what it is; a click opens its card. */
export function conceptHover(root: HTMLElement): () => void {
  let timer = 0;
  let tip: HTMLElement | null = null;
  let under: HTMLElement | null = null;
  let last = "";
  const clear = () => {
    tip?.remove();
    under?.remove();
    tip = under = null;
    last = "";
  };
  const look = async (x: number, y: number) => {
    const lex = await getLexicon();
    const pos = (document as any).caretPositionFromPoint?.(x, y) ?? (document as any).caretRangeFromPoint?.(x, y);
    const node: Node | null = pos?.offsetNode ?? pos?.startContainer ?? null;
    const offset: number = pos?.offset ?? pos?.startOffset ?? 0;
    if (!node || node.nodeType !== 3 || !root.contains(node) || (node.parentElement?.closest(".katex, pre, code, a.cite, .thm-head") ?? null)) return clear();
    const text = node.textContent ?? "";
    // Words around the pointer, then the longest phrase that is a concept.
    const words: [number, number][] = [];
    const re = /[\p{L}\p{N}][\p{L}\p{N}'’-]*/gu;
    for (let m = re.exec(text); m; m = re.exec(text)) words.push([m.index, m.index + m[0].length]);
    const at = words.findIndex(([a, b]) => offset >= a && offset <= b);
    if (at < 0) return clear();
    let best: [number, number, string] | null = null;
    for (let i = Math.max(0, at - 5); i <= at; i++) {
      for (let j = Math.min(words.length - 1, i + 5); j >= at; j--) {
        const phrase = text.slice(words[i][0], words[j][1]).replace(/[‐-—]/g, "-").replace(/’/g, "'").replace(/\s+/g, " ");
        const id = lex.exact[phrase] ?? lex.folded[phrase.toLowerCase()];
        if (id && (!best || words[j][1] - words[i][0] > best[1] - best[0])) best = [words[i][0], words[j][1], id];
      }
    }
    if (!best) return clear();
    const key = `${best[2]}@${best[0]}`;
    if (key === last) return;
    clear();
    last = key;
    const range = document.createRange();
    range.setStart(node, best[0]);
    range.setEnd(node, best[1]);
    const r = range.getBoundingClientRect();
    const c = lex.concepts[best[2]];
    if (!c || !r.width) return;
    under = h("div.concept-under", { style: { left: `${r.left}px`, top: `${r.bottom - 1}px`, width: `${r.width}px` } });
    tip = h("div.concept-tip", { onclick: () => (clear(), void showConcept(best![2])) }, h("b", c.name), h("span.kind", c.kind), h("p", c.summary.length > 210 ? c.summary.slice(0, 208) + "…" : c.summary));
    document.body.append(under, tip);
    const tw = Math.min(360, window.innerWidth - 24);
    tip.style.width = `${tw}px`;
    tip.style.left = `${Math.max(12, Math.min(r.left, window.innerWidth - tw - 12))}px`;
    const below = r.bottom + 12 + tip.offsetHeight < window.innerHeight;
    tip.style.top = below ? `${r.bottom + 8}px` : `${r.top - tip.offsetHeight - 8}px`;
  };
  const move = (e: MouseEvent) => {
    clearTimeout(timer);
    if (e.buttons || (tip && tip.contains(e.target as Node))) return;
    timer = window.setTimeout(() => void look(e.clientX, e.clientY), 380);
  };
  const leave = (e: MouseEvent) => {
    clearTimeout(timer);
    if (!tip || !tip.contains(e.relatedTarget as Node)) timer = window.setTimeout(clear, 220);
  };
  root.addEventListener("mousemove", move);
  root.addEventListener("mouseleave", leave);
  root.addEventListener("scroll", clear, true);
  return () => {
    clearTimeout(timer);
    clear();
    root.removeEventListener("mousemove", move);
    root.removeEventListener("mouseleave", leave);
  };
}

// ---------------------------------------------------------- paper overview

interface Verdict {
  cls: "ok" | "bad" | "open" | "none";
  word: string;
}

function verdictOf(analysis: any, id: string): Verdict {
  const report = (analysis.claims as any[]).find((c) => c.claim.element === id);
  const sketch = (analysis.game_sketches as any[]).find((s) => s.element === id);
  const statuses: string[] = report ? report.checks.map((k: any) => k.status) : [];
  if (statuses.includes("separated") || sketch?.check?.claim_holds === false) return { cls: "bad", word: statuses.includes("separated") ? "ruled out" : "bound does not add up" };
  if (statuses.includes("known") || sketch?.check?.claim_holds) return { cls: "ok", word: statuses.includes("known") ? "known" : "bounds add up" };
  if (statuses.includes("open")) return { cls: "open", word: "open" };
  return { cls: "none", word: "" };
}

/** Statement text with its sub- and superscripts set as such. */
function scripted(text: string): Node[] {
  const build = (parts: ScriptPart[]): Node[] =>
    parts.map((p) => (typeof p === "string" ? document.createTextNode(p) : h(p.sup ? "sup" : "sub", build(p.body))));
  return build(scriptParts(text));
}

/** What Kurt has to say about one statement. */
function showStatement(analysis: any, id: string, dir: string): void {
  const e = (analysis.elements as any[]).find((x) => x.id === id);
  if (!e) return;
  const report = (analysis.claims as any[]).find((c) => c.claim.element === id);
  const sketch = (analysis.game_sketches as any[]).find((s) => s.element === id);
  const uses = (analysis.graph.edges as any[]).filter((x) => x.to === id).map((x) => x.from);
  const usedBy = (analysis.graph.edges as any[]).filter((x) => x.from === id).map((x) => x.to);
  const heading = (x: string) => (analysis.elements as any[]).find((y) => y.id === x)?.heading ?? x;
  const jump = (x: string) => h("a.stmt-link", { onclick: () => (currentDoc?.gotoElement?.(x), showStatement(analysis, x, dir)) }, heading(x));
  lens.show(
    e.heading,
    h(
      "div.statement",
      h("p.serif.quote", scripted(e.statement.length > 520 ? e.statement.slice(0, 520) + "…" : e.statement)),
      report ? claimView(report) : null,
      sketch && h("section", h("h5", t("Games")), sketchView(sketch, dir)),
      !e.proof && ["theorem", "lemma", "corollary", "proposition", "claim"].includes(e.kind) && h("p.note", "No proof of this statement was found in the paper."),
      uses.length > 0 && h("section", h("h5", "Relies on"), h("div.links-row", uses.map(jump))),
      usedBy.length > 0 && h("section", h("h5", "Used by"), h("div.links-row", usedBy.map(jump))),
      (e.concepts as string[]).length > 0 && h("section", h("h5", t("Concepts")), h("div.chips", [...new Set([...(e.concepts as string[]), ...(e.proof_concepts as string[])])].slice(0, 14).map((c) => h("button.chip", { onclick: () => showConcept(c, true) }, c)))),
    ),
  );
}

let currentDoc: { gotoElement?(id: string): void } | null = null;

/** The whole paper at a glance: verdicts, advice, concepts, directions. */
function showOverview(analysis: any, dir: string): void {
  const flagged = (analysis.elements as any[]).map((e) => ({ e, v: verdictOf(analysis, e.id) })).filter((x) => x.v.cls !== "none");
  const concepts = (analysis.concepts as any[]).slice(0, 26);
  lens.show(
    analysis.title || "Paper",
    h(
      "div.overview",
      analysis.authors?.length > 0 && h("p.muted", analysis.authors.join(", ")),
      flagged.length > 0 && h("section", h("h5", t("Statements")), h("ul.verdicts", flagged.map(({ e, v }) => h("li", { onclick: () => (currentDoc?.gotoElement?.(e.id), showStatement(analysis, e.id, dir)) }, h(`span.badge.${v.cls}`, t(v.word)), e.heading)))),
      (analysis.advice as any[]).length > 0 && h("section", h("h5", t("Advice")), adviceView(analysis.advice)),
      (analysis.directions as any[]).length > 0 && h("section", h("h5", t("Directions")), (analysis.directions as any[]).slice(0, 6).map((d) => h("details.direction", h("summary", d.title), h("p", d.text), h("div.chips", (d.concepts as string[]).slice(0, 5).map((c) => conceptLink(c)))))),
      concepts.length > 0 && h("section", h("h5", t("Concepts")), h("div.chips", concepts.map((c) => h("button.chip", { title: `${c.kind} · ${c.count}×`, onclick: () => showConcept(c.id, true) }, c.name))), h("div.actions", h("button.pill", { onclick: () => nav.atlas(undefined, (analysis.concepts as any[]).map((c) => c.id)) }, icon("atlas", 14), "Footprint in the atlas"))),
      (analysis.warnings as string[]).map((w) => h("p.note", w)),
    ),
  );
}

function spine(items: { label: string; level: number; cls?: string; run: () => void }[]): HTMLElement {
  return h(
    "nav.spine",
    h("div.spine-list", items.map((i) => h(`a.lv${Math.min(i.level, 5)}${i.cls ? "." + i.cls : ""}`, { onclick: i.run, title: i.label }, h("i"), h("span", i.label)))),
  );
}

// ---------------------------------------------------------------------- TeX

export async function openTex(path: string): Promise<Doc> {
  const buf = new Buffer(path);
  const text = await buf.load();
  const dir = path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";
  const renderer = new Renderer();
  const paper = h("article.paper");
  const preview = h("div.preview", paper);
  const pdfHost = h("div.pdf-host");
  const right = h("div.pane.right", preview, pdfHost);
  const left = h("div.pane.left");
  const spineHost = h("div.spine-host");
  const el = h("div.doc.tex", spineHost, left, h("div.divider"), right);
  let analysis: any = null;
  let tex: any = null;
  let root = path;
  let result: RenderResult | null = null;
  let bib: BibItem[] = [];
  let pdf: PdfView | null = null;
  let mode: "preview" | "pdf" = "preview";
  let follow = true;

  const sources = {
    labels: () => ((tex?.labels as any[]) ?? []).map((l) => ({ name: l.name, detail: `${l.kind} ${l.number}` })),
    cites: () => bib.map((b) => ({ key: b.key, detail: b.text.slice(0, 70) })),
    macros: () => Object.keys(result?.macros ?? {}).map((m) => m.slice(1)).filter((m) => /^[a-zA-Z]+$/.test(m)),
    envs: () => [],
  };
  const editor = new Editor(left, {
    doc: text,
    ext: "tex",
    sources,
    onChange: () => {
      buf.changed();
      schedule();
      analyse();
    },
    onCursor: (line) => follow && syncPreview(line),
    keys: [
      { key: "Mod-Enter", run: () => (void compile(), true) },
      { key: "Mod-s", run: () => (void buf.save(true), true) },
    ],
  });
  buf.bind(() => editor.text);
  buf.onReload = (tx) => editor.setText(tx);
  void editor.setVim(store.get("vim", false));

  // --- preview, patched block by block
  let shown: string[] = [];
  const paint = () => {
    const t0 = performance.now();
    result = renderer.render(editor.text, bib);
    const blocks = result.blocks;
    const kids = paper.children;
    for (let i = 0; i < blocks.length; i++) {
      const b = blocks[i];
      const cur = kids[i] as HTMLElement | undefined;
      if (cur && shown[i] === b.html) {
        if (cur.dataset.l !== String(b.line)) ((cur.dataset.l = String(b.line)), (cur.dataset.e = String(b.end)));
        continue;
      }
      const wrap = h("div.blk", { "data-l": b.line, "data-e": b.end, html: b.html });
      for (const img of wrap.querySelectorAll<HTMLImageElement>("img[data-src]")) img.src = `/api/fs/read?${api.q({ path: (dir ? dir + "/" : "") + img.dataset.src })}`;
      if (cur) cur.replaceWith(wrap);
      else paper.append(wrap);
      shown[i] = b.html;
    }
    while (paper.children.length > blocks.length) paper.lastElementChild!.remove();
    shown.length = blocks.length;
    badges();
    paintSpine();
    paper.dataset.ms = (performance.now() - t0).toFixed(1);
  };
  let frame = 0;
  const schedule = () => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(paint);
  };

  // --- verdicts beside statements
  const byLine = () => {
    const m = new Map<number, any>();
    if (analysis) for (const e of analysis.elements as any[]) if (e.anchor && analysis.files[e.anchor.file] === path) m.set(e.anchor.line, e);
    return m;
  };
  const badges = () => {
    paper.querySelectorAll(".stmt-badge").forEach((b) => b.remove());
    if (!analysis) return;
    const map = byLine();
    for (const node of paper.querySelectorAll<HTMLElement>(".thm[data-stmt]")) {
      const e = map.get(Number(node.dataset.stmt));
      if (!e) continue;
      const v = verdictOf(analysis, e.id);
      if (v.cls === "none") continue;
      node.append(h(`button.stmt-badge.${v.cls}`, { title: t(v.word), onclick: (ev: Event) => (ev.stopPropagation(), showStatement(analysis, e.id, dir)) }, v.cls === "ok" ? "✓" : v.cls === "bad" ? "✗" : "?"));
    }
  };

  const paintSpine = () => {
    const map = byLine();
    const items = (result?.outline ?? []).map((o) => {
      const e = o.kind === "statement" ? map.get(o.line) : null;
      const v = e ? verdictOf(analysis, e.id) : null;
      return { label: `${o.kind === "section" && o.number ? o.number + "  " : ""}${o.title}`, level: o.level, cls: v && v.cls !== "none" ? v.cls : undefined, run: () => (editor.goto(o.line), syncPreview(o.line, true)) };
    });
    mount(spineHost, spine(items));
  };

  // --- analysis as you type
  const analyse = debounce(async () => {
    try {
      const r = await api.post("/api/tex/analyze", { path, text: editor.text });
      analysis = r.analysis;
      tex = r.tex;
      root = r.root;
      const fileIndex = (tex.files as string[]).indexOf(path);
      const marks: Mark[] = (tex.diagnostics as any[]).filter((d) => d.loc.file === fileIndex).map((d) => ({ line: d.loc.line, severity: d.severity, message: d.message }));
      editor.setMarks([...marks, ...buildMarks]);
      const next: BibItem[] = (tex.bibliography as any[]).map((b) => ({ key: b.key, text: b.text, url: b.url }));
      if (JSON.stringify(next) !== JSON.stringify(bib)) {
        bib = next;
        paint();
      } else {
        badges();
        paintSpine();
      }
      summary.classList.toggle("alert", (analysis.claims as any[]).some((c) => c.checks.some((k: any) => k.status === "separated")));
      summary.style.display = analysis.elements.length || analysis.concepts.length ? "" : "none";
    } catch {}
  }, 450);

  // --- source and preview stay together
  let flashTimer = 0;
  const blockAt = (line: number): HTMLElement | null => {
    let best: HTMLElement | null = null;
    for (const b of paper.children as HTMLCollectionOf<HTMLElement>) {
      if (Number(b.dataset.l) <= line) best = b;
      else break;
    }
    if (!best) return null;
    // Within an environment, the innermost block holding the line.
    let inner = best;
    for (const n of best.querySelectorAll<HTMLElement>("[data-l]")) if (Number(n.dataset.l) <= line && Number(n.dataset.e) >= line) inner = n;
    return inner;
  };
  const syncPreview = (line: number, force = false) => {
    if (mode !== "preview") return;
    const b = blockAt(line);
    if (!b) return;
    paper.querySelector(".here")?.classList.remove("here");
    b.classList.add("here");
    clearTimeout(flashTimer);
    flashTimer = window.setTimeout(() => b.classList.remove("here"), 1400);
    const r = b.getBoundingClientRect();
    const host = preview.getBoundingClientRect();
    if (force || r.top < host.top + 40 || r.bottom > host.bottom - 40) preview.scrollTo({ top: preview.scrollTop + r.top - host.top - host.height * 0.3, behavior: "smooth" });
  };
  paper.addEventListener("dblclick", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-l]");
    if (!b) return;
    follow = false;
    editor.goto(Number(b.dataset.l));
    follow = true;
    getSelection()?.removeAllRanges();
  });
  paper.addEventListener("click", (e) => {
    const target = e.target as HTMLElement;
    const ref = target.closest<HTMLElement>("a.ref");
    if (ref?.dataset.line) return (editor.goto(Number(ref.dataset.line), false), syncPreview(Number(ref.dataset.line), true));
    const cite = target.closest<HTMLElement>("a.cite");
    if (cite) {
      const b = bib.find((x) => x.key === cite.dataset.cite);
      lens.show(cite.dataset.cite!, h("div", h("p.serif", b ? b.text : "This key is not in the bibliography."), b?.url && h("a", { href: b.url, target: "_blank", rel: "noreferrer" }, b.url)));
    }
  });
  const stopHover = conceptHover(paper);

  // --- compile to PDF, only when an engine exists
  let buildMarks: Mark[] = [];
  const compileBtn = h("button.action", { title: "⌘↵", onclick: () => void compile() }, icon("play", 13), t("Compile"));
  const modeBtn = h("button.action", { onclick: () => setMode(mode === "pdf" ? "preview" : "pdf") }, t("Preview"));
  const summary = h("button.action.summary", { style: { display: "none" }, onclick: () => analysis && showOverview(analysis, dir) }, h("span.seal-mark", "⊢"));
  compileBtn.style.display = modeBtn.style.display = "none";
  const setMode = (m: "preview" | "pdf") => {
    mode = m;
    right.classList.toggle("show-pdf", m === "pdf");
    modeBtn.textContent = m === "pdf" ? t("Preview") : "PDF";
  };
  const showPdf = async (version: string) => {
    if (!pdf) {
      pdf = new PdfView();
      pdfHost.append(pdf.root);
      pdf.onClick = async (page, x, y, e) => {
        if (!(e.metaKey || e.ctrlKey || e.detail === 2)) return;
        const r = await api.post("/api/tex/inverse", { root, page, x, y });
        if (r.spot?.file === path) editor.goto(r.spot.line);
        else if (r.spot) nav.open(r.spot.file, r.spot.line);
      };
    }
    const keep = pdf.root.scrollTop;
    await pdf.load(`/api/tex/pdf?${api.q({ root, v: version })}`);
    pdf.root.scrollTop = keep;
    modeBtn.style.display = "";
  };
  const forward = async () => {
    if (!pdf) return;
    const r = await api.post("/api/tex/forward", { root, file: path, line: editor.line });
    const s = r.spots?.[0];
    if (s) (pdf.scrollTo(s.page, Math.max(0, (s.v - s.height - 60)) / 800), setTimeout(() => pdf!.flash(s.page, s.h, s.v - s.height, s.width, s.height + 3), 350));
  };
  const compile = async () => {
    await buf.save(true);
    compileBtn.classList.add("busy");
    try {
      const r = await api.post("/api/tex/compile", { path });
      root = r.root;
      buildMarks = (r.log.items as any[]).filter((i) => i.file === path && i.line && i.severity !== "info").map((i) => ({ line: i.line, severity: i.severity, message: i.message }));
      editor.setMarks(buildMarks);
      const others = (r.log.items as any[]).filter((i) => i.severity === "error" && i.file !== path);
      if (r.log.errors) {
        const first = (r.log.items as any[]).find((i) => i.severity === "error");
        toast(`${r.log.errors} error${r.log.errors > 1 ? "s" : ""}: ${first.message}`, "error", first.line ? { label: `line ${first.line}`, run: () => (first.file === path ? editor.goto(first.line) : nav.open(first.file, first.line)) } : undefined);
      }
      if (r.pdf_version) {
        await showPdf(r.pdf_version);
        setMode("pdf");
        if (!r.log.errors) void forward();
      } else if (!r.log.errors && !others.length) toast("No PDF was produced", "error");
    } catch (e: any) {
      toast(e.message, "error");
    }
    compileBtn.classList.remove("busy");
  };
  void api.post("/api/tex/built", { path }).then((r) => {
    root = r.root;
    if (r.engines.engines.length) compileBtn.style.display = "";
    if (r.pdf_version) void showPdf(r.pdf_version);
  }).catch(() => {});

  paint();
  analyse();
  const self: Doc & { gotoElement(id: string): void } = {
    el,
    path,
    actions: h("div.actions-row", buf.status, summary, modeBtn, compileBtn),
    commands: () => [
      { label: "Compile to PDF", run: () => void compile() },
      { label: "Show the paper at a glance", run: () => analysis && showOverview(analysis, dir) },
      { label: "Show this line in the PDF", run: () => void forward() },
    ],
    goto: (line) => editor.goto(line),
    gotoElement: (id) => {
      const e = (analysis?.elements as any[] | undefined)?.find((x) => x.id === id);
      if (!e?.anchor) return;
      const file = analysis.files[e.anchor.file];
      if (file === path) (editor.goto(e.anchor.line, false), syncPreview(e.anchor.line, true));
      else nav.open(file, e.anchor.line);
    },
    destroy: () => {
      buf.close();
      stopHover();
      editor.destroy();
      pdf?.destroy();
    },
  };
  currentDoc = self;
  return self;
}

// ---------------------------------------------------------------------- PDF

export async function openPdf(path: string): Promise<Doc> {
  const view = new PdfView();
  const spineHost = h("div.spine-host");
  const el = h("div.doc.pdfdoc", spineHost, view.root);
  const askBtn = h("button", h("span.seal-mark", "⊢"), "Ask Kurt");
  const linkBtn = h("button", "Link");
  const ask = h("div.float-ask", { onmousedown: (e: Event) => e.preventDefault() }, askBtn, linkBtn);
  document.body.append(ask);
  let selected = "";
  view.onSelect = (text, rect) => {
    selected = text;
    if (!rect || text.length < 3) return ask.classList.remove("show");
    ask.style.left = `${Math.min(window.innerWidth - 130, Math.max(8, rect.left + rect.width / 2 - 50))}px`;
    ask.style.top = `${Math.max(8, rect.top - 40)}px`;
    ask.classList.add("show");
  };
  askBtn.addEventListener("click", () => {
    ask.classList.remove("show");
    void showSnippet(selected);
  });
  const links = new Links(path, view, el);
  linkBtn.addEventListener("click", () => {
    const region = view.selectionRegion();
    ask.classList.remove("show");
    if (region) links.create(region);
  });
  const stopHover = conceptHover(view.root);
  const summary = h("button.action.summary", { style: { display: "none" }, onclick: () => analysis && showOverview(analysis, "") }, h("span.seal-mark", "⊢"));
  let analysis: any = null;
  const places = new Map<string, { page: number; y: number }>();

  await view.load(`/api/fs/read?${api.q({ path })}`);
  void links.load();
  void api.post("/api/pdf/analyze", { path }).then(async (r) => {
    analysis = r.analysis;
    summary.style.display = "";
    summary.classList.toggle("alert", (analysis.claims as any[]).some((c: any) => c.checks.some((k: any) => k.status === "separated")));
    const broken = (r.corpus?.relations as any[] | undefined)?.filter((x) => /break|broken/i.test(x.kind ?? ""));
    if (broken?.length) toast(`This paper is reported broken: ${broken[0].describe ?? broken[0].evidence ?? ""}`, "error");
    for (const e of analysis.elements as any[]) {
      const y = (await view.locate(e.page, `${e.heading.split(" (")[0]} ${e.snippet}`)) ?? (await view.locate(e.page, e.snippet));
      if (y === null) continue;
      places.set(e.id, { page: e.page, y });
      const v = verdictOf(analysis, e.id);
      view.mark(e.page, y, h(`button.pdf-mark.${v.cls}`, { title: e.heading, onclick: () => showStatement(analysis, e.id, "") }, v.cls === "ok" ? "✓" : v.cls === "bad" ? "✗" : v.cls === "open" ? "?" : ""));
    }
    const items = [
      ...(analysis.sections as any[]).map((s) => ({ label: `${s.number}  ${s.title}`, level: s.level ?? 1, page: s.page, y: 0, run: () => view.scrollTo(s.page) })),
      ...(analysis.elements as any[]).map((e) => {
        const p = places.get(e.id);
        const v = verdictOf(analysis, e.id);
        return { label: e.heading, level: 5, page: e.page, y: p?.y ?? 0.5, cls: v.cls !== "none" ? v.cls : undefined, run: () => (view.scrollTo(e.page, p?.y ?? 0), showStatement(analysis, e.id, "")) };
      }),
    ].sort((a, b) => a.page - b.page || a.y - b.y);
    mount(spineHost, spine(items));
  }).catch((e) => toast(e.message, "error"));

  const self: Doc & { gotoElement(id: string): void } = {
    el,
    path,
    actions: h("div.actions-row", links.button, summary),
    commands: () => [
      { label: "Show the links to formal sources", run: () => links.overview() },
      { label: "Show the paper at a glance", run: () => analysis && showOverview(analysis, "") },
      { label: "Fit the page width", run: () => view.fitWidth() },
    ],
    gotoElement: (id) => {
      const p = places.get(id);
      if (p) view.scrollTo(p.page, p.y);
    },
    destroy: () => {
      ask.remove();
      stopHover();
      view.destroy();
    },
  };
  currentDoc = self;
  return self;
}

// -------------------------------------------------------------------- links

interface LinkTarget {
  type: string;
  /** A file of the workspace... */
  path?: string;
  /** ...or an address, pinned to a revision where possible. */
  href?: string;
  lines?: [number, number];
  declaration?: string;
  snippet?: string;
}
interface Link {
  id: string;
  kind: string;
  /** `formalized`, `partial`, `stated` (statement only) or `missing`. */
  status: string;
  /** `exactMatch`, `closeMatch` or `broadMatch`. */
  relation: string;
  subject: { page: number; rect: number[]; quads?: number[][]; text: string };
  object: LinkTarget[];
  note?: string;
}

const STATUS_WORD: Record<string, string> = { formalized: "formalized", partial: "partly formalized", stated: "statement only", missing: "not formalized" };

/**
 * Links between passages of a PDF (a sentence, an equation, a proof step)
 * and the formal source that corresponds to them. They live in a file next
 * to the PDF, `paper.pdf.links.json`, so they travel with the folder.
 * Bundles in the formal-companion overlay format are read as well.
 */
class Links {
  private items: Link[] = [];
  private file: string;
  private version: string | undefined;
  button: HTMLElement;

  constructor(private pdfPath: string, private view: PdfView, private host: HTMLElement) {
    this.file = `${pdfPath}.links.json`;
    this.button = h("button.action", { style: { display: "none" }, onclick: () => this.overview() });
  }

  async load(): Promise<void> {
    try {
      // Most papers have no links yet: ask before reading, rather than fail.
      const st = await api.get(`/api/fs/stat?${api.q({ path: this.file })}`);
      if (!st.exists) throw new Error("no links");
      const res = await api.raw("GET", `/api/fs/read?${api.q({ path: this.file })}`);
      this.version = res.headers.get("x-kurt-version") ?? undefined;
      this.items = parseLinks(await res.json());
    } catch {
      this.items = [];
    }
    this.paint();
  }

  private async save(): Promise<void> {
    const body = JSON.stringify({ schema: "kurt/links", schema_version: 1, source: basename(this.pdfPath), annotations: this.items }, null, 1);
    try {
      const res = await api.raw("PUT", `/api/fs/write?${api.q({ path: this.file, base: this.version })}`, undefined, body);
      this.version = (await res.json()).version;
    } catch (e: any) {
      toast(e.message, "error");
    }
    this.paint();
  }

  private paint(): void {
    this.view.clearRegions();
    for (const l of this.items) this.view.region(l.subject.page, l.subject.rect, l.subject.quads, l.status, `${STATUS_WORD[l.status] ?? l.status}${l.object[0]?.declaration ? " · " + l.object[0].declaration : ""}`, () => this.show(l));
    const done = this.items.filter((l) => l.status === "formalized").length;
    this.button.style.display = this.items.length ? "" : "none";
    mount(this.button, `${done}/${this.items.length} linked`);
  }

  /** Every link, with how much of the paper is formalized; the overlay can be hidden to read. */
  overview(): void {
    const done = this.items.filter((l) => l.status === "formalized").length;
    const hidden = this.host.classList.contains("hide-links");
    const sorted = [...this.items].sort((a, b) => a.subject.page - b.subject.page || a.subject.rect[1] - b.subject.rect[1]);
    lens.show(
      "Links to formal sources",
      h(
        "div",
        h("p.muted", this.items.length ? `${done} of ${this.items.length} passages are formalized.` : "Select a sentence, an equation or a proof step in the paper and choose Link to tie it to its formal counterpart."),
        this.items.length > 0 && h("div.progress", h("i", { style: { width: `${(done / this.items.length) * 100}%` } })),
        this.items.length > 0 && h("div.actions", h("button.pill", { onclick: () => (this.host.classList.toggle("hide-links"), this.overview()) }, hidden ? "Show links" : "Read without links")),
        h("ul.verdicts.link-list", sorted.map((l) => h("li", { onclick: () => (this.view.scrollTo(l.subject.page, Math.max(0, l.subject.rect[1] - 0.05)), this.show(l)) }, h(`span.badge.${l.status === "formalized" ? "ok" : l.status === "missing" ? "bad" : "open"}`, `p. ${l.subject.page}`), l.subject.text.length > 64 ? l.subject.text.slice(0, 62) + "…" : l.subject.text))),
      ),
    );
  }

  private async show(l: Link): Promise<void> {
    const targets = h("div");
    lens.show(
      l.kind === "proof_step" ? "Proof step" : l.kind.charAt(0).toUpperCase() + l.kind.slice(1),
      h(
        "div",
        h("blockquote.serif", l.subject.text),
        h("p", h(`span.badge.${l.status === "formalized" ? "ok" : l.status === "missing" ? "bad" : "open"}`, STATUS_WORD[l.status] ?? l.status), h("span.tag", l.relation)),
        l.note && h("p.muted", l.note),
        targets,
        h("div.actions", h("button.pill", { onclick: () => this.edit(l) }, "Edit"), h("button.pill", { onclick: () => ((this.items = this.items.filter((x) => x !== l)), void this.save(), lens.close()) }, "Remove")),
      ),
    );
    for (const o of l.object) {
      const pre = h("pre.draft", o.snippet ?? "");
      const where = o.lines ? `:${o.lines[0]}${o.lines[1] > o.lines[0] ? "–" + o.lines[1] : ""}` : "";
      targets.append(
        h("section", h("h5", o.declaration || o.type), pre, o.path && h("a", { onclick: () => nav.open(o.path!, o.lines?.[0]) }, `${o.path}${where}`), o.href && h("a", { href: o.href, target: "_blank", rel: "noreferrer" }, " source ", icon("ext", 12))),
      );
      // The file on disk is the truth; the stored snippet is a fallback.
      if (o.path && o.lines) {
        try {
          const text = await (await api.raw("GET", `/api/fs/read?${api.q({ path: o.path })}`)).text();
          pre.textContent = text.split("\n").slice(o.lines[0] - 1, o.lines[1]).join("\n");
        } catch {
          if (!o.snippet) pre.textContent = `${o.path} is not in the folder.`;
        }
      } else if (!o.snippet) pre.remove();
    }
  }

  create(region: { page: number; rect: number[]; quads: number[][]; text: string }): void {
    const kind = /^(Theorem|Lemma|Proposition|Corollary|Definition|Claim)\b/.exec(region.text)?.[1].toLowerCase() ?? "proof_step";
    this.edit({ id: `link-${Date.now().toString(36)}`, kind, status: "formalized", relation: "exactMatch", subject: region, object: [{ type: "lean" }] }, true);
  }

  private async edit(l: Link, fresh = false): Promise<void> {
    const o = l.object[0] ?? { type: "lean" };
    const list = await api.get("/api/fs/list").catch(() => ({ entries: [] }));
    const sources = (list.entries as any[]).filter((e) => !e.dir && kindOf(e.path) === "formal" || /\.(hop|anb)$/.test(e.path)).map((e) => e.path as string);
    const field = (value: string, placeholder: string) => h("input", { value, placeholder, spellcheck: false }) as HTMLInputElement;
    const select = (value: string, options: string[]) => h("select", options.map((x) => h("option", { value: x, selected: x === value }, STATUS_WORD[x] ?? x))) as HTMLSelectElement;
    const path = field(o.path ?? o.href ?? "", "proofs/Naor.lean or https://…");
    path.setAttribute("list", "link-sources");
    const lines = field(o.lines ? `${o.lines[0]}-${o.lines[1]}` : "", "12-18");
    const decl = field(o.declaration ?? "", "naor_hiding");
    const status = select(l.status, ["formalized", "partial", "stated", "missing"]);
    const relation = select(l.relation, ["exactMatch", "closeMatch", "broadMatch"]);
    const kind = select(l.kind, ["proof_step", "theorem", "lemma", "proposition", "corollary", "definition", "claim", "equation"]);
    const note = h("textarea", { rows: 2, placeholder: "How the formal statement differs, what is left…" }, l.note ?? "") as HTMLTextAreaElement;
    const save = async () => {
      const m = /^(\d+)(?:\s*[-–]\s*(\d+))?$/.exec(lines.value.trim());
      const target = path.value.trim();
      const isUrl = /^https?:/.test(target);
      const obj: LinkTarget = { type: FORMAL[ext(target)] ?? (ext(target) || "source"), declaration: decl.value.trim() || undefined };
      if (isUrl) obj.href = target;
      else if (target) obj.path = target;
      if (m) obj.lines = [Number(m[1]), Number(m[2] ?? m[1])];
      if (obj.path && obj.lines) {
        try {
          const text = await (await api.raw("GET", `/api/fs/read?${api.q({ path: obj.path })}`)).text();
          obj.snippet = text.split("\n").slice(obj.lines[0] - 1, obj.lines[1]).join("\n");
        } catch {}
      }
      Object.assign(l, { status: status.value, relation: relation.value, kind: kind.value, note: note.value.trim() || undefined, object: target || obj.declaration ? [obj] : [] });
      if (fresh) this.items.push(l);
      await this.save();
      void this.show(l);
    };
    lens.show(
      fresh ? "New link" : "Edit link",
      h(
        "div.link-form",
        h("blockquote.serif", l.subject.text.length > 300 ? l.subject.text.slice(0, 300) + "…" : l.subject.text),
        h("label", "Formal source (a file of the folder, or an address)", path, h("datalist", { id: "link-sources" }, sources.map((x) => h("option", { value: x })))),
        h("div.two", h("label", "Lines", lines), h("label", "Declaration", decl)),
        h("div.two", h("label", "Status", status), h("label", "Match", relation)),
        h("label", "Kind", kind),
        h("label", "Note", note),
        h("div.actions", h("button.pill", { onclick: () => void save() }, icon("check", 14), "Save")),
      ),
      !fresh,
    );
    path.focus();
  }
}

/** Reads Kurt's own link files and formal-companion overlay bundles. */
export function parseLinks(data: any): Link[] {
  const raw: any[] = Array.isArray(data?.annotations) ? data.annotations : [];
  const out: Link[] = [];
  for (const entry of raw) {
    const a = entry?.annotation ?? entry;
    const subj = Array.isArray(a?.subject) ? a.subject.find((x: any) => x.type === "pdf") ?? a.subject[0] : a?.subject;
    const loc = subj?.location ?? subj;
    if (!loc?.page || !Array.isArray(loc.rect)) continue;
    const objects: any[] = Array.isArray(a.object) ? a.object : a.object ? [a.object] : [];
    out.push({
      id: String(a.id ?? `link-${out.length}`),
      kind: String(a.kind ?? "proof_step"),
      status: String(a.status ?? "formalized"),
      relation: String(a.relation ?? "exactMatch"),
      subject: { page: Number(loc.page), rect: loc.rect.map(Number), quads: subj.quads ?? subj.extensions?.quads, text: String(subj.text ?? subj.title ?? "") },
      object: objects.map((o) => {
        const lines = o.lines ?? o.location?.lines;
        const frag = /L(\d+)(?:-L(\d+))?/.exec(o.destination?.fragment ?? "");
        return {
          type: String(o.type ?? "source"),
          path: o.path,
          href: o.href ?? o.destination?.href ?? o.uri,
          lines: Array.isArray(lines) ? [Number(lines[0]), Number(lines[1] ?? lines[0])] : frag ? [Number(frag[1]), Number(frag[2] ?? frag[1])] : undefined,
          declaration: o.declaration?.id ?? o.declaration,
          snippet: o.snippet?.text ?? o.snippet,
        } as LinkTarget;
      }),
      note: a.note,
    });
  }
  return out;
}

// ------------------------------------------------------ editor beside a pane

async function editorDoc(path: string, pane: HTMLElement | null, onText: (text: string, ed: Editor) => void, keys: { key: string; run: () => boolean }[] = []): Promise<{ doc: Doc; editor: Editor; buf: Buffer }> {
  const buf = new Buffer(path);
  const text = await buf.load();
  const left = h("div.pane.left");
  const el = h(`div.doc.code${pane ? "" : ".solo"}`, left, pane && h("div.divider"), pane && h("div.pane.right", pane));
  const run = debounce(() => onText(editor.text, editor), 220);
  const editor = new Editor(left, { doc: text, ext: ext(path), onChange: () => (buf.changed(), run()), keys: [{ key: "Mod-s", run: () => (void buf.save(true), true) }, ...keys] });
  buf.bind(() => editor.text);
  buf.onReload = (tx) => editor.setText(tx);
  void editor.setVim(store.get("vim", false));
  onText(text, editor);
  const doc: Doc = { el, path, actions: h("div.actions-row", buf.status), commands: () => [], goto: (l) => editor.goto(l), destroy: () => (buf.close(), editor.destroy()) };
  return { doc, editor, buf };
}

const NEGL: Record<string, [string, string]> = { negligible: ["ok", "negligible"], conditional: ["open", "negligible under sub-exponential hardness"], not_negligible: ["bad", "not negligible"] };

/** A proof by a sequence of games: the chain, the sum of the bounds, the claim. */
export async function openHop(path: string): Promise<Doc> {
  const pane = h("div.ribbon-pane");
  const tools = api.get("/api/tools").catch(() => []);
  const { doc } = await editorDoc(path, pane, async (source, ed) => {
    try {
      const r = await api.post("/api/games/check", { source });
      ed.setMarks([]);
      mount(pane, (r.reports as any[]).map((rep) => ribbon(rep, path, tools)));
    } catch (e: any) {
      if (e.body?.line) ed.setMarks([{ line: e.body.line, severity: "error", message: e.body.message }]);
      pane.classList.add("stale");
      return;
    }
    pane.classList.remove("stale");
  });
  return doc;
}

function ribbon(r: any, path: string, tools: Promise<any[]>): HTMLElement {
  const dir = path.includes("/") ? path.slice(0, path.lastIndexOf("/") + 1) : "";
  const games = new Map<string, any>((r.games as any[]).map((g) => [g.id, g]));
  const chain = (r.chain as string[]).flatMap((g, i) => {
    const step = (r.steps as any[]).find((s) => s.from === r.chain[i - 1] && s.to === g);
    return [
      i > 0 && h("div.hop", { title: step?.comment ?? "" }, h("span.hop-just", step?.justification ?? ""), h("span.hop-line"), h("span.hop-bound", step?.bound === "0" ? "=" : `≤ ${step?.bound ?? "?"}`)),
      h("div.game", h("b", g), h("span", games.get(g)?.description ?? "")),
    ];
  });
  const [ncls, nword] = NEGL[r.negligibility] ?? ["open", r.negligibility];
  const c = r.concrete;
  const smt = h("div.recheck");
  const runSmt = async (btn: HTMLElement) => {
    btn.classList.add("busy");
    try {
      const x = await api.post("/api/tools/run", { tool: "z3", files: [{ name: "bound.smt2", content: r.smtlib }], main: "bound.smt2" });
      const unsat = /^unsat/m.test(x.stdout);
      mount(smt, h(`div.verdict.${unsat ? "ok" : "bad"}`, icon(unsat ? "check" : "cross", 14), unsat ? "Z3 confirms the claimed bound covers the derived one." : `Z3 answered ${x.stdout.trim().split("\n")[0]}.`));
    } catch (e: any) {
      toast(e.message, "error");
    }
    btn.classList.remove("busy");
  };
  const smtBtn: HTMLElement = h("button.link", { style: { display: "none" }, onclick: () => runSmt(smtBtn) }, "Check with Z3");
  if (r.smtlib) void tools.then((ts) => ts.some((x: any) => x.tool.id === "z3" && x.status?.available) && (smtBtn.style.display = ""));
  return h(
    "section.ribbon",
    h("h3.serif", r.title ?? r.name),
    h("div.chain-v", chain),
    h("div.sum", h("span.muted", "advantage ≤"), h("code.big", r.derived)),
    h("div.row", h(`span.badge.${ncls}`, nword), r.claim && h(`span.badge.${r.claim.holds ? "ok" : "bad"}`, r.claim.holds ? "the claim holds" : "the claim does not follow"), r.claim && !r.claim.holds && r.claim.residual && h("span.muted", `missing: ${r.claim.residual}`)),
    c && h("div.bits", h("div.bits-num", c.security_bits.toFixed(1)), h("div", h("b", "bits of security"), h("div.muted", (c.assignments as [string, string][]).map(([k, v]) => `${k} = ${v}`).join(", ")), h("div.bars", (c.terms as [string, number][]).slice(0, 4).map(([term, lg]) => h("div.bits-bar", h("i", { style: { width: `${Math.max(3, Math.min(100, (-lg / 256) * 100))}%` } }), h("span", `${term}  2^${lg.toFixed(1)}`)))))),
    (r.warnings as string[]).map((w) => h("p.note", w)),
    h("div.targets", h("button.link", { onclick: () => nav.newFile(`${dir}${r.name}.ec`, r.easycrypt) }, "EasyCrypt skeleton"), r.smtlib && h("button.link", { onclick: () => nav.newFile(`${dir}${r.name}.smt2`, r.smtlib) }, "SMT-LIB"), smtBtn),
    smt,
  );
}

/** A protocol: the message chart, the goals, and models for the symbolic provers. */
export async function openAnb(path: string): Promise<Doc> {
  const pane = h("div.proto-pane");
  const tools = api.get("/api/tools").catch(() => []);
  const dir = path.includes("/") ? path.slice(0, path.lastIndexOf("/") + 1) : "";
  const { doc } = await editorDoc(path, pane, async (source, ed) => {
    try {
      const r = await api.post("/api/protocols/compile", { source });
      ed.setMarks([]);
      const ts: any[] = await tools;
      const models: [string, string, string, string][] = [["proverif", "ProVerif", `${r.models.name}.pv`, r.models.proverif], ["tamarin", "Tamarin", `${r.models.name}.spthy`, r.models.tamarin]];
      if (r.models.verifpal) models.push(["verifpal", "Verifpal", `${r.models.name}.vp`, r.models.verifpal]);
      const out = h("div.recheck");
      mount(
        pane,
        chart(r.roles.map((x: any) => x.name ?? x), r.messages, (line) => ed.goto(line)),
        h("ul.goals", (r.goals as string[]).map((g) => h("li", g))),
        h("div.models", models.map(([id, label, file, textOf]) => {
          const installed = ts.some((x) => x.tool.id === id && x.status?.available);
          const run: HTMLElement = h("button.link", {
            onclick: async () => {
              run.classList.add("busy");
              try {
                const x = await api.post("/api/tools/run", { tool: id, files: [{ name: file, content: textOf }], main: file, timeout_secs: 300 });
                mount(out, h(`div.verdict.${x.verdict === "verified" ? "ok" : x.verdict === "falsified" ? "bad" : ""}`, `${label}: ${x.verdict}`), h("ul.items", (x.items as any[]).map((i) => h(`li.${i.status}`, h("b", i.status), " ", i.name))));
              } catch (e: any) {
                toast(e.message, "error");
              }
              run.classList.remove("busy");
            },
          }, `Run ${label}`);
          return h("div.model", h("b", label), installed ? run : h("span.muted", "not installed"), h("button.link", { onclick: () => nav.newFile(dir + file, textOf) }, `Open ${file}`));
        })),
        out,
      );
      pane.classList.remove("stale");
    } catch (e: any) {
      if (e.body?.line) ed.setMarks([{ line: e.body.line, severity: "error", message: e.body.message }]);
      pane.classList.add("stale");
    }
  });
  return doc;
}

function chart(roles: string[], messages: any[], goto: (line: number) => void): HTMLElement {
  const W = 150;
  const top = 44;
  const step = 46;
  const width = Math.max(1, roles.length) * W + 60;
  const height = top + messages.length * step + 30;
  const x = (r: string) => 30 + W / 2 + Math.max(0, roles.indexOf(r)) * W;
  let s = `<svg viewBox="0 0 ${width} ${height}" width="100%" style="max-width:${width}px">`;
  for (const r of roles) s += `<text x="${x(r)}" y="22" text-anchor="middle" class="role">${esc(r)}</text><line x1="${x(r)}" y1="32" x2="${x(r)}" y2="${height - 12}" class="life"/>`;
  messages.forEach((m, i) => {
    const y = top + i * step + 20;
    const x1 = x(m.from);
    const x2 = x(m.to);
    const dirn = x2 > x1 ? -1 : 1;
    s += `<g class="msg" data-line="${m.line}"><line x1="${x1}" y1="${y}" x2="${x2}" y2="${y}"/><path d="M${x2} ${y} l${dirn * 8} -4 v8z"/><text x="${(x1 + x2) / 2}" y="${y - 7}" text-anchor="middle">${esc(m.term.length > 44 ? m.term.slice(0, 42) + "…" : m.term)}</text></g>`;
  });
  const el = h("div.chart", { html: s + "</svg>" });
  el.addEventListener("click", (e) => {
    const g = (e.target as Element).closest<SVGGElement>(".msg");
    if (g) goto(Number(g.dataset.line));
  });
  return el;
}

/** A file for a proof tool: checked by that tool, with its findings on the lines they concern. */
export async function openFormal(path: string, toolId: string): Promise<Doc> {
  const out = h("div.run-out");
  const check: HTMLElement = h("button.action", { title: "⌘↵", onclick: () => void run() }, icon("play", 13), t("Check"));
  let ed: Editor;
  const run = async () => {
    check.classList.add("busy");
    try {
      const r = await api.post("/api/tools/run", { path, text: ed.text, timeout_secs: 300 });
      const cls = r.verdict === "verified" ? "ok" : r.verdict === "falsified" || r.verdict === "failed" || r.verdict === "error" ? "bad" : "open";
      ed.setMarks((r.items as any[]).filter((i) => i.line).map((i) => ({ line: i.line, severity: i.status === "warning" ? "warning" : "error", message: i.detail || i.name })));
      const raw = `${r.stdout}${r.stderr}`.trim();
      mount(out, h(`div.verdict.${cls}`, icon(cls === "ok" ? "check" : cls === "bad" ? "cross" : "dot", 14), `${r.tool}: ${r.timed_out ? "timed out" : r.verdict} · ${r.duration_ms} ms`), (r.items as any[]).length > 0 && h("ul.items", (r.items as any[]).map((i) => h(`li.${i.status}`, { onclick: () => i.line && ed.goto(i.line) }, h("b", i.status), " ", i.name, i.line ? ` · line ${i.line}` : ""))), raw && h("pre.raw", raw.length > 6000 ? raw.slice(0, 6000) + "\n…" : raw));
      out.classList.add("show");
    } catch (e: any) {
      const hint = e.status === 503 ? e.message : e.message;
      mount(out, h("div.verdict", hint));
      out.classList.add("show");
    }
    check.classList.remove("busy");
  };
  const { doc, editor } = await editorDoc(path, null, () => {}, [{ key: "Mod-Enter", run: () => (void run(), true) }]);
  ed = editor;
  doc.el.append(out);
  // The button only exists when the tool does.
  check.style.display = "none";
  void api.get("/api/tools").then((ts: any[]) => {
    const tool = ts.find((x) => x.tool.id === toolId);
    if (tool?.status?.available) check.style.display = "";
    else if (tool) (mount(out, h("div.verdict", `${tool.tool.name} is not installed. `, h("span.muted", tool.tool.install))), out.classList.add("show"));
  });
  doc.actions.append(check);
  doc.commands = () => [{ label: `Check with ${toolId}`, run: () => void run() }];
  return doc;
}

export async function openText(path: string): Promise<Doc> {
  return (await editorDoc(path, null, () => {})).doc;
}

// ------------------------------------------------------------------ answers

/** A question, answered by derivations the kernel has checked. */
export function answerSheet(question: string): Doc {
  const body = h("div.sheet-body", h("div.loading", h("span"), h("span"), h("span")));
  const hyps: string[] = store.get("hypotheses", []);
  const el = h("div.doc.sheet", h("div.sheet", h("h1.serif", question), body));
  void (async () => {
    try {
      const r = await api.post("/api/ask", { question, hypotheses: hyps });
      const i = r.interpretation;
      if (!r.response) {
        const status = await api.get("/api/status");
        if (status.oracle) return oracle(question, body);
        return mount(body, h("p.muted", "Kurt could not turn this into a query. Try naming the objects: “Does OWF imply PKE?”, “What follows from LWE?”, or a query such as "), h("code", "implies_bb(owf, X)"));
      }
      const resp = r.response;
      const answers = resp.answers as any[];
      const vars = answers.length ? Object.keys(answers[0].bindings) : [];
      mount(
        body,
        h("p.reading", i.reading, " ", h("code", r.query), (r.hypotheses as string[]).map((x) => h("span.chip.hyp", x))),
        (resp.contradictions as any[]).length > 0 && h("div.check.bad", h("div.check-head", h("span.badge.bad", "contradiction"), "The assumptions contradict the knowledge base."), proofView(resp.contradictions[0])),
        !answers.length && h("div.answer", h("div.verdict-line", h("span.big-no", t("No derivation"))), resp.why_not && whyNot(resp.why_not)),
        answers.length > 0 && !vars.length && h("div.answer", h("div.verdict-line", h("span.big-yes", t("Yes"))), proofView(answers[0].proofs[0])),
        vars.length > 0 && h("div.answers", answers.map((a) => h("details.answer-row", h("summary", vars.map((v) => h("span.binding", a.bindings[v].label)), h("span.seal-mini", "⊢")), proofView(a.proofs[0])))),
        resp.truncated && h("p.muted", "More answers exist."),
      );
    } catch (e: any) {
      mount(body, h("p.muted", e.message));
    }
  })();
  return { el, path: "", actions: h("div.actions-row"), commands: () => [], destroy: () => {} };
}

function whyNot(w: any): HTMLElement {
  const lines: string[] = [];
  const walk = (x: any, depth: number) => {
    if (!x || depth > 3) return;
    if (x.reason || x.text) lines.push(`${"  ".repeat(depth)}${x.text ?? x.reason}`);
    for (const k of ["missing", "candidates", "premises", "children"]) if (Array.isArray(x[k])) x[k].slice(0, 6).forEach((y: any) => (typeof y === "string" ? lines.push(`${"  ".repeat(depth + 1)}${y}`) : walk(y, depth + 1)));
  };
  walk(w, 0);
  return h("div.why", h("h5", "Why not"), lines.length ? h("pre.raw", lines.join("\n")) : h("pre.raw", JSON.stringify(w, null, 1).slice(0, 1500)));
}

async function oracle(question: string, body: HTMLElement): Promise<void> {
  try {
    const r = await api.post("/api/oracle", { question });
    mount(body, h("p.muted", `No pattern matched; ${r.model} proposed queries. Only what the kernel checked is shown as true.`), (r.results as any[]).map((x) => h("details.answer-row", h("summary", h("code", x.proposal.query), h(`span.badge.${x.status === "verified" ? "ok" : "open"}`, x.status.replace("_", " "))), x.response?.answers?.[0]?.proofs?.[0] && proofView(x.response.answers[0].proofs[0]))));
  } catch (e: any) {
    mount(body, h("p.muted", e.message));
  }
}

export function kindOf(path: string): "tex" | "pdf" | "hop" | "anb" | "formal" | "text" | "image" | "other" {
  const e = ext(path);
  if (e === "tex") return "tex";
  if (e === "pdf") return "pdf";
  if (e === "hop") return "hop";
  if (e === "anb") return "anb";
  if (FORMAL[e]) return "formal";
  if (/^(png|jpe?g|gif|svg|webp)$/.test(e)) return "image";
  if (/^(bib|sty|cls|kl|md|txt|toml|json|yaml|yml|bst|tikz|py|rs|sh|csv|gitignore|cfg|ini|c|h|js|ts)$/.test(e) || !e) return "text";
  return "other";
}

export const FORMAL: Record<string, string> = { v: "coq", lean: "lean", thy: "isabelle", ec: "easycrypt", pv: "proverif", spthy: "tamarin", vp: "verifpal", smt2: "z3", fst: "fstar", ocv: "cryptoverif", cv: "cryptoverif", sp: "squirrel" };

export async function openDoc(path: string): Promise<Doc> {
  switch (kindOf(path)) {
    case "tex":
      return openTex(path);
    case "pdf":
      return openPdf(path);
    case "hop":
      return openHop(path);
    case "anb":
      return openAnb(path);
    case "formal":
      return openFormal(path, FORMAL[ext(path)]);
    case "image":
      return { el: h("div.doc.image", h("img", { src: `/api/fs/read?${api.q({ path })}`, alt: basename(path) })), path, actions: h("div.actions-row"), commands: () => [], destroy: () => {} };
    default:
      return openText(path);
  }
}
