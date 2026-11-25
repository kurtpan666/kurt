// The atlas: every concept of the knowledge base on one map.
//
// Height carries meaning: in cryptography what is higher yields what is
// lower; among complexity classes what is higher contains what is lower.
// The layout is computed once per knowledge base and remembered, so the
// map looks the same every time and places can be learnt.

import { api, h, icon, mount, store, t, toast } from "./ui";
import { lens, proofView, showConcept, conceptLink } from "./lens";

interface N {
  id: string;
  name: string;
  kind: string;
  region: string;
  rank?: number;
  group: number;
  world?: string;
  weight: number;
  quantum?: string;
  summary: string;
  x: number;
  y: number;
  r: number;
  adj: Set<number>;
}
interface E {
  a: number;
  b: number;
  kind: string;
  gained?: boolean;
}

const KIND_COLOR: Record<string, string> = {
  primitive: "--k-prim", assumption: "--k-assm", construction: "--k-cons", protocol: "--k-cons", class: "--k-class", notion: "--k-notion",
  model: "--k-model", problem: "--k-class", question: "--k-quest", barrier: "--k-quest", technique: "--k-model", tool: "--k-tool",
};
const STRONG = new Set(["implies_bb", "implies", "subset", "notion_implies", "joint"]);
const NEGATIVE = new Set(["bb_separated", "not_subset", "notion_separated"]);
const ROW = 92;
const REGION_X: Record<string, number> = { crypto: 0, complexity: 2300, notions: -1500 };

function hash(s: string): number {
  let x = 2166136261;
  for (let i = 0; i < s.length; i++) x = Math.imul(x ^ s.charCodeAt(i), 16777619);
  return ((x >>> 0) % 100000) / 100000;
}

export class Atlas {
  el: HTMLElement;
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D;
  private nodes: N[] = [];
  private edges: E[] = [];
  private index = new Map<string, number>();
  private view = { x: 0, y: 0, k: 0.5 };
  private target: { x: number; y: number; k: number } | null = null;
  private hover = -1;
  private focus = -1;
  private second = -1;
  private path = new Set<string>();
  private status = new Map<number, string>();
  private merged = new Map<number, number>();
  private wave = new Map<number, number>();
  private waveStart = 0;
  private footprint: Set<number> | null = null;
  private hyps: string[] = store.get("hypotheses", []);
  private worlds: any[] = [];
  private bar: HTMLElement;
  private worldsEl: HTMLElement;
  private legend: HTMLElement;
  private raf = 0;
  private dirty = true;
  private css: Record<string, string> = {};
  private ready: Promise<void>;
  private drag: { x: number; y: number; vx: number; vy: number; moved: boolean } | null = null;

  /**
   * A backdrop is the map as a still picture behind something else: the
   * same layout and colours, enlarged, with no controls, no hypotheses and
   * no interaction. It stops drawing once it leaves the page.
   */
  private readonly backdrop: boolean;
  /** A backdrop's motion: an offset from home moved by dragging, its inertia, and the next ripple. */
  private home = { x: 0, y: 0 };
  private drift = { ox: 0, oy: 0, vx: 0, vy: 0, dragging: false, lx: 0, ly: 0, lastDraw: 0, nextWave: 0 };
  private readonly still = matchMedia("(prefers-reduced-motion: reduce)");

  constructor(opts: { backdrop?: boolean } = {}) {
    this.backdrop = opts.backdrop ?? false;
    if (this.backdrop) this.hyps = [];
    this.canvas = h("canvas") as HTMLCanvasElement;
    this.ctx = this.canvas.getContext("2d")!;
    this.bar = h("div.atlas-bar");
    this.worldsEl = h("div.atlas-worlds");
    this.legend = h("div.atlas-legend");
    this.el = this.backdrop
      ? h("div.atlas.atlas-backdrop", { "aria-hidden": "true" }, this.canvas)
      : h("div.atlas", this.canvas, this.bar, this.worldsEl, this.legend);
    this.ready = this.load();
    new ResizeObserver(() => this.resize()).observe(this.el);
    if (this.backdrop) this.bindDrag();
    else this.bind();
    new MutationObserver(() => {
      this.css = {};
      this.dirty = true;
    }).observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  }

  // -------------------------------------------------------------------- data

