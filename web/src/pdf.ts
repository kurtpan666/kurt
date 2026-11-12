// A PDF reader: pages are rendered only while they are near the viewport,
// text is selectable, internal links can be peeked at, and callers can find
// passages and place marks beside them.

import * as pdfjs from "pdfjs-dist";
import { h } from "./ui";

pdfjs.GlobalWorkerOptions.workerSrc = "/pdfjs/pdf.worker.min.mjs";

type Doc = pdfjs.PDFDocumentProxy;

interface PageView {
  el: HTMLElement;
  canvas: HTMLCanvasElement | null;
  text: HTMLElement;
  marks: HTMLElement;
  w: number;
  h: number;
  rendered: number;
  task: { cancel(): void } | null;
  textLayer: pdfjs.TextLayer | null;
  textReady: Promise<void> | null;
}

export interface Found {
  page: number;
  /** Fraction of the page height. */
  y: number;
  rects: DOMRect[];
}

export class PdfView {
  root: HTMLElement;
  private pagesEl: HTMLElement;
  private doc: Doc | null = null;
  private pages: PageView[] = [];
  private scale = 1;
  private fit = true;
  private observer: IntersectionObserver;
  private visible = new Set<number>();
  private pageText = new Map<number, string>();
  private peekEl: HTMLElement | null = null;
  private peekTimer = 0;
  onSelect: ((text: string, rect: DOMRect | null) => void) | null = null;
  onClick: ((page: number, x: number, y: number, e: MouseEvent) => void) | null = null;
  onReady: (() => void) | null = null;

