// The shell: one surface, one input. Nothing is listed until it is asked
// for; what a file can do appears when the file is open.

import "@fontsource-variable/inter";
import "@fontsource-variable/newsreader";
import "@fontsource-variable/newsreader/wght-italic.css";
import "@fontsource-variable/jetbrains-mono";
import "katex/dist/katex.min.css";
import "./style.css";

import { Atlas } from "./atlas";
import { answerSheet, kindOf, openDoc, type Doc } from "./docs";
import { Lens, paperLink, setLens, setNav, showConcept } from "./lens";
import { api, basename, debounce, ext, h, icon, logo, mount, store, t, toast, toggleLang } from "./ui";

interface Entry {
  path: string;
  dir: boolean;
  size: number;
  modified: number;
}

const app = document.getElementById("app")!;
const stage = h("main.stage");
const crumb = h("button.crumb");
const actionsHost = h("div.bar-actions");
const lens = new Lens();
setLens(lens);
let files: Entry[] = [];
let workspace = { name: "", root: "" };
let doc: Doc | null = null;
let atlas: Atlas | null = null;
let atlasEl: HTMLElement | null = null;
let status: any = null;

// ------------------------------------------------------------------- routes

function go(hash: string): void {
  if (location.hash === hash) void route();
  else location.hash = hash;
}

const nav = {
  open: (path: string, line?: number) => go(`#/open/${encodeURI(path)}${line ? `?line=${line}` : ""}`),
  atlas: (focus?: string, footprint?: string[]) => {
    pendingFootprint = footprint ?? null;
    go(`#/atlas${focus ? "/" + focus : ""}`);
  },
  ask: (q: string) => go(`#/ask/${encodeURIComponent(q)}`),
  newFile: async (path: string, content: string) => {
    try {
      const exists = files.some((f) => f.path === path);
      if (!exists) await api.post("/api/fs/create", { path, content });
      await refreshFiles();
      nav.open(path);
    } catch (e: any) {
      toast(e.message, "error");
    }
  },
};
setNav(nav);
let pendingFootprint: string[] | null = null;