  private async load(): Promise<void> {
    const r = await api.post("/api/atlas", { hypotheses: this.hyps }).catch(async (e) => {
      if (this.backdrop) throw e;
      // A stored hypothesis may no longer parse.
      this.hyps = [];
      store.set("hypotheses", []);
      toast(e.message, "error");
      return api.post("/api/atlas", {});
    });
    const base = r.base;
    this.nodes = (base.nodes as any[]).map((n) => ({ ...n, x: 0, y: 0, r: 3.2 + Math.min(7, Math.sqrt(n.weight) * 1.15), adj: new Set<number>() }));
    this.nodes.forEach((n, i) => this.index.set(n.id, i));
    const add = (from: string, to: string, kind: string) => {
      const a = this.index.get(from);
      const b = this.index.get(to);
      if (a === undefined || b === undefined || a === b) return;
      this.edges.push({ a, b, kind });
      this.nodes[a].adj.add(b);
      this.nodes[b].adj.add(a);
    };
    for (const e of base.edges as any[]) add(e.from, e.to, e.kind);
    for (const j of base.joints as any[]) for (const i of j.inputs as string[]) add(i, j.output, "joint");
    const saved = store.get<{ digest: string; pos: [number, number][] } | null>("atlas.layout.v3", null);
    if (saved && saved.digest === base.digest && saved.pos.length === this.nodes.length) {
      saved.pos.forEach(([x, y], i) => ((this.nodes[i].x = x), (this.nodes[i].y = y)));
    } else {
      this.layout();
      store.set("atlas.layout.v3", { digest: base.digest, pos: this.nodes.map((n) => [Math.round(n.x), Math.round(n.y)]) });
    }
    this.apply(r.state, false);
    if (!this.backdrop) {
      this.paintBar();
      this.paintLegend();
    }
    this.fitAll(false);
  }

  /** A force layout in which ranked nodes keep to their row. */
  private layout(): void {
    const ns = this.nodes;
    const maxRank: Record<string, number> = {};
    for (const n of ns) if (n.rank !== undefined) maxRank[n.region] = Math.max(maxRank[n.region] ?? 0, n.rank);
    const ty = (n: N) => (n.rank === undefined ? null : ((maxRank[n.region] ?? 0) / 2 - n.rank) * ROW);
    for (const n of ns) {
      n.x = (REGION_X[n.region] ?? 0) + (hash(n.id) - 0.5) * 1500;
      n.y = ty(n) ?? (hash(n.id + "y") - 0.5) * 700;
    }
    // Satellites start next to what they are attached to.
    for (let pass = 0; pass < 3; pass++) {
      for (const n of ns) {
        if (n.rank !== undefined || !n.adj.size) continue;
        let sx = 0;
        let sy = 0;
        for (const j of n.adj) {
          sx += ns[j].x;
          sy += ns[j].y;
        }
        n.x = sx / n.adj.size + (hash(n.id) - 0.5) * 160;
        n.y = sy / n.adj.size + (hash(n.id + "y") - 0.5) * 120;
      }
    }
    const strong = this.edges.filter((e) => !NEGATIVE.has(e.kind) && e.kind !== "pq_alternative" && e.kind !== "formalized");
    for (let it = 0; it < 420; it++) {
      const alpha = 1 - it / 420;
      for (let i = 0; i < ns.length; i++) {
        const a = ns[i];
        for (let j = i + 1; j < ns.length; j++) {
          const b = ns[j];
          if (a.region !== b.region) continue;
          let dx = b.x - a.x;
          const dy = b.y - a.y;
          if (Math.abs(dy) > 150 || Math.abs(dx) > 520) continue;
          if (dx === 0) dx = 0.5;
          const d2 = dx * dx + dy * dy * 6 + 60;
          // Equivalent nodes cluster; others keep a label's width apart.
          const f = ((a.group === b.group ? 15000 : 30000) / d2) * alpha;
          const ux = dx / Math.sqrt(d2);
          a.x -= ux * f;
          b.x += ux * f;
          if (a.rank === undefined) a.y -= (dy / Math.sqrt(d2)) * f * 0.6;
          if (b.rank === undefined) b.y += (dy / Math.sqrt(d2)) * f * 0.6;
        }
      }
      for (const e of strong) {
        const a = ns[e.a];
        const b = ns[e.b];
        const k = (a.group === b.group ? 0.03 : 0.014) * alpha;
        const dx = (b.x - a.x) * k;
        a.x += dx;
        b.x -= dx;
        const dy = (b.y - a.y) * k;
        if (a.rank === undefined) a.y += dy * 2;
        if (b.rank === undefined) b.y -= dy * 2;
      }
      for (const n of ns) {
        const y = ty(n);
        if (y !== null) n.y += (y - n.y) * 0.3;
        n.x += ((REGION_X[n.region] ?? 0) - n.x) * 0.0035 * alpha;
      }
    }
  }

