// The typeset page beside a LaTeX source in Kurt for macOS.
//
// The application owns everything else; this page only draws the document
// and reports what is done to it. Calls come in through `window.kurt`,
// events go out through the `kurt` message handler:
//
//   render(text, bib, base)   typeset the source; `base` resolves images
//   sync(line, force)         show where the cursor is
//   badges(list)              verdicts beside statements: {line, cls, id, title}
//   lexicon(lex)              the concepts to recognise under the pointer
//
//   {type: "goto", line}                 double-click on a block
//   {type: "ref", line}                  a click on a cross-reference
//   {type: "cite", key}                  a click on a citation
//   {type: "statement", id}              a click on a verdict
//   {type: "concept", id}                a click on a recognised term
//   {type: "hover", id, x, y, w, h}      the pointer rests on a term
//   {type: "unhover"}
//   {type: "rendered", outline, ms, labels, macros}

import "katex/dist/katex.min.css";
import "./preview.css";

import { Renderer, type BibItem } from "./render";

interface Lexicon {
  folded: Record<string, string>;
  exact: Record<string, string>;
}
interface Badge {
  line: number;
  cls: string;
  id: string;
  title: string;
}

declare global {
  interface Window {
    kurt: unknown;
    webkit?: { messageHandlers?: { kurt?: { postMessage(m: unknown): void } } };
  }
}

const post = (m: unknown) => window.webkit?.messageHandlers?.kurt?.postMessage(m);

const paper = document.getElementById("paper")!;
const renderer = new Renderer();
let shown: string[] = [];
let base = "";
let badgeList: Badge[] = [];
let lexicon: Lexicon | null = null;

function render(text: string, bib: BibItem[], dir: string): void {
  const t0 = performance.now();
  base = dir;
  const result = renderer.render(text, bib);
  const blocks = result.blocks;
  const kids = paper.children;
  for (let i = 0; i < blocks.length; i++) {
    const b = blocks[i];
    const cur = kids[i] as HTMLElement | undefined;
    if (cur && shown[i] === b.html) {
      if (cur.dataset.l !== String(b.line)) ((cur.dataset.l = String(b.line)), (cur.dataset.e = String(b.end)));
      continue;
    }
    const wrap = document.createElement("div");
    wrap.className = "blk";
    wrap.dataset.l = String(b.line);
    wrap.dataset.e = String(b.end);
    wrap.innerHTML = b.html;
    for (const img of wrap.querySelectorAll<HTMLImageElement>("img[data-src]")) {
      img.src = `kurt-file:///${encodeURI((base ? base + "/" : "") + img.dataset.src)}`;
    }
    if (cur) cur.replaceWith(wrap);
    else paper.append(wrap);
    shown[i] = b.html;
  }
  while (paper.children.length > blocks.length) paper.lastElementChild!.remove();
  shown.length = blocks.length;
  paintBadges();
  post({
    type: "rendered",
    ms: performance.now() - t0,
    outline: result.outline,
    labels: [...result.labels].map(([name, l]) => ({ name, text: l.text, line: l.line })),
    macros: Object.keys(result.macros),
  });
}

function paintBadges(): void {
  paper.querySelectorAll(".stmt-badge").forEach((b) => b.remove());
  const byLine = new Map(badgeList.map((b) => [b.line, b]));
  for (const node of paper.querySelectorAll<HTMLElement>(".thm[data-stmt]")) {
    const b = byLine.get(Number(node.dataset.stmt));
    if (!b) continue;
    const btn = document.createElement("button");
    btn.className = `stmt-badge ${b.cls}`;
    btn.title = b.title;
    btn.textContent = b.cls === "ok" ? "✓" : b.cls === "bad" ? "✗" : "?";
    btn.addEventListener("click", (e) => (e.stopPropagation(), post({ type: "statement", id: b.id })));
    node.append(btn);
  }
}

// --- where the cursor is

let flashTimer = 0;
function blockAt(line: number): HTMLElement | null {
  let best: HTMLElement | null = null;
  for (const b of paper.children as HTMLCollectionOf<HTMLElement>) {
    if (Number(b.dataset.l) <= line) best = b;
    else break;
  }
  if (!best) return null;
  let inner = best;
  for (const n of best.querySelectorAll<HTMLElement>("[data-l]")) if (Number(n.dataset.l) <= line && Number(n.dataset.e) >= line) inner = n;
  return inner;
}

