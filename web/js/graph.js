// Draws graphs laid out by Kurt (kurt-viz) as SVG, with pan and zoom.

import { h, s } from "./ui.js";

/** A smooth path through route points with vertical tangents. */
function pathFor(points, horizontal) {
  if (!points || points.length < 2) return "";
  let d = `M${points[0][0]},${points[0][1]}`;
  for (let i = 1; i < points.length; i++) {
    const [x0, y0] = points[i - 1];
    const [x1, y1] = points[i];
    if (horizontal) {
      const mx = (x0 + x1) / 2;
      d += ` C${mx},${y0} ${mx},${y1} ${x1},${y1}`;
    } else {
      const my = (y0 + y1) / 2;
      d += ` C${x0},${my} ${x1},${my} ${x1},${y1}`;
    }
  }
  return d;
}

/** Greedy word wrap into at most `maxLines` lines of `width` pixels. */
function wrap(label, width, maxLines) {
  const per = Math.max(4, Math.floor((width - 12) / 6.7));
  if (label.length <= per) return [label];
  const words = label.split(/\s+/);
  const lines = [];
  let cur = "";
  for (const w of words) {
    const next = cur ? `${cur} ${w}` : w;
    if (next.length <= per || !cur) {
      cur = next;
    } else {
      lines.push(cur);
      cur = w;
    }
  }
  if (cur) lines.push(cur);
  const cut = (l) => (l.length > per ? l.slice(0, per - 1) + "…" : l);
  if (lines.length > maxLines) {
    const kept = lines.slice(0, maxLines);
    kept[maxLines - 1] = kept[maxLines - 1].slice(0, per - 1) + "…";
    return kept.map(cut);
  }
  return lines.map(cut);
}

/**
 * opts: {
 *   nodes: [{id, label, ...}], edges: [{from, to, ...}], layout: {nodes, edges, width, height},
 *   nodeClass(n), edgeClass(e), title(n), onNodeClick(n), legend: [[label, cssClass]], height,
 *   horizontal
 * }
 */
