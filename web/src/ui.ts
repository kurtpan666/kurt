// Small building blocks: DOM, requests, signals, text, icons, toasts.

type Child = Node | string | number | false | null | undefined | Child[];
type Attrs = Record<string, unknown>;

/** Creates an element: `h("div.card", { onclick }, "text", child)`. */
export function h<K extends keyof HTMLElementTagNameMap>(spec: K | string, ...rest: (Attrs | Child)[]): HTMLElement {
  const [tag, ...classes] = spec.split(".");
  const el = document.createElement(tag || "div");
  if (classes.length) el.className = classes.join(" ");
  for (const r of rest) {
    if (r && typeof r === "object" && !(r instanceof Node) && !Array.isArray(r)) {
      for (const [k, v] of Object.entries(r as Attrs)) {
        if (v === false || v === null || v === undefined) continue;
        if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2), v as EventListener);
        else if (k === "class") el.className += (el.className ? " " : "") + String(v);
        else if (k === "html") el.innerHTML = String(v);
        else if (k === "style" && typeof v === "object") Object.assign(el.style, v);
        else if (k in el && k !== "list" && typeof v !== "string") (el as unknown as Attrs)[k] = v;
        else el.setAttribute(k, v === true ? "" : String(v));
      }
    } else append(el, r as Child);
  }
  return el;
}

function append(el: Node, c: Child): void {
  if (c === false || c === null || c === undefined) return;
  if (Array.isArray(c)) c.forEach((x) => append(el, x));
  else el.appendChild(c instanceof Node ? c : document.createTextNode(String(c)));
}

export function mount(el: Element, ...children: Child[]): void {
  el.replaceChildren();
  append(el, children);
}

export function svg(path: string, size = 16): SVGSVGElement {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 24 24");
  s.setAttribute("width", String(size));
  s.setAttribute("height", String(size));
  s.setAttribute("fill", "none");
  s.setAttribute("stroke", "currentColor");
  s.setAttribute("stroke-width", "1.6");
  s.setAttribute("stroke-linecap", "round");
  s.setAttribute("stroke-linejoin", "round");
  s.innerHTML = path;
  return s;
}

export const icons = {
  search: '<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.2-4.2"/>',
  file: '<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/>',
  folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  atlas: '<circle cx="6" cy="7" r="1.6"/><circle cx="17" cy="5" r="1.6"/><circle cx="12" cy="13" r="1.6"/><circle cx="18" cy="18" r="1.6"/><circle cx="5" cy="18" r="1.6"/><path d="M7.4 8l3.4 3.8M15.9 6.2l-2.8 5.4M13.4 14.2l3.4 2.8M10.6 14l-4.3 3"/>',
  check: '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
  cross: '<path d="M6 6l12 12M18 6L6 18"/>',
  play: '<path d="M7 5l12 7-12 7z"/>',
  sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.5 1.5M17.500 17.500L19 19M5 19l1.500-1.500M17.500 6.500L19 5"/>',
  moon: '<path d="M20 14.500A8 8 0 0 1 9.500 4a8 8 0 1 0 10.500 10.500z"/>',
  arrow: '<path d="M5 12h14M13 6l6 6-6 6"/>',
  back: '<path d="M19 12H5M11 6l-6 6 6 6"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  ask: '<path d="M9 9a3 3 0 1 1 4.500 2.600c-.900.600-1.500 1.200-1.500 2.400"/><circle cx="12" cy="17.500" r=".6" fill="currentColor"/><circle cx="12" cy="12" r="9.500"/>',
  paper: '<path d="M6 3h9l4 4v14H6z"/><path d="M9 11h7M9 15h7M9 7h3"/>',
  concept: '<circle cx="12" cy="12" r="3"/><circle cx="12" cy="12" r="8.500" stroke-dasharray="2 3"/>',
  pdf: '<path d="M6 3h9l4 4v14H6z"/><path d="M9 17v-4h1.300a1.300 1.300 0 0 1 0 2.600H9M13.500 17v-4h1a2 2 0 0 1 0 4z"/>',
  split: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M12 4v16"/>',
  seal: '<path d="M9 5v14M9 12h7"/>',
  dot: '<circle cx="12" cy="12" r="3" fill="currentColor" stroke="none"/>',
  ext: '<path d="M14 5h5v5M19 5l-8 8M11 6H6a1 1 0 0 0-1 1v11a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-5"/>',
};

/**
 * Kurt's mark: a fixed stem whose right side alternates, like a terminal
 * cursor (530 ms on, 530 ms off), between the bar of the turnstile ⊢ (a T on
 * its side) and the two diagonals of a K. Drawn on a 32-unit grid with a
 * 3-unit stroke, flat ends and mitred joins, so the stem and bar fall on
 * whole pixels at 32 px.
 */
export function logo(size = 18): SVGSVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const el = document.createElementNS(ns, "svg");
  el.setAttribute("viewBox", "0 0 32 32");
  el.setAttribute("width", String(size));
  el.setAttribute("height", String(size));
  el.setAttribute("aria-hidden", "true");
  el.setAttribute("class", "kurt-mark");
  el.innerHTML =
    '<g fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="butt" stroke-linejoin="miter" stroke-miterlimit="8">' +
    '<path class="k-stem" d="M8.5 5v21"/>' +
    '<path class="k-bar" d="M10 15.5h14"/>' +
    '<path class="k-arms" d="M23 5 10 15.5 23 26"/>' +
    "</g>";
  return el;
}

export function icon(name: keyof typeof icons, size = 16): SVGSVGElement {
  return svg(icons[name], size);
}

// ------------------------------------------------------------------ signals