async function route(): Promise<void> {
  const raw = decodeURI(location.hash.replace(/^#\/?/, ""));
  const [head, query] = raw.split("?");
  lens.close();
  closePalette();
  if (head.startsWith("atlas")) return showAtlas(head.split("/")[1]);
  hideAtlas();
  if (head.startsWith("open/")) {
    const path = head.slice(5);
    const line = Number(new URLSearchParams(query ?? "").get("line")) || 0;
    if (doc?.path === path) return void (line && doc.goto?.(line));
    return openPath(path, line);
  }
  if (head.startsWith("ask/")) return setDoc(answerSheet(decodeURIComponent(head.slice(4))), "");
  setDoc(null, "");
  mount(stage, desk());
}

function setDoc(next: Doc | null, path: string): void {
  doc?.destroy();
  doc = next;
  mount(actionsHost, next?.actions);
  mount(crumb, h("span.ws", workspace.name), path && h("span.sep", "/"), path && h("span.file", path));
  document.title = path ? `${basename(path)} · Kurt` : "Kurt";
  if (next) mount(stage, next.el);
}

async function openPath(path: string, line = 0): Promise<void> {
  if (kindOf(path) === "other") return toast(`Kurt cannot open .${ext(path)} files`, "error");
  mount(stage, h("div.loading.center", h("span"), h("span"), h("span")));
  try {
    const d = await openDoc(path);
    setDoc(d, path);
    if (line) d.goto?.(line);
    const recent = store.get<string[]>("recent", []).filter((p) => p !== path);
    store.set("recent", [path, ...recent].slice(0, 12));
  } catch (e: any) {
    setDoc(null, "");
    mount(stage, h("div.empty", h("p", e.message), h("button.pill", { onclick: () => go("#/") }, t("Home"))));
  }
}

function showAtlas(focus?: string): void {
  if (!atlas) {
    atlas = new Atlas();
    atlasEl = h("div.atlas-layer", atlas.el);
    app.append(atlasEl);
  }
  doc?.el.classList.add("behind");
  atlasEl!.classList.add("show");
  document.body.classList.add("in-atlas");
  mount(crumb, h("span.ws", workspace.name), h("span.sep", "/"), h("span.file", t("Atlas")));
  mount(actionsHost);
  atlas.start();
  if (pendingFootprint) (void atlas.setFootprint(pendingFootprint), (pendingFootprint = null));
  if (focus) void atlas.focusOn(focus);
}

function hideAtlas(): void {
  if (!atlasEl?.classList.contains("show")) return;
  atlasEl.classList.remove("show");
  document.body.classList.remove("in-atlas");
  atlas?.stop();
}

// --------------------------------------------------------------------- omni

interface Item {
  kind: string;
  label: string;
  detail?: string;
  icon: Parameters<typeof icon>[0];
  run: () => void;
  node?: HTMLElement;
}

function fuzzy(query: string, text: string): number {
  const q = query.toLowerCase();
  const s = text.toLowerCase();
  const at = s.indexOf(q);
  if (at >= 0) return 100 - at * 0.5 - s.length * 0.05 + (basename(s).startsWith(q) ? 40 : 0);
  let i = 0;
  let score = 0;
  let last = -1;
  for (const c of q) {
    const j = s.indexOf(c, i);
    if (j < 0) return -1;
    score += j === last + 1 ? 3 : 1;
    last = j;
    i = j + 1;
  }
  return score - s.length * 0.05;
}

function commands(): Item[] {
  const list: Item[] = [
    { kind: t("Command"), label: t("Atlas"), detail: "the map of concepts", icon: "atlas", run: () => nav.atlas() },
    { kind: t("Command"), label: t("New paper"), icon: "plus", run: () => void createFile("paper.tex") },
    { kind: t("Command"), label: t("New file…"), detail: "name.tex · .hop · .anb · .lean · .v · .smt2", icon: "plus", run: () => openPalette("new ") },
    { kind: t("Command"), label: t("Open the example"), icon: "paper", run: () => void example() },
    { kind: t("Command"), label: t("Toggle theme"), icon: "sun", run: toggleTheme },
    { kind: t("Command"), label: t("Switch language"), detail: "English · 中文", icon: "dot", run: toggleLang },
    { kind: t("Command"), label: t("Vim keys"), detail: store.get("vim", false) ? "on" : "off", icon: "dot", run: () => (store.set("vim", !store.get("vim", false)), location.reload()) },
    { kind: t("Command"), label: t("Sync the corpus"), detail: status?.corpus?.url, icon: "paper", run: () => void syncCorpus() },
    { kind: t("Command"), label: t("Home"), icon: "back", run: () => go("#/") },
  ];
  for (const c of doc?.commands() ?? []) list.unshift({ kind: t("Command"), label: c.label, icon: "play", run: c.run });
  return list;
}

const FILE_ICON: Record<string, Parameters<typeof icon>[0]> = { tex: "paper", pdf: "pdf", hop: "seal", anb: "split" };

class Omni {
  input: HTMLInputElement;
  list: HTMLElement;
  el: HTMLElement;
  private items: Item[] = [];
  private sel = 0;
  private seq = 0;

  constructor(private placeholder: string, private onRun: () => void = () => {}) {
    this.input = h("input", { placeholder, spellcheck: false, autocomplete: "off" }) as HTMLInputElement;
    this.list = h("div.omni-list");
    this.el = h("div.omni", h("div.omni-field", icon("search", 17), this.input), this.list);
    this.input.addEventListener("input", () => void this.update());
    this.input.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown" || (e.key === "n" && e.ctrlKey)) (e.preventDefault(), this.move(1));
      else if (e.key === "ArrowUp" || (e.key === "p" && e.ctrlKey)) (e.preventDefault(), this.move(-1));
      else if (e.key === "Enter") (e.preventDefault(), this.run(this.sel));
    });
  }

  private move(d: number): void {
    if (!this.items.length) return;
    this.sel = (this.sel + d + this.items.length) % this.items.length;
    this.paint();
    this.list.querySelector(".sel")?.scrollIntoView({ block: "nearest" });
  }

  private run(i: number): void {
    const item = this.items[i];
    if (!item) return;
    this.onRun();
    item.run();
  }

  private paint(): void {
    let lastKind = "";
    mount(
      this.list,
      this.items.map((it, i) => {
        const head = it.kind !== lastKind ? h("div.omni-kind", it.kind) : null;
        lastKind = it.kind;
        return [head, h(`div.omni-item${i === this.sel ? ".sel" : ""}`, { onmousemove: () => this.sel !== i && ((this.sel = i), this.paint()), onclick: () => this.run(i) }, icon(it.icon, 15), it.node ?? h("span.label", it.label), it.detail && h("span.detail", it.detail))];
      }),
    );
  }

  async update(): Promise<void> {
    const q = this.input.value.trim();
    const seq = ++this.seq;
    const items: Item[] = [];
    const fileItem = (f: Entry): Item => ({ kind: t("File"), label: basename(f.path), detail: f.path.includes("/") ? f.path.slice(0, f.path.lastIndexOf("/")) : "", icon: FILE_ICON[ext(f.path)] ?? "file", run: () => nav.open(f.path) });
    if (!q) {
      const recent = store.get<string[]>("recent", []).map((p) => files.find((f) => f.path === p)).filter((f): f is Entry => !!f);
      items.push(...recent.slice(0, 6).map((f) => ({ ...fileItem(f), kind: t("Recent") })));
      if (this.placeholder === t("Search or ask…")) items.push(...commands());
      this.items = items;
      this.sel = 0;
      return this.paint();
    }
    const newName = /^new\s+(\S+\.\w+)$/i.exec(q)?.[1] ?? (/^[\w./-]+\.(tex|hop|anb|bib|v|lean|thy|ec|pv|spthy|vp|smt2|fst|md|txt)$/.test(q) && !files.some((f) => f.path === q) ? q : null);
    if (newName) items.push({ kind: t("Command"), label: `Create ${newName}`, icon: "plus", run: () => void createFile(newName) });
    if (/^(https?:\/\/\S+|e?print[ :]?\d{4}\/\d+|arxiv[ :]?\d{4}\.\d{4,5}(v\d+)?|\d{4}\.\d{4,5}(v\d+)?)$/i.test(q)) items.push({ kind: t("Fetch"), label: q, detail: "download into papers/", icon: "pdf", run: () => void fetchPaper(q) });
    const ranked = files.filter((f) => !f.dir).map((f) => ({ f, s: fuzzy(q, f.path) })).filter((x) => x.s > 0).sort((a, b) => b.s - a.s).slice(0, 6);
    items.push(...ranked.map((x) => fileItem(x.f)));
    items.push(...commands().map((c) => ({ c, s: fuzzy(q, c.label) })).filter((x) => x.s > 4).sort((a, b) => b.s - a.s).slice(0, 3).map((x) => x.c));
    const question: Item = { kind: t("Ask"), label: q, detail: "↵", icon: "ask", run: () => nav.ask(q) };
    const asksFirst = /\?$|^(does|do|is|are|can|what|which|how|why|if|assuming|suppose)\b|[a-z_]+\(.*\)/i.test(q);
    if (asksFirst) items.unshift(question);
    this.items = [...items, ...(asksFirst ? [] : [question])];
    this.sel = 0;
    this.paint();
    if (q.length < 2) return;
    try {
      const r = await api.get(`/api/search?${api.q({ q })}`);
      if (seq !== this.seq) return;
      const concepts: Item[] = (r.concepts as any[]).map((c) => ({ kind: t("Concept"), label: c.name, detail: c.kind, icon: "concept", run: () => (kindOfView() === "desk" ? nav.atlas(c.id) : void showConcept(c.id)) }));
      const papers: Item[] = (r.papers as any[]).map((p) => ({ kind: t("Paper"), label: p.paper.title, icon: "paper", node: paperLink(p.paper), run: () => (this.list.querySelector<HTMLElement>(".sel .paper-link") ?? null)?.click() }));
      const tail = asksFirst ? [] : [question];
      const head = asksFirst ? [question] : [];
      this.items = [...head, ...items.filter((i) => i !== question), ...concepts, ...papers, ...tail];
      this.paint();
    } catch {}
  }
}

