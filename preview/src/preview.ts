// The typeset page beside a LaTeX source in Kurt for macOS.
//
// The application owns everything else; this page only draws the document
// and reports what is done to it. Calls come in through `window.kurt`,
// events go out through the `kurt` message handler:
//
//   render(text, bib, base)   typeset the source; `base` resolves images
//   sync(line, force)         show where the cursor is
//   turn(line, part)          go back, at once, to what was read
//   badges(list)              verdicts beside statements: {line, cls, id, title}
//   lexicon(lex)              the concepts to recognise under the pointer
//
//   {type: "goto", line}                 double-click on a block
//   {type: "ref", line}                  a click on a cross-reference
//   {type: "cite", key}                  a click on a citation
//   {type: "file", file, page, text}     a click on a link to a file beside it
//   {type: "statement", id}              a click on a verdict
//   {type: "concept", id}                a click on a recognised term
//   {type: "hover", id, x, y, w, h}      the pointer rests on a term
//   {type: "unhover"}
//   {type: "read", line, part}           what is read now: the block of a line,
//                                        and how far down it; line 0 at the top
//   {type: "rendered", outline, ms, labels, macros}

import "katex/dist/katex.min.css";
import "./preview.css";

import { Renderer, type BibItem, type Block } from "./render";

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

/** The lines of the source that a block and its parts come from. */
const LINES = / data-(?:l|e|line|stmt)="(\d+)"/g;

function element(b: Block): HTMLElement {
  const wrap = document.createElement("div");
  wrap.className = "blk";
  wrap.innerHTML = b.html;
  for (const img of wrap.querySelectorAll<HTMLImageElement>("img[data-src]")) {
    img.src = `kurt-file:///${encodeURI((base ? base + "/" : "") + img.dataset.src)}`;
  }
  return wrap;
}

/** Makes `e` show `html`, if that differs from `was` in its lines only. */
function shifted(e: HTMLElement, was: string, html: string): boolean {
  if (was.replace(LINES, "") !== html.replace(LINES, "")) return false;
  const lines = [...html.matchAll(LINES)].map((m) => m[1]);
  const marks = [...e.querySelectorAll("[data-l], [data-line], [data-stmt]")]
    .flatMap((n) => [...n.attributes])
    .filter((a) => /^data-(l|e|line|stmt)$/.test(a.name));
  if (marks.length !== lines.length) return false;
  marks.forEach((a, i) => (a.value = lines[i]));
  return true;
}

/** Puts `b` where `e` is. A statement keeps its verdict while it is edited. */
function replace(e: HTMLElement, b: Block): HTMLElement {
  const other = element(b);
  const [from, to] = [e, other].map((x) => x.querySelectorAll(".thm[data-stmt]"));
  if (from.length === to.length) from.forEach((n, i) => to[i].append(...n.querySelectorAll(":scope > .stmt-badge")));
  e.replaceWith(other);
  return other;
}