export class Signal<T> {
  private subs = new Set<(v: T) => void>();
  constructor(private v: T) {}
  get value(): T {
    return this.v;
  }
  set value(v: T) {
    if (v === this.v) return;
    this.v = v;
    for (const f of [...this.subs]) f(v);
  }
  /** Runs `f` now and on every change; returns the unsubscribe function. */
  watch(f: (v: T) => void, now = true): () => void {
    this.subs.add(f);
    if (now) f(this.v);
    return () => this.subs.delete(f);
  }
}

// ----------------------------------------------------------------- requests

export class ApiError extends Error {
  constructor(message: string, public status: number, public body: any) {
    super(message);
  }
}

async function request(method: string, url: string, body?: unknown, raw?: BodyInit, headers: Record<string, string> = {}): Promise<Response> {
  const init: RequestInit = { method, headers: { "x-kurt": "1", ...headers } };
  if (raw !== undefined) init.body = raw;
  else if (body !== undefined) {
    init.body = JSON.stringify(body);
    (init.headers as Record<string, string>)["content-type"] = "application/json";
  }
  let res: Response;
  try {
    res = await fetch(url, init);
  } catch {
    throw new ApiError(t("Kurt is not running"), 0, null);
  }
  if (!res.ok) {
    let data: any = null;
    try {
      data = await res.json();
    } catch {}
    throw new ApiError(data?.error || res.statusText, res.status, data);
  }
  return res;
}

export const api = {
  get: <T = any>(url: string) => request("GET", url).then((r) => r.json() as Promise<T>),
  post: <T = any>(url: string, body: unknown = {}) => request("POST", url, body).then((r) => r.json() as Promise<T>),
  raw: request,
  q: (params: Record<string, string | number | undefined>) =>
    Object.entries(params)
      .filter(([, v]) => v !== undefined)
      .map(([k, v]) => `${k}=${encodeURIComponent(String(v))}`)
      .join("&"),
};

// --------------------------------------------------------------------- text

const zh: Record<string, string> = {
  "Kurt is not running": "Kurt 沒有在執行",
  "Open a paper, ask a question, or start writing": "開啟論文、提出問題，或開始寫作",
  "New paper": "新論文",
  "Open the example": "開啟範例",
  "Recent": "最近",
  "Atlas": "圖譜",
  "Ask": "提問",
  "Open": "開啟",
  "Concept": "概念",
  "Paper": "論文",
  "Command": "指令",
  "File": "檔案",
  "Fetch": "下載",
  "No results": "沒有結果",
  "Drop to add to the workspace": "放開以加入工作區",
  "Toggle theme": "切換主題",
  "Compile": "編譯",
  "Preview": "預覽",
  "Check": "檢查",
  "Saved": "已儲存",
  "known": "已知",
  "ruled out": "被排除",
  "open": "未定",
  "kernel-checked": "核心已驗證",
  "Assuming": "假設",
  "Statements": "陳述",
  "Concepts": "概念",
  "Advice": "建議",
  "Directions": "方向",
  "Files": "檔案",
  "Outline": "大綱",
  "Show in atlas": "在圖譜中顯示",
  "Re-check with": "另行驗證：",
  "No derivation": "沒有推導",
  "Yes": "是",
  "Search or ask…": "搜尋或提問…",
  "Switch language": "切換語言",
  "Vim keys": "Vim 按鍵",
  "New file…": "新檔案…",
  "Sync the corpus": "同步文獻庫",
  "Home": "首頁",
  "Games": "Game 序列",
  "Open questions": "未解問題",
  "holds": "成立",
  "fails": "不成立",
  "Clear": "清除",
  "Proof": "證明",
  "Sources": "出處",
  "The file changed on disk": "檔案在磁碟上已變更",
  "Reload": "重新載入",
  "Overwrite": "覆寫",
};

let lang = "en";
try {
  lang = localStorage.getItem("kurt.lang") || (navigator.language.toLowerCase().startsWith("zh") ? "zh" : "en");
} catch {}

export function t(s: string): string {
  return lang === "zh" ? zh[s] ?? s : s;
}

export function toggleLang(): void {
  lang = lang === "zh" ? "en" : "zh";
  try {
    localStorage.setItem("kurt.lang", lang);
  } catch {}
  location.reload();
}

// ------------------------------------------------------------------- toasts

let toastHost: HTMLElement | null = null;

export function toast(message: string, kind: "info" | "error" = "info", action?: { label: string; run: () => void }): void {
  if (!toastHost) {
    toastHost = h("div.toasts");
    document.body.append(toastHost);
  }
  const el = h(`div.toast.${kind}`, message, action && h("button", { onclick: () => (action.run(), el.remove()) }, action.label));
  toastHost.append(el);
  setTimeout(() => {
    el.classList.add("out");
    setTimeout(() => el.remove(), 250);
  }, kind === "error" ? 7000 : 3200);
}

export function debounce<A extends unknown[]>(f: (...a: A) => void, ms: number): (...a: A) => void {
  let timer: number | undefined;
  return (...a: A) => {
    clearTimeout(timer);
    timer = window.setTimeout(() => f(...a), ms);
  };
}

export const store = {
  get<T>(key: string, fallback: T): T {
    try {
      const v = localStorage.getItem("kurt." + key);
      return v === null ? fallback : (JSON.parse(v) as T);
    } catch {
      return fallback;
    }
  },
  set(key: string, value: unknown): void {
    try {
      localStorage.setItem("kurt." + key, JSON.stringify(value));
    } catch {}
  },
};

export function esc(s: string): string {
  return s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
}

export function ext(path: string): string {
  const name = path.split("/").pop() || "";
  const i = name.lastIndexOf(".");
  return i > 0 ? name.slice(i + 1).toLowerCase() : "";
}

export function basename(path: string): string {
  return path.split("/").pop() || path;
}