function sync(line: number, force: boolean): void {
  const b = blockAt(line);
  if (!b) return;
  paper.querySelector(".here")?.classList.remove("here");
  b.classList.add("here");
  clearTimeout(flashTimer);
  flashTimer = window.setTimeout(() => b.classList.remove("here"), 1400);
  const r = b.getBoundingClientRect();
  const h = window.innerHeight;
  if (force || r.top < 40 || r.bottom > h - 40) window.scrollTo({ top: window.scrollY + r.top - h * 0.3, behavior: "smooth" });
}

paper.addEventListener("dblclick", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLElement>("[data-l]");
  if (!b) return;
  post({ type: "goto", line: Number(b.dataset.l) });
  getSelection()?.removeAllRanges();
});

paper.addEventListener("click", (e) => {
  const target = e.target as HTMLElement;
  const ref = target.closest<HTMLElement>("a.ref");
  if (ref?.dataset.line) return post({ type: "ref", line: Number(ref.dataset.line) });
  const cite = target.closest<HTMLElement>("a.cite");
  if (cite?.dataset.cite) return post({ type: "cite", key: cite.dataset.cite });
  if (under && lastId) post({ type: "concept", id: lastId });
});

// --- terms Kurt knows, under the pointer

let timer = 0;
let under: HTMLElement | null = null;
let lastKey = "";
let lastId = "";

function clearHover(): void {
  if (under) {
    under.remove();
    under = null;
    post({ type: "unhover" });
  }
  lastKey = "";
  lastId = "";
}

function look(x: number, y: number): void {
  if (!lexicon) return;
  const pos = (document as any).caretRangeFromPoint?.(x, y) as Range | null;
  const node = pos?.startContainer ?? null;
  const offset = pos?.startOffset ?? 0;
  if (!node || node.nodeType !== 3 || !paper.contains(node) || node.parentElement?.closest(".katex, pre, code, a.cite, a.ref, .thm-head")) return clearHover();
  const text = node.textContent ?? "";
  const words: [number, number][] = [];
  const re = /[\p{L}\p{N}][\p{L}\p{N}'’-]*/gu;
  for (let m = re.exec(text); m; m = re.exec(text)) words.push([m.index, m.index + m[0].length]);
  const at = words.findIndex(([a, b]) => offset >= a && offset <= b);
  if (at < 0) return clearHover();
  let best: [number, number, string] | null = null;
  for (let i = Math.max(0, at - 5); i <= at; i++) {
    for (let j = Math.min(words.length - 1, i + 5); j >= at; j--) {
      const phrase = text.slice(words[i][0], words[j][1]).replace(/[‐-—]/g, "-").replace(/’/g, "'").replace(/\s+/g, " ");
      const id = lexicon.exact[phrase] ?? lexicon.folded[phrase.toLowerCase()];
      if (id && (!best || words[j][1] - words[i][0] > best[1] - best[0])) best = [words[i][0], words[j][1], id];
    }
  }
  if (!best) return clearHover();
  const key = `${best[2]}@${best[0]}@${text.length}`;
  if (key === lastKey) return;
  clearHover();
  lastKey = key;
  lastId = best[2];
  const range = document.createRange();
  range.setStart(node, best[0]);
  range.setEnd(node, best[1]);
  const r = range.getBoundingClientRect();
  if (!r.width) return;
  under = document.createElement("div");
  under.className = "concept-under";
  Object.assign(under.style, { left: `${r.left + window.scrollX}px`, top: `${r.bottom - 1 + window.scrollY}px`, width: `${r.width}px` });
  document.body.append(under);
  post({ type: "hover", id: best[2], x: r.left, y: r.top, w: r.width, h: r.height });
}

paper.addEventListener("mousemove", (e) => {
  clearTimeout(timer);
  if (e.buttons) return;
  timer = window.setTimeout(() => look(e.clientX, e.clientY), 380);
});
paper.addEventListener("mouseleave", () => {
  clearTimeout(timer);
  timer = window.setTimeout(clearHover, 220);
});
window.addEventListener("scroll", () => clearHover(), { passive: true });

window.kurt = {
  render,
  sync,
  badges(list: Badge[]) {
    badgeList = list;
    paintBadges();
  },
  lexicon(lex: Lexicon) {
    lexicon = lex;
  },
};
post({ type: "ready" });