export function graphView(opts) {
  const { nodes, edges, layout } = opts;
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const place = new Map(layout.nodes.map((p) => [p.id, p]));
  const routes = new Map();
  for (const r of layout.edges) routes.set(`${r.from}\u0000${r.to}`, r);

  const root = s("g");
  const edgeLayer = s("g");
  const nodeLayer = s("g");
  root.append(edgeLayer, nodeLayer);

  const defs = s(
    "defs",
    null,
    s("marker", { id: "arrow", viewBox: "0 0 10 10", refX: "9", refY: "5", markerWidth: "7", markerHeight: "7", orient: "auto-start-reverse" }, s("path", { d: "M0,0 L10,5 L0,10 z", fill: "var(--muted)" })),
    s("marker", { id: "arrow-hl", viewBox: "0 0 10 10", refX: "9", refY: "5", markerWidth: "7", markerHeight: "7", orient: "auto-start-reverse" }, s("path", { d: "M0,0 L10,5 L0,10 z", fill: "var(--accent)" })),
    s("marker", { id: "arrow-hyp", viewBox: "0 0 10 10", refX: "9", refY: "5", markerWidth: "7", markerHeight: "7", orient: "auto-start-reverse" }, s("path", { d: "M0,0 L10,5 L0,10 z", fill: "var(--hyp)" })),
  );

  const edgeEls = [];
  for (const e of edges) {
    const a = place.get(e.from);
    const b = place.get(e.to);
    if (!a || !b) continue;
    const r = routes.get(`${e.from}\u0000${e.to}`);
    let d;
    if (r) {
      d = pathFor(r.points, opts.horizontal);
    } else {
      // Not part of the layering (separations): a gentle arc.
      const mx = (a.x + b.x) / 2 + (b.y - a.y) * 0.15;
      const my = (a.y + b.y) / 2 - (b.x - a.x) * 0.15;
      d = `M${a.x},${a.y} Q${mx},${my} ${b.x},${b.y}`;
    }
    const cls = `g-edge ${opts.edgeClass ? opts.edgeClass(e) : ""}`;
    const hyp = cls.includes(" hyp");
    const arrow = !cls.includes("e-separation") && !cls.includes("e-joint_in");
    const p = s("path", { d, class: cls, "marker-end": arrow ? (hyp ? "url(#arrow-hyp)" : "url(#arrow)") : null });
    if (e.title) p.append(s("title", null, e.title));
    p.dataset.from = e.from;
    p.dataset.to = e.to;
    edgeLayer.append(p);
    edgeEls.push(p);
  }

  const nodeEls = new Map();
  for (const p of layout.nodes) {
    const n = byId.get(p.id) || { id: p.id, label: p.id };
    const cls = `g-node ${opts.nodeClass ? opts.nodeClass(n) : ""}`;
    const g = s("g", { class: cls, transform: `translate(${p.x - p.width / 2},${p.y - p.height / 2})` });
    if (cls.includes("joint")) {
      g.append(s("circle", { cx: p.width / 2, cy: p.height / 2, r: 5 }));
    } else {
      g.append(s("rect", { width: p.width, height: p.height, rx: 6 }));
      const lines = wrap(n.label || n.id, p.width, Math.max(1, Math.floor((p.height - 8) / 14)));
      const y0 = p.height / 2 - ((lines.length - 1) * 14) / 2 + 4.2;
      g.append(s("text", { x: p.width / 2, y: y0, "text-anchor": "middle" }, lines.map((l, i) => s("tspan", { x: p.width / 2, dy: i ? 14 : 0 }, l))));
    }
    const t = opts.title ? opts.title(n) : n.label;
    if (t) g.append(s("title", null, t));
    g.addEventListener("click", (ev) => {
      ev.stopPropagation();
      if (opts.onNodeClick) opts.onNodeClick(n);
    });
    nodeLayer.append(g);
    nodeEls.set(p.id, g);
  }

  const svg = s("svg", { viewBox: `0 0 ${layout.width} ${layout.height}`, preserveAspectRatio: "xMidYMid meet" }, defs, root);
  const zoomBox = h(
    "div",
    { class: "zoom" },
    h("button", { type: "button", title: "Zoom in", onclick: () => zoomBy(1.25) }, "+"),
    h("button", { type: "button", title: "Zoom out", onclick: () => zoomBy(0.8) }, "−"),
    h("button", { type: "button", title: "Fit", onclick: () => fit() }, "▢"),
  );
  const legend = opts.legend
    ? h(
        "div",
        { class: "legend" },
        opts.legend.map(([label, kind]) =>
          kind.startsWith("node:")
            ? h("span", null, h("i", { style: { width: "12px", height: "12px", border: "2px solid", borderColor: kind.slice(5), borderRadius: "3px" } }), label)
            : h("span", null, h("i", { style: kind ? { borderTop: kind } : {} }), label),
        ),
      )
    : null;
  const box = h("div", { class: "graph", style: { height: `${opts.height || 560}px` } }, svg, zoomBox, legend);

  // Pan and zoom by rewriting the view box.
  let vb = { x: 0, y: 0, w: layout.width || 1, h: layout.height || 1 };
  const apply = () => svg.setAttribute("viewBox", `${vb.x} ${vb.y} ${vb.w} ${vb.h}`);
  const fit = () => {
    vb = { x: -10, y: -10, w: (layout.width || 1) + 20, h: (layout.height || 1) + 20 };
    apply();
  };
  const zoomBy = (f, cx, cy) => {
    const px = cx ?? vb.x + vb.w / 2;
    const py = cy ?? vb.y + vb.h / 2;
    const nw = Math.min(Math.max(vb.w / f, 40), (layout.width + 200) * 4);
    const nh = (nw / vb.w) * vb.h;
    vb = { x: px - ((px - vb.x) * nw) / vb.w, y: py - ((py - vb.y) * nh) / vb.h, w: nw, h: nh };
    apply();
  };
  const toSvg = (ev) => {
    const r = svg.getBoundingClientRect();
    const scale = Math.max(vb.w / r.width, vb.h / r.height);
    const ox = (r.width * scale - vb.w) / 2;
    const oy = (r.height * scale - vb.h) / 2;
    return [vb.x - ox + (ev.clientX - r.left) * scale, vb.y - oy + (ev.clientY - r.top) * scale, scale];
  };
  svg.addEventListener(
    "wheel",
    (ev) => {
      ev.preventDefault();
      const [x, y] = toSvg(ev);
      zoomBy(ev.deltaY < 0 ? 1.15 : 1 / 1.15, x, y);
    },
    { passive: false },
  );
  let drag = null;
  svg.addEventListener("pointerdown", (ev) => {
    if (ev.target.closest(".g-node")) return;
    drag = { x: ev.clientX, y: ev.clientY, vb: { ...vb }, scale: toSvg(ev)[2] };
    svg.classList.add("dragging");
    svg.setPointerCapture(ev.pointerId);
  });
  svg.addEventListener("pointermove", (ev) => {
    if (!drag) return;
    vb = { ...drag.vb, x: drag.vb.x - (ev.clientX - drag.x) * drag.scale, y: drag.vb.y - (ev.clientY - drag.y) * drag.scale };
    apply();
  });
  const end = () => {
    drag = null;
    svg.classList.remove("dragging");
  };
  svg.addEventListener("pointerup", end);
  svg.addEventListener("pointercancel", end);
  svg.addEventListener("click", () => {
    if (opts.onBackgroundClick) opts.onBackgroundClick();
  });
  fit();
  // A large graph shown whole would be unreadable: start at a legible scale
  // on its top, and let "fit" show everything.
  requestAnimationFrame(() => {
    const r = svg.getBoundingClientRect();
    if (!r.width || !r.height) return;
    const scale = Math.min(r.width / vb.w, r.height / vb.h);
    if (scale >= 0.6) return;
    const target = 0.8;
    const w = r.width / target;
    const hh = r.height / target;
    vb = { x: (layout.width - w) / 2, y: -10, w, h: hh };
    apply();
  });

  /** Emphasise a node and its neighbourhood; null clears. */
  box.focus = (id) => {
    for (const [nid, el] of nodeEls) el.classList.toggle("selected", nid === id);
    if (!id) {
      for (const el of nodeEls.values()) el.classList.remove("dim");
      for (const p of edgeEls) {
        p.classList.remove("dim", "hl");
        if (p.getAttribute("marker-end") === "url(#arrow-hl)") p.setAttribute("marker-end", "url(#arrow)");
      }
      return;
    }
    const near = new Set([id]);
    for (const p of edgeEls) {
      if (p.dataset.from === id) near.add(p.dataset.to);
      if (p.dataset.to === id) near.add(p.dataset.from);
    }
    for (const [nid, el] of nodeEls) el.classList.toggle("dim", !near.has(nid));
    for (const p of edgeEls) {
      const on = p.dataset.from === id || p.dataset.to === id;
      p.classList.toggle("hl", on);
      p.classList.toggle("dim", !on);
      if (p.getAttribute("marker-end")) p.setAttribute("marker-end", on ? "url(#arrow-hl)" : "url(#arrow)");
    }
  };
  /** Centres the view on a node. */
  box.center = (id) => {
    const p = place.get(id);
    if (!p) return;
    const w = Math.min(vb.w, Math.max(600, p.width * 6));
    const hh = (w / vb.w) * vb.h;
    vb = { x: p.x - w / 2, y: p.y - hh / 2, w, h: hh };
    apply();
  };
  box.mark = (ids) => {
    for (const [nid, el] of nodeEls) el.classList.toggle("match", ids.has(nid));
  };
  box.fit = fit;
  return box;
}