  private apply(state: any, animate: boolean): void {
    const before = new Map(this.status);
    this.status.clear();
    for (const [id, st] of Object.entries(state.status as Record<string, string>)) {
      const i = this.index.get(id);
      if (i !== undefined) this.status.set(i, st);
    }
    this.merged.clear();
    for (const [id, rep] of Object.entries(state.merged as Record<string, string>)) {
      const i = this.index.get(id);
      const j = this.index.get(rep);
      if (i !== undefined && j !== undefined) this.merged.set(i, j);
    }
    this.edges = this.edges.filter((e) => !e.gained);
    for (const g of state.gained as any[]) {
      const a = this.index.get(g.from);
      const b = this.index.get(g.to);
      if (a !== undefined && b !== undefined) this.edges.push({ a, b, kind: g.kind, gained: true });
    }
    this.worlds = state.worlds;
    this.paintWorlds(state);
    if (animate) {
      // What changed lights up in order of distance from the assumptions.
      const seeds = this.hyps.flatMap((x) => [...x.matchAll(/[a-z_][a-z0-9_]*/g)].map((m) => this.index.get(m[0])).filter((v): v is number => v !== undefined));
      const dist = new Map<number, number>();
      const queue = [...seeds];
      seeds.forEach((s) => dist.set(s, 0));
      while (queue.length) {
        const v = queue.shift()!;
        for (const w of this.nodes[v].adj) if (!dist.has(w)) (dist.set(w, dist.get(v)! + 1), queue.push(w));
      }
      this.wave.clear();
      for (const [i, st] of this.status) if (before.get(i) !== st) this.wave.set(i, dist.get(i) ?? 4);
      this.waveStart = performance.now();
    }
    this.dirty = true;
  }

  private async refresh(): Promise<void> {
    store.set("hypotheses", this.hyps);
    try {
      this.apply(await api.post("/api/atlas/state", { hypotheses: this.hyps }), true);
    } catch (e: any) {
      toast(e.message, "error");
      this.hyps.pop();
    }
    this.paintBar();
  }

  // --------------------------------------------------------------- overlays