function render(text: string, bib: BibItem[], dir: string): void {
  const t0 = performance.now();
  if (base !== dir) shown = [];
  base = dir;
  const result = renderer.render(text, bib);
  const blocks = result.blocks;
  while (paper.children.length > shown.length) paper.lastElementChild!.remove();
  let looked = held?.block.closest<HTMLElement>(".blk") ?? null;
  const top = looked?.getBoundingClientRect().top ?? 0;
  // Blocks come and go where the first difference is, and the others are
  // compared one by one: a new paragraph costs one block, wherever it is.
  let head = 0;
  while (head < Math.min(shown.length, blocks.length) && shown[head] === blocks[head].html) head++;
  for (let n = shown.length - blocks.length; n > 0; n--) {
    const gone = paper.children[head] as HTMLElement;
    if (looked === gone) looked = (gone.nextElementSibling ?? gone.previousElementSibling) as HTMLElement | null;
    gone.remove();
  }
  const fresh = blocks.slice(head, head + Math.max(0, blocks.length - shown.length));
  const next = paper.children[head] ?? null;
  for (const b of fresh) paper.insertBefore(element(b), next);
  shown.splice(head, Math.max(0, shown.length - blocks.length), ...fresh.map((b) => b.html));
  blocks.forEach((b, i) => {
    let e = paper.children[i] as HTMLElement;
    if (shown[i] !== b.html && !shifted(e, shown[i], b.html)) {
      const other = replace(e, b);
      if (looked === e) looked = other;
      e = other;
    }
    shown[i] = b.html;
    if (e.dataset.l !== String(b.line)) e.dataset.l = String(b.line);
    if (e.dataset.e !== String(b.end)) e.dataset.e = String(b.end);
  });
  if (looked && held) {
    if (!held.block.isConnected) held = { block: looked, part: 0, y: top };
    const by = looked.getBoundingClientRect().top - top;
    if (Math.abs(by) >= 1) underway() ? keep() : jump(by);
  }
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

// --- keeping the place
//
// WebKit lets the page slide when something above the window changes its
// height: a paragraph is added, or the pane gets narrower and the lines break
// anew. Here what is looked at stays where it is.

/** The point `part` of the way down `block` is `y` pixels down the window, or
 *  where it is read: two fifths down, however high the window gets. */
interface Place {
  block: HTMLElement;
  part: number;
  y: number | null;
}
let held: Place | null = null;
/** Until when the page is on its way to what is held. */
let arrival = 0;
/** Where the page was put last by this code. */
let put = -1;

const underway = () => performance.now() < arrival;
const eyes = () => window.innerHeight * 0.4;

/** What is `y` pixels down the window. */
function at(y: number): Place | null {
  const kids = paper.children;
  if (!kids.length) return null;
  let [from, to] = [0, kids.length - 1];
  while (from < to) {
    const mid = (from + to + 1) >> 1;
    if (kids[mid].getBoundingClientRect().top <= y) from = mid;
    else to = mid - 1;
  }
  const block = kids[from] as HTMLElement;
  const r = block.getBoundingClientRect();
  return { block, part: r.height ? (y - r.top) / r.height : 0, y };
}

function jump(by: number): void {
  window.scrollTo({ top: window.scrollY + by, behavior: "instant" });
  put = window.scrollY;
}

function keep(): void {
  if (!held?.block.isConnected) return;
  const r = held.block.getBoundingClientRect();
  jump(r.top + held.part * r.height - Math.min(held.y ?? eyes(), window.innerHeight - 40));
}

window.addEventListener("resize", keep);
// Fonts and pictures come late and change the height of what is above. WebKit
// does not say that fonts were loaded, but the page gets another height then.
new ResizeObserver(keep).observe(paper);
window.addEventListener("wheel", () => (arrival = 0), { passive: true });
window.addEventListener("pointerdown", (e) => ((arrival = 0), (held = at(e.clientY))));
window.addEventListener(
  "scroll",
  () => {
    clearHover();
    tell();
    if (underway() || Math.abs(window.scrollY - put) < 1) return;
    // Whoever is at the top of the page stays there.
    held = window.scrollY <= 0 ? null : at(eyes());
  },
  { passive: true },
);

let telling = 0;
/** Says what is read, once the page stands still. */
function tell(): void {
  clearTimeout(telling);
  telling = window.setTimeout(() => {
    const place = at(eyes());
    if (place) post({ type: "read", line: window.scrollY > 0 ? Number(place.block.dataset.l) : 0, part: place.part });
  }, 200);
}

function turn(line: number, part: number): void {
  const block = outer(line);
  if (!block) return;
  arrival = 0;
  held = { block, part, y: null };
  keep();
}

// --- where the cursor is

let flashTimer = 0;
/** The last block that starts on `line` or before it. */
function outer(line: number): HTMLElement | null {
  let best: HTMLElement | null = null;
  for (const b of paper.children as HTMLCollectionOf<HTMLElement>) {
    if (Number(b.dataset.l) <= line) best = b;
    else break;
  }
  return best;
}

/** The smallest part of the page that `line` is in. */
function blockAt(line: number): HTMLElement | null {
  const best = outer(line);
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
  held = { block: b, part: 0, y: r.top };
  if (!force && r.top >= 40 && r.bottom <= h - 40) return;
  held.y = h * 0.3;
  arrival = performance.now() + 900;
  // Of a long way, only the end is shown.
  const way = r.top - held.y;
  const top = window.scrollY + way;
  if (Math.abs(way) > 2 * h) window.scrollTo({ top: top - Math.sign(way) * h * 0.7, behavior: "instant" });
  window.scrollTo({ top, behavior: "smooth" });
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
  const file = target.closest<HTMLElement>("a.file");
  if (file?.dataset.file) {
    const text = file.textContent!.replace(/\s+/g, " ").trim();
    return post({ type: "file", file: file.dataset.file, page: Number(file.dataset.page) || null, text });
  }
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
  if (!node || node.nodeType !== 3 || !paper.contains(node) || node.parentElement?.closest(".katex, pre, code, a.cite, a.ref, a.file, .thm-head")) return clearHover();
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

window.kurt = {
  render,
  sync,
  turn,
  badges(list: Badge[]) {
    badgeList = list;
    paintBadges();
  },
  lexicon(lex: Lexicon) {
    lexicon = lex;
  },
};
post({ type: "ready" });
