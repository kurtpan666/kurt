// State shared across views: the working hypotheses, server status and
// knowledge-base profiles.

import { api, h, clear, store } from "./ui.js";

const listeners = new Set();
let hypotheses = store.get("hypotheses", []);
let profilesCache = null;

export function getHypotheses() {
  return [...hypotheses];
}

export function setHypotheses(list) {
  hypotheses = [...new Set(list.map((x) => x.trim()).filter(Boolean))];
  store.set("hypotheses", hypotheses);
  for (const f of listeners) f(getHypotheses());
}

export function onHypotheses(f) {
  listeners.add(f);
  return () => listeners.delete(f);
}

export async function profiles() {
  if (!profilesCache) profilesCache = await api.get("/api/kb/profiles");
  return profilesCache;
}

export const status = { value: null };

/** Splits "a(x, y), b; c" on top-level commas and semicolons. */
export function splitTop(text) {
  const out = [];
  let depth = 0;
  let cur = "";
  for (const ch of text) {
    if (ch === "(") depth++;
    if (ch === ")") depth = Math.max(0, depth - 1);
    if ((ch === "," || ch === ";") && depth === 0) {
      out.push(cur.trim());
      cur = "";
    } else {
      cur += ch;
    }
  }
  out.push(cur.trim());
  return out.filter(Boolean);
}

/**
 * The bar of working hypotheses (ground atoms such as `holds(io)`), shared
 * by the Ask, Primitives and Complexity views.
 */
export function assumeBar({ onChange } = {}) {
  const chips = h("span", { class: "chips" });
  const input = h("input", {
    type: "text",
    placeholder: "Add an assumption, e.g. holds(io), subset(np, bpp), quantum_adversary",
    "aria-label": "Add an assumption",
  });
  const select = h("select", { "aria-label": "Load a profile" }, h("option", { value: "" }, "Profiles"));
  const render = () => {
    clear(chips);
    for (const x of hypotheses) {
      chips.append(
        h(
          "span",
          { class: "chip", title: "An assumption: Kurt reasons as if it held" },
          x,
          h("button", { class: "x", type: "button", "aria-label": `Remove ${x}`, onclick: () => setHypotheses(hypotheses.filter((y) => y !== x)) }, "×"),
        ),
      );
    }
  };
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && input.value.trim()) {
      setHypotheses([...hypotheses, ...splitTop(input.value)]);
      input.value = "";
    }
  });
  profiles()
    .then((ps) => {
      for (const [id, p] of Object.entries(ps)) select.append(h("option", { value: id, title: p.description }, p.name));
    })
    .catch(() => {});
  select.addEventListener("change", async () => {
    const ps = await profiles();
    const p = ps[select.value];
    if (p) setHypotheses(p.hypotheses);
    select.value = "";
  });
  const off = onHypotheses(() => {
    render();
    if (onChange) onChange(getHypotheses());
  });
  render();
  const bar = h(
    "div",
    { class: "assume" },
    h("span", { class: "label" }, "Assuming"),
    chips,
    input,
    select,
    h("button", { class: "ghost small", type: "button", onclick: () => setHypotheses([]) }, "Clear"),
  );
  bar.dispose = off;
  return bar;
}
