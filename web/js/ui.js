// DOM helpers, the API client and small shared widgets.

export function h(tag, attrs, ...children) {
  const el = document.createElement(tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === undefined || v === null || v === false) continue;
      if (k === "class") el.className = v;
      else if (k === "style" && typeof v === "object") Object.assign(el.style, v);
      else if (k === "dataset") Object.assign(el.dataset, v);
      else if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2), v);
      else if (k === "html") el.innerHTML = v;
      else if (v === true) el.setAttribute(k, "");
      else el.setAttribute(k, v);
    }
  }
  append(el, children);
  return el;
}

export function append(el, children) {
  for (const c of children.flat(Infinity)) {
    if (c === null || c === undefined || c === false) continue;
    el.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return el;
}

export function clear(el) {
  while (el.firstChild) el.removeChild(el.firstChild);
  return el;
}

export function mount(el, ...children) {
  clear(el);
  return append(el, children);
}

const SVG_NS = "http://www.w3.org/2000/svg";
export function s(tag, attrs, ...children) {
  const el = document.createElementNS(SVG_NS, tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === undefined || v === null || v === false) continue;
      if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2), v);
      else if (k === "class") el.setAttribute("class", v);
      else el.setAttribute(k, v);
    }
  }
  for (const c of children.flat(Infinity)) {
    if (c === null || c === undefined || c === false) continue;
    el.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return el;
}

// ------------------------------------------------------------------ API

export class ApiError extends Error {
  constructor(message, status, body) {
    super(message);
    this.status = status;
    this.body = body || {};
    this.line = this.body.line;
  }
}

async function request(method, path, body, headers = {}) {
  const opts = { method, headers: { "X-Kurt": "web", ...headers } };
  if (body !== undefined) {
    if (body instanceof Blob || body instanceof ArrayBuffer || typeof body === "string") {
      opts.body = body;
    } else {
      opts.body = JSON.stringify(body);
      opts.headers["Content-Type"] = "application/json";
    }
  }
  let res;
  try {
    res = await fetch(path, opts);
  } catch (e) {
    throw new ApiError("Kurt's server cannot be reached. Is `kurt serve` running?", 0);
  }
  const text = await res.text();
  let data = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch (e) {
    data = { error: text };
  }
  if (!res.ok) throw new ApiError((data && data.error) || res.statusText, res.status, data);
  return data;
}

export const api = {
  get: (path, params) => request("GET", params ? `${path}?${query(params)}` : path),
  post: (path, body, headers) => request("POST", path, body ?? {}, headers),
  del: (path) => request("DELETE", path),
};

export function query(params) {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v === undefined || v === null || v === "" || v === false) continue;
    q.set(k, v);
  }
  return q.toString();
}

// -------------------------------------------------------------- widgets

export function badge(text, kind = "", title) {
  return h("span", { class: `badge ${kind}`, title }, text);
}

export function loading(text = "Working") {
  return h("div", { class: "loading" }, h("span", { class: "spinner" }), text);
}

export function errorBox(e) {
  const msg = e instanceof Error ? e.message : String(e);
  return h("div", { class: "notice bad" }, msg);
}

export function empty(text) {
  return h("div", { class: "empty" }, text);
}

export function toast(msg, kind = "") {
  const box = document.getElementById("toasts");
  const t = h("div", { class: `toast ${kind}` }, msg);
  box.append(t);
  setTimeout(() => t.remove(), kind === "bad" ? 7000 : 3500);
}

export function modal(title, content, actions = []) {
  const back = h("div", { class: "modal-back" });
  const close = () => back.remove();
  const box = h(
    "div",
    { class: "modal", role: "dialog", "aria-label": title },
    h("div", { class: "modal-head" }, h("h3", null, title), h("div", { class: "row" }, actions, h("button", { class: "ghost", onclick: close, type: "button" }, "Close"))),
    h("div", { class: "modal-body" }, content),
  );
  back.append(box);
  back.addEventListener("click", (e) => {
    if (e.target === back) close();
  });
  document.addEventListener(
    "keydown",
    function onKey(e) {
      if (e.key === "Escape") {
        close();
        document.removeEventListener("keydown", onKey);
      }
    },
  );
  document.body.append(back);
  return close;
}

export function download(name, text, type = "text/plain") {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const a = h("a", { href: url, download: name });
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    toast("Copied");
  } catch (e) {
    toast("Copying is not allowed here", "bad");
  }
}