function kindOfView(): "desk" | "doc" | "atlas" {
  return atlasEl?.classList.contains("show") ? "atlas" : doc ? "doc" : "desk";
}

let palette: HTMLElement | null = null;
function openPalette(prefill = ""): void {
  closePalette();
  const omni = new Omni(t("Search or ask…"), closePalette);
  palette = h("div.palette-back", { onmousedown: (e: Event) => e.target === palette && closePalette() }, h("div.palette", omni.el));
  document.body.append(palette);
  omni.input.value = prefill;
  omni.input.focus();
  void refreshFiles().then(() => omni.update());
  void omni.update();
}
function closePalette(): void {
  palette?.remove();
  palette = null;
}

// --------------------------------------------------------------------- desk

/** The atlas, faint and enlarged, behind the desk; one for the session. */
let deskMap: Atlas | null = null;

function desk(): HTMLElement {
  const omni = new Omni(t("Open a paper, ask a question, or start writing"));
  const starters = h("div.starters");
  deskMap ??= new Atlas({ backdrop: true });
  const el = h("div.desk", deskMap.el, h("div.desk-inner", h("div.mark", logo(60)), omni.el, starters));
  requestAnimationFrame(() => deskMap?.start());
  const paintStarters = () => {
    const recent = store.get<string[]>("recent", []).filter((p) => files.some((f) => f.path === p));
    mount(
      starters,
      !recent.length && [
        h("button.starter", { onclick: () => void example() }, h("b", t("Open the example")), h("span", "A short paper with a true theorem, a false one and a proof by games.")),
        h("button.starter", { onclick: () => void createFile("paper.tex") }, h("b", t("New paper")), h("span", "A LaTeX file with the usual theorem environments.")),
        h("button.starter", { onclick: () => nav.atlas() }, h("b", t("Atlas")), h("span", `${status?.kb?.concepts ?? ""} concepts of cryptography and complexity on one map.`)),
      ],
    );
    void omni.update();
  };
  paintStarters();
  void refreshFiles().then(paintStarters);
  setTimeout(() => omni.input.focus(), 30);
  return el;
}