  constructor() {
    this.pagesEl = h("div.pdf-pages");
    this.root = h("div.pdf", this.pagesEl);
    this.observer = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          const n = Number((e.target as HTMLElement).dataset.page);
          if (e.isIntersecting) {
            this.visible.add(n);
            void this.renderPage(n);
          } else {
            this.visible.delete(n);
            this.release(n);
          }
        }
      },
      { root: this.root, rootMargin: "900px 0px" },
    );
    new ResizeObserver(() => this.fit && this.doc && this.layout()).observe(this.root);
    this.root.addEventListener(
      "wheel",
      (e) => {
        if (!(e.ctrlKey || e.metaKey)) return;
        e.preventDefault();
        this.zoom(Math.exp(-e.deltaY * 0.0025));
      },
      { passive: false },
    );
    document.addEventListener("selectionchange", this.selection);
    this.pagesEl.addEventListener("click", (e) => {
      const page = (e.target as HTMLElement).closest<HTMLElement>(".pdf-page");
      if (!page || !this.onClick) return;
      const r = page.getBoundingClientRect();
      this.onClick(Number(page.dataset.page), (e.clientX - r.left) / this.scale, (e.clientY - r.top) / this.scale, e);
    });
  }

  private selection = () => {
    const s = document.getSelection();
    if (!s || s.isCollapsed || !this.root.contains(s.anchorNode)) return this.onSelect?.("", null);
    const text = s.toString().replace(/\s+/g, " ").trim();
    this.onSelect?.(text, text ? s.getRangeAt(0).getBoundingClientRect() : null);
  };

  async load(url: string): Promise<void> {
    void this.doc?.loadingTask.destroy();
    this.pagesEl.replaceChildren();
    this.pages = [];
    this.pageText.clear();
    const task = pdfjs.getDocument({ url, cMapUrl: "/pdfjs/cmaps/", cMapPacked: true, standardFontDataUrl: "/pdfjs/standard_fonts/", wasmUrl: "/pdfjs/wasm/", iccUrl: "/pdfjs/iccs/", httpHeaders: { "x-kurt": "1" } });
    const doc = await task.promise;
    this.doc = doc;
    const first = await doc.getPage(1);
    const v = first.getViewport({ scale: 1 });
    for (let n = 1; n <= doc.numPages; n++) {
      const text = h("div.textLayer");
      const marks = h("div.pdf-marks");
      const el = h("div.pdf-page", { "data-page": n }, text, marks);
      this.pages.push({ el, canvas: null, text, marks, w: v.width, h: v.height, rendered: 0, task: null, textLayer: null, textReady: null });
      this.pagesEl.append(el);
      this.observer.observe(el);
    }
    this.layout();
    this.onReady?.();
    // Pages may differ in size; correct them as they load.
    for (let n = 2; n <= doc.numPages; n++) {
      void doc.getPage(n).then((p) => {
        const pv = p.getViewport({ scale: 1 });
        const view = this.pages[n - 1];
        if (view && (Math.abs(pv.width - view.w) > 1 || Math.abs(pv.height - view.h) > 1)) {
          view.w = pv.width;
          view.h = pv.height;
          this.size(view);
        }
      });
    }
  }

  get pageCount(): number {
    return this.doc?.numPages ?? 0;
  }

  private size(p: PageView): void {
    p.el.style.width = `${Math.floor(p.w * this.scale)}px`;
    p.el.style.height = `${Math.floor(p.h * this.scale)}px`;
    p.el.style.setProperty("--scale-factor", String(this.scale));
    p.el.style.setProperty("--total-scale-factor", String(this.scale));
  }

  private layout(): void {
    if (!this.pages.length) return;
    // Keep the place being read when the pane changes width.
    const anchor = this.root.scrollHeight ? this.root.scrollTop / this.root.scrollHeight : 0;
    queueMicrotask(() => anchor && (this.root.scrollTop = anchor * this.root.scrollHeight));
    if (this.fit) {
      const avail = this.root.clientWidth - 48;
      if (avail > 100) this.scale = Math.min(2.2, avail / this.pages[0].w);
    }
    for (const p of this.pages) {
      this.size(p);
      p.rendered = 0;
    }
    for (const n of this.visible) void this.renderPage(n);
  }

  zoom(factor: number): void {
    const before = this.scale;
    this.fit = false;
    this.scale = Math.max(0.4, Math.min(4, this.scale * factor));
    if (this.scale === before) return;
    // Keep the centre of the viewport in place.
    const mid = this.root.scrollTop + this.root.clientHeight / 2;
    this.layout();
    this.root.scrollTop = (mid * this.scale) / before - this.root.clientHeight / 2;
  }

  fitWidth(): void {
    this.fit = true;
    this.layout();
  }

  private release(n: number): void {
    const p = this.pages[n - 1];
    if (!p || !p.canvas) return;
    p.task?.cancel();
    p.task = null;
    p.canvas.width = p.canvas.height = 0;
    p.canvas.remove();
    p.canvas = null;
    p.rendered = 0;
  }

  private async renderPage(n: number): Promise<void> {
    const p = this.pages[n - 1];
    if (!p || !this.doc || p.rendered === this.scale) return;
    const scale = this.scale;
    p.rendered = scale;
    p.task?.cancel();
    const page = await this.doc.getPage(n);
    if (this.scale !== scale || !this.visible.has(n)) {
      p.rendered = 0;
      return;
    }
    const dpr = Math.min(window.devicePixelRatio || 1, 3);
    const viewport = page.getViewport({ scale: scale * dpr });
    const canvas = document.createElement("canvas");
    canvas.width = Math.floor(viewport.width);
    canvas.height = Math.floor(viewport.height);
    const task = page.render({ canvas, viewport } as never);
    p.task = task;
    try {
      await task.promise;
    } catch {
      return;
    }
    p.task = null;
    // Swap in the finished canvas so there is no blank flash on zoom.
    p.canvas?.remove();
    p.canvas = canvas;
    p.el.prepend(canvas);
    await this.ensureText(n);
    if (!p.el.querySelector(".pdf-links")) void this.links(n, page);
  }

  private ensureText(n: number): Promise<void> {
    const p = this.pages[n - 1];
    if (!p || !this.doc) return Promise.resolve();
    if (p.textLayer) {
      p.textLayer.update({ viewport: this.viewportOf(p) as never });
      return p.textReady ?? Promise.resolve();
    }
    if (!p.textReady) {
      p.textReady = (async () => {
        const page = await this.doc!.getPage(n);
        const layer = new pdfjs.TextLayer({ textContentSource: page.streamTextContent(), container: p.text, viewport: page.getViewport({ scale: this.scale }) });
        await layer.render();
        p.textLayer = layer;
      })();
    }
    return p.textReady;
  }

  private viewportOf(p: PageView): { scale: number; width: number; height: number } {
    return { scale: this.scale, width: p.w * this.scale, height: p.h * this.scale } as never;
  }

  // ------------------------------------------------------------------ links

  private async links(n: number, page: pdfjs.PDFPageProxy): Promise<void> {
    const p = this.pages[n - 1];
    const annots = await page.getAnnotations();
    const layer = h("div.pdf-links");
    for (const a of annots) {
      if (a.subtype !== "Link" || !a.rect) continue;
      const [x1, y1, x2, y2] = a.rect as number[];
      const el = h("a", {
        style: { left: `${(x1 / p.w) * 100}%`, top: `${((p.h - y2) / p.h) * 100}%`, width: `${((x2 - x1) / p.w) * 100}%`, height: `${((y2 - y1) / p.h) * 100}%` },
      });
      if (a.url) {
        el.setAttribute("href", a.url);
        el.setAttribute("target", "_blank");
        el.setAttribute("rel", "noreferrer");
      } else if (a.dest) {
        const dest = a.dest;
        el.addEventListener("click", (e) => {
          e.preventDefault();
          e.stopPropagation();
          this.hidePeek();
          void this.resolve(dest).then((d) => d && this.scrollTo(d.page, d.y));
        });
        el.addEventListener("mouseenter", () => {
          clearTimeout(this.peekTimer);
          this.peekTimer = window.setTimeout(() => void this.peek(dest, el), 260);
        });
        el.addEventListener("mouseleave", () => {
          clearTimeout(this.peekTimer);
          this.peekTimer = window.setTimeout(() => this.hidePeek(), 180);
        });
      }
      layer.append(el);
    }
    p.el.append(layer);
  }

  private async resolve(dest: unknown): Promise<{ page: number; y: number; x: number } | null> {
    if (!this.doc) return null;
    const d = typeof dest === "string" ? await this.doc.getDestination(dest) : (dest as unknown[]);
    if (!Array.isArray(d)) return null;
    let index: number;
    try {
      index = typeof d[0] === "object" ? await this.doc.getPageIndex(d[0] as never) : Number(d[0]);
    } catch {
      return null;
    }
    const p = this.pages[index];
    if (!p) return null;
    const mode = (d[1] as { name?: string })?.name;
    let top = p.h;
    let left = 0;
    if (mode === "XYZ") {
      left = (d[2] as number) ?? 0;
      top = (d[3] as number) ?? p.h;
    } else if (mode === "FitH" || mode === "FitBH") top = (d[2] as number) ?? p.h;
    return { page: index + 1, y: Math.max(0, (p.h - top) / p.h), x: left };
  }

  /** Shows the target of an internal link without leaving the page. */
  private async peek(dest: unknown, anchor: HTMLElement): Promise<void> {
    const d = await this.resolve(dest);
    if (!d || !this.doc) return;
    const page = await this.doc.getPage(d.page);
    const p = this.pages[d.page - 1];
    const width = Math.min(560, this.root.clientWidth - 40);
    const scale = (width / p.w) * 1.15;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const viewport = page.getViewport({ scale: scale * dpr });
    const canvas = document.createElement("canvas");
    canvas.width = viewport.width;
    canvas.height = viewport.height;
    await page.render({ canvas, viewport } as never).promise;
    this.hidePeek();
    const height = 190;
    const offsetY = Math.max(0, d.y * p.h * scale - 26);
    canvas.style.width = `${p.w * scale}px`;
    canvas.style.transform = `translate(${-Math.max(0, Math.min(d.x * scale - 30, p.w * scale - width))}px, ${-offsetY}px)`;
    const el = h("div.peek", { style: { width: `${width}px`, height: `${height}px` } }, canvas, h("span.peek-page", `p. ${d.page}`));
    const r = anchor.getBoundingClientRect();
    const host = this.root.getBoundingClientRect();
    const below = r.bottom + height + 16 < host.bottom;
    el.style.left = `${Math.max(host.left + 12, Math.min(r.left - 40, host.right - width - 12))}px`;
    el.style.top = `${below ? r.bottom + 8 : r.top - height - 8}px`;
    el.addEventListener("mouseenter", () => clearTimeout(this.peekTimer));
    el.addEventListener("mouseleave", () => this.hidePeek());
    document.body.append(el);
    this.peekEl = el;
  }

  private hidePeek(): void {
    this.peekEl?.remove();
    this.peekEl = null;
  }

  // ------------------------------------------------------------- navigation

  scrollTo(page: number, y = 0, smooth = true): void {
    const p = this.pages[page - 1];
    if (!p) return;
    const top = p.el.offsetTop + y * p.h * this.scale - 70;
    this.root.scrollTo({ top: Math.max(0, top), behavior: smooth ? "smooth" : "auto" });
  }

  get currentPage(): number {
    const mid = this.root.scrollTop + this.root.clientHeight / 3;
    for (let i = 0; i < this.pages.length; i++) {
      const el = this.pages[i].el;
      if (el.offsetTop + el.offsetHeight > mid) return i + 1;
    }
    return this.pages.length;
  }

  /** A transient highlight, in PDF points from the top-left of the page. */
  flash(page: number, x: number, y: number, w: number, hgt: number): void {
    const p = this.pages[page - 1];
    if (!p) return;
    const el = h("div.pdf-flash", { style: { left: `${(x / p.w) * 100}%`, top: `${(y / p.h) * 100}%`, width: `${(w / p.w) * 100}%`, height: `${(hgt / p.h) * 100}%` } });
    p.marks.append(el);
    setTimeout(() => el.remove(), 1600);
  }

  async textOf(page: number): Promise<string> {
    const hit = this.pageText.get(page);
    if (hit !== undefined) return hit;
    if (!this.doc) return "";
    const content = await (await this.doc.getPage(page)).getTextContent();
    const text = content.items.map((i) => ("str" in i ? i.str : "")).join(" ");
    this.pageText.set(page, text);
    return text;
  }

  /**
   * Finds where a passage starts on a page (by its first words) and returns
   * the vertical position as a fraction of the page.
   */
  async locate(page: number, snippet: string): Promise<number | null> {
    if (!this.doc) return null;
    const content = await (await this.doc.getPage(page)).getTextContent();
    const norm = (s: string) => s.replace(/[^\p{L}\p{N}]+/gu, "").toLowerCase();
    const want = norm(snippet).slice(0, 28);
    if (want.length < 6) return null;
    let acc = "";
    const starts: { at: number; y: number }[] = [];
    const p = this.pages[page - 1];
    for (const item of content.items) {
      if (!("str" in item)) continue;
      starts.push({ at: acc.length, y: item.transform[5] + (item.height || 0) });
      acc += norm(item.str);
    }
    const at = acc.indexOf(want);
    if (at < 0) return null;
    let y = 0;
    for (const s of starts) {
      if (s.at > at) break;
      y = s.y;
    }
    return Math.max(0, (p.h - y) / p.h);
  }

  /** The selected text as a region of its page: a box and one quad per line, in fractions of the page. */
  selectionRegion(): { page: number; rect: number[]; quads: number[][]; text: string } | null {
    const s = document.getSelection();
    if (!s || s.isCollapsed || !this.root.contains(s.anchorNode)) return null;
    const range = s.getRangeAt(0);
    const start = (range.startContainer.nodeType === 1 ? (range.startContainer as Element) : range.startContainer.parentElement)?.closest<HTMLElement>(".pdf-page");
    if (!start) return null;
    const pr = start.getBoundingClientRect();
    const f = (v: number) => Math.round(v * 1e6) / 1e6;
    // Merge the fragments of each line into one quad.
    const lines: { l: number; t: number; r: number; b: number }[] = [];
    for (const r of range.getClientRects()) {
      if (r.width < 1 || r.height < 1 || r.bottom < pr.top || r.top > pr.bottom) continue;
      const hit = lines.find((x) => Math.abs((x.t + x.b) / 2 - (r.top + r.bottom) / 2) < r.height * 0.6);
      if (hit) ((hit.l = Math.min(hit.l, r.left)), (hit.r = Math.max(hit.r, r.right)), (hit.t = Math.min(hit.t, r.top)), (hit.b = Math.max(hit.b, r.bottom)));
      else lines.push({ l: r.left, t: r.top, r: r.right, b: r.bottom });
    }
    if (!lines.length) return null;
    const nx = (v: number) => f((v - pr.left) / pr.width);
    const ny = (v: number) => f((v - pr.top) / pr.height);
    const quads = lines.map((x) => [nx(x.l), ny(x.t), nx(x.r), ny(x.t), nx(x.r), ny(x.b), nx(x.l), ny(x.b)]);
    const l = Math.min(...lines.map((x) => x.l)), t = Math.min(...lines.map((x) => x.t));
    const r = Math.max(...lines.map((x) => x.r)), b = Math.max(...lines.map((x) => x.b));
    return { page: Number(start.dataset.page), rect: [nx(l), ny(t), f((r - l) / pr.width), f((b - t) / pr.height)], quads, text: s.toString().replace(/\s+/g, " ").trim() };
  }

  /** Draws a clickable region over a passage: its quads when given, else its box. */
  region(page: number, rect: number[], quads: number[][] | undefined, cls: string, title: string, onClick: () => void): void {
    const p = this.pages[page - 1];
    if (!p) return;
    let layer = p.el.querySelector<HTMLElement>(".pdf-regions");
    if (!layer) ((layer = h("div.pdf-regions")), p.el.append(layer));
    const boxes = quads?.length ? quads.map((q) => [q[0], q[1], q[2] - q[0], q[7] - q[1]]) : [rect];
    const group = h(`div.pdf-region.${cls}`, { title });
    for (const [x, y, w, hh] of boxes) group.append(h("i", { style: { left: `${x * 100}%`, top: `${y * 100}%`, width: `${w * 100}%`, height: `${hh * 100}%` } }));
    group.addEventListener("click", (e) => (e.stopPropagation(), onClick()));
    layer.append(group);
  }

  clearRegions(): void {
    this.root.querySelectorAll(".pdf-regions").forEach((x) => x.remove());
  }

  /** Places an element in the margin of a page at a vertical fraction. */
  mark(page: number, y: number, el: HTMLElement): void {
    const p = this.pages[page - 1];
    if (!p) return;
    el.style.top = `${y * 100}%`;
    p.marks.append(el);
  }

  clearMarks(): void {
    for (const p of this.pages) p.marks.replaceChildren();
  }

  destroy(): void {
    document.removeEventListener("selectionchange", this.selection);
    this.observer.disconnect();
    this.hidePeek();
    void void this.doc?.loadingTask.destroy();
  }
}