export function codeBlock(text, { name, actions = [] } = {}) {
  return h(
    "div",
    { class: "code" },
    h(
      "div",
      { class: "code-bar" },
      h("span", { class: "name" }, name || ""),
      h(
        "div",
        { class: "row" },
        actions,
        h("button", { class: "small", type: "button", onclick: () => copy(text) }, "Copy"),
        name ? h("button", { class: "small", type: "button", onclick: () => download(name, text) }, "Download") : null,
      ),
    ),
    h("pre", null, h("code", null, text)),
  );
}

/** Tabs: defs = [{ id, label, count?, render: () => Node }]. */
export function tabs(defs, active, onChange) {
  const bar = h("div", { class: "tabs", role: "tablist" });
  const body = h("div", { class: "tab-body" });
  const wrap = h("div", null, bar, body);
  let current = active || (defs[0] && defs[0].id);
  const show = (id) => {
    current = id;
    for (const b of bar.children) b.classList.toggle("active", b.dataset.id === id);
    const def = defs.find((d) => d.id === id);
    mount(body, def ? def.render() : "");
    if (onChange) onChange(id);
  };
  for (const d of defs) {
    bar.append(
      h(
        "button",
        { type: "button", role: "tab", dataset: { id: d.id }, onclick: () => show(d.id) },
        d.label,
        d.count !== undefined && d.count !== null ? h("span", { class: "n" }, d.count) : null,
      ),
    );
  }
  if (defs.length) show(current);
  wrap.show = show;
  return wrap;
}

/** A source editor with a line-number gutter; marks an error line. */
export function editor(value, { rows = 24, onInput, placeholder } = {}) {
  const gutter = h("div", { class: "gutter" });
  const ta = h("textarea", { spellcheck: "false", rows, placeholder });
  ta.value = value || "";
  let errLine = null;
  const renderGutter = () => {
    const n = ta.value.split("\n").length;
    clear(gutter);
    for (let i = 1; i <= n; i++) {
      gutter.append(i === errLine ? h("span", { class: "err" }, String(i)) : String(i), "\n");
    }
  };
  ta.addEventListener("input", () => {
    errLine = null;
    renderGutter();
    if (onInput) onInput(ta.value);
  });
  ta.addEventListener("scroll", () => {
    gutter.scrollTop = ta.scrollTop;
  });
  ta.addEventListener("keydown", (e) => {
    if (e.key === "Tab") {
      e.preventDefault();
      const { selectionStart: a, selectionEnd: b } = ta;
      ta.setRangeText("  ", a, b, "end");
      renderGutter();
    }
  });
  renderGutter();
  const el = h("div", { class: "editor" }, gutter, ta);
  el.textarea = ta;
  el.get = () => ta.value;
  el.set = (v) => {
    ta.value = v;
    errLine = null;
    renderGutter();
  };
  el.markError = (line) => {
    errLine = line;
    renderGutter();
    if (line) {
      const lh = 0.84 * 16 * 1.5;
      ta.scrollTop = Math.max(0, (line - 4) * lh);
    }
  };
  return el;
}

export function conceptLink(id, name) {
  return h("a", { href: `#/concept/${encodeURIComponent(id)}`, title: id }, name || id);
}

export function refLink(key) {
  return h("a", { href: `#/ref/${encodeURIComponent(key)}`, class: "nowrap" }, key);
}

export function shortDigest(d) {
  if (!d) return "";
  const hex = d.replace(/^sha256:/, "");
  return hex.slice(0, 12);
}

export function plural(n, word, pl) {
  return `${n} ${n === 1 ? word : pl || word + "s"}`;
}

export function fmtDate(d) {
  if (!d) return "";
  if (d.length === 4) return d;
  try {
    const dt = new Date(d);
    if (isNaN(dt)) return d;
    return dt.toISOString().slice(0, 10);
  } catch (e) {
    return d;
  }
}

export function ago(iso) {
  if (!iso) return "";
  const t = new Date(iso).getTime();
  const s = Math.round((Date.now() - t) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.round(s / 60)} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86400)} days ago`;
}

// ------------------------------------------------------------- storage

export const store = {
  get(key, fallback) {
    try {
      const v = localStorage.getItem(`kurt.${key}`);
      return v === null ? fallback : JSON.parse(v);
    } catch (e) {
      return fallback;
    }
  },
  set(key, value) {
    try {
      localStorage.setItem(`kurt.${key}`, JSON.stringify(value));
    } catch (e) {}
  },
};