async function example(): Promise<void> {
  try {
    const r = await api.post("/api/fs/example");
    await refreshFiles();
    nav.open(r.open);
  } catch (e: any) {
    toast(e.message, "error");
  }
}

async function createFile(name: string): Promise<void> {
  let path = name;
  for (let n = 2; files.some((f) => f.path === path); n++) path = name.replace(/(\.\w+)$/, ` ${n}$1`);
  try {
    await api.post("/api/fs/create", { path });
    await refreshFiles();
    nav.open(path);
  } catch (e: any) {
    toast(e.message, "error");
  }
}

async function fetchPaper(q: string): Promise<void> {
  toast(`Fetching ${q}…`);
  try {
    const r = await api.post("/api/fs/fetch", { url: q });
    await refreshFiles();
    nav.open(r.path);
  } catch (e: any) {
    toast(e.message, "error");
  }
}

async function syncCorpus(): Promise<void> {
  toast("Syncing the corpus…");
  try {
    const r = await api.post("/api/corpus/sync", {});
    toast(`Corpus: ${r.stats?.added ?? 0} new papers`);
  } catch (e: any) {
    toast(e.message, "error");
  }
}

async function refreshFiles(): Promise<void> {
  try {
    const r = await api.get("/api/fs/list");
    files = r.entries;
    workspace = { name: r.name, root: r.root };
  } catch {}
}

// -------------------------------------------------------------------- shell

function toggleTheme(): void {
  const next = document.documentElement.dataset.theme === "dark" ? "light" : "dark";
  document.documentElement.dataset.theme = next;
  try {
    localStorage.setItem("kurt.theme", next);
  } catch {}
}

function shell(): void {
  crumb.addEventListener("click", () => openPalette());
  const bar = h(
    "header.bar",
    h("button.logo", { title: t("Home"), "aria-label": "Kurt", onclick: () => go("#/") }, logo(18)),
    crumb,
    h("div.grow"),
    actionsHost,
    h("button.icon-btn.atlas-btn", { title: `${t("Atlas")}  ⌘G`, onclick: () => (kindOfView() === "atlas" ? history.back() : nav.atlas()) }, icon("atlas", 17)),
    h("button.kbd", { onclick: () => openPalette() }, "⌘K"),
  );
  mount(app, bar, h("div.work", stage, lens.el));
  lens.onToggle = (open) => document.body.classList.toggle("lens-open", open);

  window.addEventListener("keydown", (e) => {
    const mod = e.metaKey || e.ctrlKey;
    if (mod && (e.key === "k" || e.key === "p")) (e.preventDefault(), palette ? closePalette() : openPalette());
    else if (mod && e.key === "g") (e.preventDefault(), kindOfView() === "atlas" ? history.back() : nav.atlas());
    else if (e.key === "Escape") {
      if (palette) closePalette();
      else if (lens.open) lens.close();
      else if (kindOfView() === "atlas") history.back();
    }
  });
  window.addEventListener("hashchange", () => void route());
  window.addEventListener("focus", debounce(() => void refreshFiles(), 200));

  // Dropping files anywhere adds them to the folder and opens the first.
  let depth = 0;
  const veil = h("div.drop-veil", t("Drop to add to the workspace"));
  document.body.append(veil);
  window.addEventListener("dragenter", (e) => {
    if (!e.dataTransfer?.types.includes("Files")) return;
    depth++;
    veil.classList.add("show");
  });
  window.addEventListener("dragleave", () => --depth <= 0 && ((depth = 0), veil.classList.remove("show")));
  window.addEventListener("dragover", (e) => e.preventDefault());
  window.addEventListener("drop", async (e) => {
    e.preventDefault();
    depth = 0;
    veil.classList.remove("show");
    const list = [...(e.dataTransfer?.files ?? [])];
    let first = "";
    for (const f of list) {
      try {
        const res = await api.raw("POST", `/api/fs/upload?${api.q({ dir: ext(f.name) === "pdf" ? "papers" : "" })}`, undefined, f, { "x-filename": encodeURIComponent(f.name) });
        first ||= (await res.json()).path;
      } catch (err: any) {
        toast(err.message, "error");
      }
    }
    await refreshFiles();
    if (first) nav.open(first);
  });
}

async function boot(): Promise<void> {
  shell();
  try {
    status = await api.get("/api/status");
    workspace = status.workspace;
  } catch (e: any) {
    toast(e.message, "error");
  }
  await refreshFiles();
  void route();
}

void boot();
