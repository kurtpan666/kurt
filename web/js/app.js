// Kurt's web interface: routing and the application shell.

import { api, h, mount, shortDigest, store, errorBox } from "./ui.js";
import { status } from "./state.js";
import * as home from "./views/home.js";
import * as ask from "./views/ask.js";
import * as maps from "./views/maps.js";
import * as papers from "./views/papers.js";
import * as corpus from "./views/corpus.js";
import * as concepts from "./views/concepts.js";
import * as games from "./views/games.js";
import * as protocols from "./views/protocols.js";
import * as tools from "./views/tools.js";

const routes = [
  { nav: "home", re: /^\/?$/, view: home.render },
  { nav: "ask", re: /^\/ask$/, view: ask.render },
  { nav: "primitives", re: /^\/primitives$/, view: maps.renderPrimitives },
  { nav: "complexity", re: /^\/complexity$/, view: maps.renderComplexity },
  { nav: "papers", re: /^\/papers$/, view: papers.renderLibrary },
  { nav: "papers", re: /^\/papers\/([0-9a-f]+)$/, view: papers.renderReader, full: true },
  { nav: "corpus", re: /^\/corpus$/, view: corpus.render },
  { nav: "corpus", re: /^\/corpus\/paper$/, view: corpus.renderPaper },
  { nav: "concepts", re: /^\/concepts$/, view: concepts.renderList },
  { nav: "concepts", re: /^\/concept\/(.+)$/, view: concepts.renderConcept },
  { nav: "concepts", re: /^\/ref\/(.+)$/, view: concepts.renderRef },
  { nav: "games", re: /^\/games$/, view: games.render },
  { nav: "protocols", re: /^\/protocols$/, view: protocols.render },
  { nav: "tools", re: /^\/tools$/, view: tools.render },
];

const main = document.getElementById("main");
let dispose = null;

function parseHash() {
  const raw = location.hash.replace(/^#/, "") || "/";
  const [path, qs] = raw.split("?");
  return { path, query: new URLSearchParams(qs || "") };
}

async function route() {
  const { path, query } = parseHash();
  if (typeof dispose === "function") {
    try {
      dispose();
    } catch (e) {}
  }
  dispose = null;
  for (const m of document.querySelectorAll(".modal-back, .select-pop")) m.remove();
  const r = routes.find((x) => x.re.test(path));
  for (const a of document.querySelectorAll("#nav a")) a.classList.toggle("active", r && a.dataset.route === r.nav);
  main.classList.toggle("full", !!(r && r.full));
  if (!r) {
    mount(main, h("div", { class: "empty" }, "No such page. ", h("a", { href: "#/" }, "Back to the overview")));
    return;
  }
  const params = path.match(r.re).slice(1).map(decodeURIComponent);
  window.scrollTo(0, 0);
  try {
    dispose = await r.view(main, params, query);
  } catch (e) {
    console.error(e);
    mount(main, errorBox(e));
  }
}

export async function refreshStatus() {
  try {
    const st = await api.get("/api/status");
    status.value = st;
    document.getElementById("digest").textContent = shortDigest(st.kb.digest);
    document.getElementById("digest").title = `Knowledge-base theory ${st.kb.digest}`;
    document.getElementById("version").textContent = `v${st.version}`;
    document.getElementById("nav-papers").textContent = st.papers || "";
    document.getElementById("nav-corpus").textContent = st.corpus.papers || "";
    if (st.tools_available !== null && st.tools_available !== undefined) document.getElementById("nav-tools").textContent = st.tools_available;
    return st;
  } catch (e) {
    document.getElementById("digest").textContent = "offline";
    return null;
  }
}

document.getElementById("theme").addEventListener("click", () => {
  const next = document.documentElement.dataset.theme === "dark" ? "light" : "dark";
  document.documentElement.dataset.theme = next;
  store.set("theme", next);
  try {
    localStorage.setItem("kurt.theme", next);
  } catch (e) {}
});

window.addEventListener("hashchange", route);
refreshStatus();
route();