  private paintBar(): void {
    const input = h("input", { placeholder: this.hyps.length ? "" : "Assume… holds(io), subset(np, p)", spellcheck: false }) as HTMLInputElement;
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && input.value.trim()) {
        this.hyps.push(...input.value.split(/[;]|,(?![^()]*\))/).map((x) => x.trim()).filter(Boolean));
        void this.refresh();
      }
      e.stopPropagation();
    });
    mount(
      this.bar,
      this.hyps.length > 0 && h("span.label", t("Assuming")),
      this.hyps.map((x, i) => h("span.chip.hyp", x, h("button", { onclick: () => (this.hyps.splice(i, 1), void this.refresh()) }, "×"))),
      input,
      this.footprint && h("span.chip.fp", "Paper footprint", h("button", { onclick: () => ((this.footprint = null), (this.dirty = true), this.paintBar()) }, "×")),
    );
  }

  private paintWorlds(state: any): void {
    const plain = !this.hyps.length;
    const contradictions = (state.contradictions as any[]) ?? [];
    mount(
      this.worldsEl,
      !plain && (this.worlds as any[]).map((w) =>
        h(`button.world${w.excluded ? ".out" : w.at_least ? ".in" : ""}`, {
          title: w.summary,
          onclick: () => (w.excluded || w.at_least) && lens.show(w.name, h("div", h("p.serif", w.summary), h("h5", w.excluded ? "Excluded by the assumptions" : "At least this world"), proofView(w.excluded ?? w.at_least))),
        }, w.name),
      ),
      contradictions.length > 0 && h("button.world.conflict", { onclick: () => lens.show("Contradiction", h("div", h("p", "The assumptions contradict the knowledge base."), ...contradictions.slice(0, 3).map((c) => proofView(c)))) }, "contradiction"),
    );
  }

  private paintLegend(): void {
    const item = (cls: string, label: string) => h("span", h(`i.${cls}`), label);
    mount(this.legend, item("l-bb", "yields"), item("l-sep", "separated"), item("l-sat", "relates"), h("span.hint", "click a concept · shift-click another to relate them"));
  }

  // ------------------------------------------------------------- interaction

  private bind(): void {
    const c = this.canvas;
    c.addEventListener("wheel", (e) => {
      e.preventDefault();
      const r = c.getBoundingClientRect();
      const mx = e.clientX - r.left;
      const my = e.clientY - r.top;
      const k = Math.max(0.12, Math.min(4.5, this.view.k * Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0016))));
      this.view.x = mx - ((mx - this.view.x) * k) / this.view.k;
      this.view.y = my - ((my - this.view.y) * k) / this.view.k;
      this.view.k = k;
      this.target = null;
      this.dirty = true;
    }, { passive: false });
    c.addEventListener("pointerdown", (e) => {
      c.setPointerCapture(e.pointerId);
      this.drag = { x: e.clientX, y: e.clientY, vx: 0, vy: 0, moved: false };
      this.target = null;
    });
    c.addEventListener("pointermove", (e) => {
      if (this.drag) {
        const dx = e.clientX - this.drag.x;
        const dy = e.clientY - this.drag.y;
        if (Math.abs(dx) + Math.abs(dy) > 3) this.drag.moved = true;
        this.view.x += dx;
        this.view.y += dy;
        this.drag = { ...this.drag, x: e.clientX, y: e.clientY, vx: dx, vy: dy };
        this.dirty = true;
        return;
      }
      const hit = this.pick(e);
      if (hit !== this.hover) {
        this.hover = hit;
        c.style.cursor = hit >= 0 ? "pointer" : "grab";
        this.dirty = true;
      }
    });
    c.addEventListener("pointerup", (e) => {
      const d = this.drag;
      this.drag = null;
      if (d?.moved) {
        // A flick keeps gliding.
        let { vx, vy } = d;
        const glide = () => {
          if (this.drag || Math.abs(vx) + Math.abs(vy) < 0.4) return;
          this.view.x += vx;
          this.view.y += vy;
          vx *= 0.92;
          vy *= 0.92;
          this.dirty = true;
          requestAnimationFrame(glide);
        };
        glide();
        return;
      }
      const hit = this.pick(e);
      if (hit < 0) return this.select(-1);
      if (e.shiftKey && this.focus >= 0 && hit !== this.focus) void this.relate(this.focus, hit);
      else this.select(hit);
    });
    c.addEventListener("dblclick", (e) => {
      const hit = this.pick(e);
      if (hit >= 0) this.flyTo(this.nodes[hit].x, this.nodes[hit].y, Math.max(1.5, this.view.k));
    });
    c.addEventListener("pointerleave", () => {
      if (this.hover >= 0) ((this.hover = -1), (this.dirty = true));
    });
  }

  private pos(i: number): { x: number; y: number } {
    const m = this.merged.get(i);
    return m === undefined ? this.nodes[i] : this.nodes[m];
  }

  private pick(e: MouseEvent): number {
    const r = this.canvas.getBoundingClientRect();
    const x = (e.clientX - r.left - this.view.x) / this.view.k;
    const y = (e.clientY - r.top - this.view.y) / this.view.k;
    let best = -1;
    let bd = Infinity;
    for (let i = 0; i < this.nodes.length; i++) {
      const n = this.nodes[i];
      const p = this.pos(i);
      const d = Math.hypot(p.x - x, p.y - y);
      const reach = Math.max(n.r + 4, 11 / this.view.k);
      if (d < reach && d < bd) ((best = i), (bd = d));
    }
    return best;
  }

  private select(i: number): void {
    this.focus = i;
    this.second = -1;
    this.path.clear();
    this.dirty = true;
    if (i >= 0) void showConcept(this.nodes[i].id).then(() => this.addFrontier(i));
  }

  private addFrontier(i: number): void {
    const n = this.nodes[i];
    if (n.kind !== "primitive" && n.kind !== "assumption") return;
    const body = lens.el.querySelector(".concept .actions");
    body?.append(
      h("button.pill", {
        onclick: async () => {
          const r = await api.post("/api/atlas/frontier", { concepts: [n.id], limit: 10 });
          const list = (r.open as any[]).map((q) => h("li", { onclick: () => this.focusOn(q.to) }, q.text));
          lens.show(t("Open questions"), h("div", h("p.muted", `What the knowledge base cannot decide about ${n.name}. These are leads: the literature may know more.`), h("ul.facts.clickable", list.length ? list : h("li", "Nothing undecided is recorded."))), true);
        },
      }, icon("ask", 14), t("Open questions")),
    );
  }

  /** What is known between two concepts, drawn on the map. */
  private async relate(a: number, b: number): Promise<void> {
    this.second = b;
    this.dirty = true;
    const A = this.nodes[a];
    const B = this.nodes[b];
    try {
      const r = await api.post("/api/atlas/relation", { from: A.id, to: B.id, hypotheses: this.hyps });
      this.path.clear();
      const first = (r.known as any[])[0];
      for (const [x, y] of (first?.via ?? []) as [string, string, string][]) (this.path.add(`${x}>${y}`), this.path.add(`${y}>${x}`));
      this.dirty = true;
      const known = (r.known as any[]).map((k) =>
        h("section.known", { onmouseenter: () => this.showPath(k.via) }, h("p.fact", k.text), proofView(k.proof)),
      );
      lens.show(`${A.name} · ${B.name}`, h("div.relation", known, (r.open as any[]).map((o) => h("p.open-note", h("span.badge.open", t("open")), o.text)), !known.length && !(r.open as any[]).length && h("p.muted", "The knowledge base relates these two concepts in no way.")));
      this.fit([a, b, ...this.pathNodes()]);
    } catch (e: any) {
      toast(e.message, "error");
    }
  }

  private showPath(via: [string, string, string][]): void {
    this.path.clear();
    for (const [x, y] of via) (this.path.add(`${x}>${y}`), this.path.add(`${y}>${x}`));
    this.dirty = true;
  }

  private pathNodes(): number[] {
    const out: number[] = [];
    for (const p of this.path) {
      const i = this.index.get(p.split(">")[0]);
      if (i !== undefined) out.push(i);
    }
    return out;
  }

  /** Brings a concept to the centre and opens its card. */
  async focusOn(id: string): Promise<void> {
    await this.ready;
    const i = this.index.get(id);
    if (i === undefined) return void showConcept(id);
    const p = this.pos(i);
    this.flyTo(p.x, p.y, Math.max(this.view.k, 1.25));
    this.select(i);
  }

  async setFootprint(ids: string[]): Promise<void> {
    await this.ready;
    const set = new Set(ids.map((x) => this.index.get(x)).filter((v): v is number => v !== undefined));
    this.footprint = set.size ? set : null;
    this.paintBar();
    if (set.size) this.fit([...set]);
    this.dirty = true;
  }

  private flyTo(x: number, y: number, k: number): void {
    const w = this.canvas.clientWidth;
    const hgt = this.canvas.clientHeight;
    this.target = { k, x: w / 2 - x * k - (lens.open ? 190 : 0), y: hgt / 2 - y * k };
    this.dirty = true;
  }

  private fit(ids: number[]): void {
    if (!ids.length) return;
    let x0 = Infinity, x1 = -Infinity, y0 = Infinity, y1 = -Infinity;
    for (const i of ids) {
      const p = this.pos(i);
      x0 = Math.min(x0, p.x);
      x1 = Math.max(x1, p.x);
      y0 = Math.min(y0, p.y);
      y1 = Math.max(y1, p.y);
    }
    const w = this.canvas.clientWidth - (lens.open ? 420 : 0);
    const hgt = this.canvas.clientHeight;
    const k = Math.max(0.2, Math.min(1.7, Math.min(w / (x1 - x0 + 420), hgt / (y1 - y0 + 320))));
    this.target = { k, x: w / 2 - ((x0 + x1) / 2) * k, y: hgt / 2 - ((y0 + y1) / 2) * k };
    this.dirty = true;
  }

  private fitAll(animate: boolean): void {
    const ids = this.nodes.map((_, i) => i).filter((i) => this.nodes[i].region === "crypto");
    this.fit(ids);
    if (this.backdrop && this.target) {
      // Enlarged about the middle of the screen: a part of the map, not all of it.
      const zoom = 2.4;
      const cx = this.canvas.clientWidth / 2;
      const cy = this.canvas.clientHeight * 0.42;
      const g = this.target;
      this.target = { k: g.k * zoom, x: cx - (cx - g.x) * zoom, y: cy - (cy - g.y) * zoom };
      this.home = { x: this.target.x, y: this.target.y };
    }
    if (!animate && this.target) ((this.view = this.target), (this.target = null));
  }

  // ----------------------------------------------------------------- drawing

  private resize(): void {
    const dpr = window.devicePixelRatio || 1;
    const w = this.el.clientWidth;
    const hgt = this.el.clientHeight;
    if (!w || !hgt) return;
    const first = this.canvas.width === 0 || this.canvas.clientWidth === 0;
    this.canvas.width = Math.floor(w * dpr);
    this.canvas.height = Math.floor(hgt * dpr);
    this.canvas.style.width = `${w}px`;
    this.canvas.style.height = `${hgt}px`;
    this.dirty = true;
    if (first && this.nodes.length) this.fitAll(false);
  }

  private color(name: string): string {
    return (this.css[name] ??= getComputedStyle(document.documentElement).getPropertyValue(name).trim() || "#888");
  }

  start(): void {
    cancelAnimationFrame(this.raf);
    this.resize();
    if (this.nodes.length && this.canvas.clientWidth) this.fitAll(false);
    const tick = (now: number) => {
      if (this.backdrop && !this.el.isConnected) return;
      this.raf = requestAnimationFrame(tick);
      if (this.backdrop) return this.backdropFrame(now);
      if (this.target) {
        const v = this.view;
        const g = this.target;
        v.x += (g.x - v.x) * 0.16;
        v.y += (g.y - v.y) * 0.16;
        v.k += (g.k - v.k) * 0.16;
        if (Math.abs(g.x - v.x) + Math.abs(g.y - v.y) < 0.5 && Math.abs(g.k - v.k) < 0.002) ((this.view = { ...g }), (this.target = null));
        this.dirty = true;
      }
      const animating = this.path.size > 0 || (this.wave.size > 0 && now - this.waveStart < 2600);
      if (this.dirty || animating) {
        this.dirty = false;
        this.draw(now);
      }
    };
    this.raf = requestAnimationFrame(tick);
  }

  /** A backdrop is dragged with the pointer; wheel and clicks are left to the page. */
  private bindDrag(): void {
    const c = this.canvas;
    const d = this.drift;
    c.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      d.dragging = true;
      d.lx = e.clientX;
      d.ly = e.clientY;
      d.vx = d.vy = 0;
      c.setPointerCapture(e.pointerId);
      this.el.classList.add("dragging");
    });
    c.addEventListener("pointermove", (e) => {
      if (!d.dragging) return;
      const dx = e.clientX - d.lx;
      const dy = e.clientY - d.ly;
      d.lx = e.clientX;
      d.ly = e.clientY;
      d.ox += dx;
      d.oy += dy;
      // Smoothed, so that a release carries the hand's last speed.
      d.vx = dx * 0.6 + d.vx * 0.4;
      d.vy = dy * 0.6 + d.vy * 0.4;
    });
    const release = () => {
      d.dragging = false;
      this.el.classList.remove("dragging");
    };
    c.addEventListener("pointerup", release);
    c.addEventListener("pointercancel", release);
  }

  /**
   * One frame of a backdrop: the map wanders slowly about where it was put
   * (a figure of eight of incommensurate periods, so it never visibly
   * repeats), keeps the momentum of a drag, and now and then a ripple
   * spreads from a concept along what the knowledge base relates it to.
   */
  private backdropFrame(now: number): void {
    const d = this.drift;
    const still = this.still.matches;
    if (!d.dragging) {
      d.ox += d.vx;
      d.oy += d.vy;
      d.vx *= 0.93;
      d.vy *= 0.93;
      if (Math.abs(d.vx) + Math.abs(d.vy) < 0.02) d.vx = d.vy = 0;
    }
    // Not so far that the map leaves the screen.
    const lim = Math.max(this.canvas.clientWidth, this.canvas.clientHeight);
    d.ox = Math.max(-lim, Math.min(lim, d.ox));
    d.oy = Math.max(-lim, Math.min(lim, d.oy));
    const t = (now / 1000) * Math.PI * 2;
    const wx = still ? 0 : 70 * Math.sin(t / 26);
    const wy = still ? 0 : 42 * Math.sin(t / 33);
    this.view = { k: this.view.k, x: this.home.x + d.ox + wx, y: this.home.y + d.oy + wy };

    if (!still && this.nodes.length && now >= d.nextWave) {
      this.ripple();
      d.nextWave = now + 4200 + Math.random() * 2800;
    }
    const moving = !still || d.dragging || d.vx !== 0 || d.vy !== 0 || now - this.waveStart < 2600;
    // About 30 frames a second while drifting; every frame under the hand.
    if ((moving || this.dirty) && (d.dragging || now - d.lastDraw >= 33)) {
      this.dirty = false;
      d.lastDraw = now;
      this.draw(now);
    }
  }

  /** Lights a concept on screen and, hop by hop, what it is related to. */
  private ripple(): void {
    const { x: vx, y: vy, k } = this.view;
    const w = this.canvas.clientWidth;
    const hgt = this.canvas.clientHeight;
    const onScreen = this.nodes
      .map((n, i) => ({ n, i }))
      .filter(({ n }) => n.rank !== undefined && n.adj.size > 1)
      .filter(({ n }) => {
        const x = n.x * k + vx;
        const y = n.y * k + vy;
        return x > w * 0.1 && x < w * 0.9 && y > hgt * 0.1 && y < hgt * 0.9;
      });
    if (!onScreen.length) return;
    const seed = onScreen[Math.floor(Math.random() * onScreen.length)].i;
    const dist = new Map<number, number>([[seed, 0]]);
    const queue = [seed];
    while (queue.length) {
      const v = queue.shift()!;
      const dv = dist.get(v)!;
      if (dv >= 3) continue;
      for (const u of this.nodes[v].adj) if (!dist.has(u)) (dist.set(u, dv + 1), queue.push(u));
    }
    this.wave = dist;
    this.waveStart = performance.now();
  }

  stop(): void {
    cancelAnimationFrame(this.raf);
  }

  private draw(now: number): void {
    const ctx = this.ctx;
    const dpr = window.devicePixelRatio || 1;
    const { x: vx, y: vy, k } = this.view;
    const W = this.canvas.width / dpr;
    const H = this.canvas.height / dpr;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, W, H);
    const ns = this.nodes;
    const active = this.hover >= 0 ? this.hover : this.focus;
    const near = active >= 0 ? ns[active].adj : null;
    const lit = (i: number) => active < 0 || i === active || i === this.second || near!.has(i);
    const sx = (p: { x: number }) => p.x * k + vx;
    const sy = (p: { y: number }) => p.y * k + vy;
    const ink = this.color("--ink");
    const muted = this.color("--muted");

    // Region and world names, like the lettering of a chart.
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    const lettering = (text: string, x: number, y: number, size: number, alpha: number) => {
      ctx.font = `500 ${size * Math.max(0.55, Math.min(1.5, k * 1.5))}px "Newsreader Variable", Georgia, serif`;
      ctx.fillStyle = muted;
      ctx.globalAlpha = alpha;
      ctx.letterSpacing = "0.32em";
      ctx.fillText(text.toUpperCase(), x * k + vx, y * k + vy);
      ctx.letterSpacing = "0px";
    };
    const centroid = (pred: (n: N) => boolean) => {
      let x = 0, y = 0, c = 0, top = Infinity;
      for (const n of ns) if (pred(n)) ((x += n.x), (y += n.y), c++, (top = Math.min(top, n.y)));
      return c ? { x: x / c, y: y / c, top } : null;
    };
    for (const [region, label] of [["crypto", "Cryptography"], ["complexity", "Complexity"], ["notions", "Security notions"]] as const) {
      const c = centroid((n) => n.region === region && n.rank !== undefined);
      if (c) lettering(label, c.x, c.top - 120, 21, 0.5);
    }
    if (k > 0.3) {
      for (const w of ["minicrypt", "cryptomania", "obfustopia"]) {
        const c = centroid((n) => n.world === w);
        const state = this.worlds.find((x) => x.id === w);
        if (c) lettering(w, c.x - 560, c.y, 12, state?.excluded ? 0.16 : 0.42);
      }
    }
    ctx.globalAlpha = 1;

    // Edges.
    ctx.lineCap = "round";
    for (const e of this.edges) {
      const a = this.pos(e.a);
      const b = this.pos(e.b);
      const x1 = sx(a), y1 = sy(a), x2 = sx(b), y2 = sy(b);
      if ((x1 < -50 && x2 < -50) || (x1 > W + 50 && x2 > W + 50) || (y1 < -50 && y2 < -50) || (y1 > H + 50 && y2 > H + 50)) continue;
      const onPath = this.path.has(`${ns[e.a].id}>${ns[e.b].id}`);
      const touches = active >= 0 && (e.a === active || e.b === active);
      const neg = NEGATIVE.has(e.kind);
      const strong = STRONG.has(e.kind);
      let alpha = strong ? 0.2 : neg ? 0.3 : 0.09;
      if (active >= 0) alpha = touches ? 0.85 : 0.035;
      if (this.footprint && !(this.footprint.has(e.a) && this.footprint.has(e.b)) && !touches) alpha *= 0.3;
      if (onPath) alpha = 1;
      if (k < 0.45 && !strong && !neg && !touches && !onPath) continue;
      ctx.globalAlpha = alpha;
      ctx.strokeStyle = onPath ? this.color("--accent") : neg ? this.color("--bad") : e.gained ? this.color("--hyp") : strong ? ink : muted;
      ctx.lineWidth = onPath ? 2.2 : touches ? 1.3 : strong ? 0.9 : 0.7;
      ctx.setLineDash(neg ? [4, 4] : e.kind === "joint" ? [1, 3] : e.gained ? [6, 3] : []);
      const mx = (x1 + x2) / 2;
      const bend = Math.min(60, Math.abs(x2 - x1) * 0.18) * (hash(ns[e.a].id + ns[e.b].id) > 0.5 ? 1 : -1);
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.quadraticCurveTo(mx + bend * 0.3, (y1 + y2) / 2 + bend, x2, y2);
      ctx.stroke();
      if (onPath) {
        // A point of light travels along the derivation.
        const tt = ((now / 1400 + hash(ns[e.a].id)) % 1);
        const px = (1 - tt) * (1 - tt) * x1 + 2 * (1 - tt) * tt * (mx + bend * 0.3) + tt * tt * x2;
        const py = (1 - tt) * (1 - tt) * y1 + 2 * (1 - tt) * tt * ((y1 + y2) / 2 + bend) + tt * tt * y2;
        ctx.setLineDash([]);
        ctx.fillStyle = this.color("--accent");
        ctx.beginPath();
        ctx.arc(px, py, 2.6, 0, 7);
        ctx.fill();
      }
    }
    ctx.setLineDash([]);

    // Nodes.
    const labels: { i: number; x: number; y: number; pri: number; strong: boolean }[] = [];
    for (let i = 0; i < ns.length; i++) {
      const n = ns[i];
      if (this.merged.has(i)) continue;
      const p = this.pos(i);
      const x = sx(p);
      const y = sy(p);
      if (x < -80 || x > W + 80 || y < -40 || y > H + 40) continue;
      const on = lit(i);
      const inFp = !this.footprint || this.footprint.has(i);
      const st = this.status.get(i);
      const r = Math.max(1.6, n.r * Math.max(0.5, Math.min(1.35, k * 1.15)));
      let alpha = on ? 1 : 0.14;
      if (!inFp && active < 0) alpha = 0.22;
      const delay = this.wave.get(i);
      let pulse = 0;
      if (delay !== undefined) {
        const tt = (now - this.waveStart - delay * 130) / 700;
        if (tt < 0) alpha *= 0.4;
        else if (tt < 1) pulse = 1 - tt;
      }
      ctx.globalAlpha = alpha;
      const col = st === "fails" ? this.color("--bad") : st === "conflict" ? this.color("--warn") : this.color(KIND_COLOR[n.kind] ?? "--muted");
      if (st === "holds" || pulse > 0 || (this.footprint?.has(i) && active < 0)) {
        ctx.fillStyle = st === "holds" ? this.color("--ok") : this.color("--accent");
        ctx.globalAlpha = alpha * (0.16 + pulse * 0.5);
        ctx.beginPath();
        ctx.arc(x, y, r + 5 + pulse * 14, 0, 7);
        ctx.fill();
        ctx.globalAlpha = alpha;
      }
      ctx.fillStyle = st === "holds" ? this.color("--ok") : col;
      ctx.beginPath();
      if (n.rank === undefined && n.kind !== "class") {
        // Satellites are drawn hollow.
        ctx.arc(x, y, r * 0.8, 0, 7);
        ctx.lineWidth = 1.2;
        ctx.strokeStyle = col;
        ctx.stroke();
      } else {
        ctx.arc(x, y, r, 0, 7);
        ctx.fill();
      }
      if (i === this.focus || i === this.second) {
        ctx.strokeStyle = this.color("--accent");
        ctx.lineWidth = 1.6;
        ctx.beginPath();
        ctx.arc(x, y, r + 4.5, 0, 7);
        ctx.stroke();
      }
      const strongLabel = i === active || i === this.focus || i === this.second || (active >= 0 && near!.has(i));
      const pri = (strongLabel ? 1000 : 0) + (this.footprint?.has(i) ? 300 : 0) + n.weight + (n.rank !== undefined ? 6 : 0);
      const visible = strongLabel || (on && inFp && (k > 0.95 || n.weight * k > 5.2 || (this.footprint?.has(i) ?? false)));
      if (visible) labels.push({ i, x, y: y + r + 9, pri, strong: strongLabel });
    }

    // Labels, most important first, skipping those that would overlap.
    labels.sort((a, b) => b.pri - a.pri);
    const taken: [number, number, number, number][] = [];
    ctx.textBaseline = "middle";
    for (const l of labels) {
      const n = ns[l.i];
      const members = [...this.merged].filter(([, rep]) => rep === l.i).map(([m]) => ns[m].name);
      const text = members.length ? [n.name, ...members].join(" = ") : n.name;
      const size = l.strong ? 12.5 : 11.5;
      ctx.font = `${l.strong ? 600 : 450} ${size}px "Inter Variable", system-ui, sans-serif`;
      const w = ctx.measureText(text).width;
      const hits = (b0: [number, number, number, number]) => taken.some((b) => b0[0] < b[2] && b0[2] > b[0] && b0[1] < b[3] && b0[3] > b[1]);
      let box: [number, number, number, number] = [l.x - w / 2 - 3, l.y - 8, l.x + w / 2 + 3, l.y + 8];
      if (hits(box)) {
        // Try above the node before giving up.
        const up = l.y - 2 * (n.r * Math.max(0.5, Math.min(1.35, k * 1.15)) + 9);
        const alt: [number, number, number, number] = [box[0], up - 8, box[2], up + 8];
        const must = l.i === active || l.i === this.focus || l.i === this.second;
        if (!l.strong || (hits(alt) && !must)) continue;
        if (!hits(alt)) ((box = alt), (l.y = up));
      }
      taken.push(box);
      ctx.globalAlpha = l.strong ? 1 : 0.86;
      ctx.lineWidth = 3;
      ctx.strokeStyle = this.color("--paper");
      ctx.strokeText(text, l.x, l.y);
      ctx.fillStyle = this.status.get(l.i) === "fails" ? this.color("--bad") : ink;
      ctx.fillText(text, l.x, l.y);
    }
    ctx.globalAlpha = 1;
  }
}

export { conceptLink };
