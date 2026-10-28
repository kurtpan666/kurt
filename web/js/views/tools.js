// Tools: the formal verification ecosystem, what is installed, and a
// scratchpad to run any installed tool.

import { api, h, mount, loading, errorBox, badge, editor, empty, toast, clear } from "../ui.js";
import { refreshStatus } from "../app.js";

const CATEGORY = {
  computational: "Computational security proofs",
  computational_protocol: "Computationally sound protocol provers",
  symbolic: "Symbolic protocol analysis",
  proof_assistant: "Proof assistants",
  library: "Cryptography libraries for proof assistants",
  smt: "SMT solvers",
  implementation: "Verified implementations",
};

const EXPORT = {
  certificate: "Kurt certificates",
  games: "game-hopping skeletons",
  protocol: "protocol models",
  bounds: "bound checks",
  template: "starter file",
};

export async function render(main) {
  const out = h("div", null, loading("Detecting installed tools (this runs each tool's version command)"));
  const scratch = h("div");
  const refresh = h("button", { type: "button" }, "Detect again");
  mount(
    main,
    h(
      "div",
      { class: "page-head" },
      h(
        "div",
        null,
        h("h1", null, "Tools"),
        h(
          "p",
          { class: "lede" },
          "The formal verification tools Kurt works with. Kurt exports its certificates to Coq, Lean 4 and Isabelle/HOL, its game-hopping proofs to EasyCrypt and SMT-LIB, and its protocol models to ProVerif, Tamarin and Verifpal, and runs whichever of them are installed. A tool is found on the PATH or through the variable KURT_TOOL_<ID>.",
        ),
      ),
      refresh,
    ),
    out,
    scratch,
  );
  const load = async (force) => {
    mount(out, loading("Detecting installed tools"));
    try {
      const list = await api.get("/api/tools", force ? { refresh: true } : undefined);
      refreshStatus();
      mount(out, toolsTable(list, (t) => mount(scratch, scratchPad(list, t))));
      mount(scratch, scratchPad(list, null));
    } catch (e) {
      mount(out, errorBox(e));
    }
  };
  refresh.addEventListener("click", () => load(true));
  await load(false);
}

function toolsTable(list, onTry) {
  const groups = new Map();
  for (const x of list) {
    const c = x.tool.category;
    if (!groups.has(c)) groups.set(c, []);
    groups.get(c).push(x);
  }
  const installed = list.filter((x) => x.status && x.status.available).length;
  return h(
    "div",
    { class: "stack" },
    h("div", { class: "muted" }, `${installed} of ${list.length} installed.`),
    [...groups.entries()].map(([cat, items]) =>
      h(
        "div",
        { class: "card" },
        h("h3", null, CATEGORY[cat] || cat),
        h(
          "table",
          null,
          h("tbody", null,
            items.map((x) => {
              const t = x.tool;
              const st = x.status || {};
              return h(
                "tr",
                null,
                h("td", { style: { width: "26%" } }, h("a", { href: t.homepage, target: "_blank", rel: "noopener" }, h("b", null, t.name)), h("div", { class: "muted small mono" }, t.id)),
                h("td", { class: "small" }, t.description, t.exports.length ? h("div", { class: "muted", style: { marginTop: "3px" } }, "From Kurt: ", t.exports.map((e) => EXPORT[e] || e).join(", ")) : null),
                h(
                  "td",
                  { style: { width: "28%" } },
                  st.available ? badge("installed", "ok") : badge("not installed", ""),
                  st.version ? h("div", { class: "small mono muted", style: { marginTop: "3px" } }, st.version.slice(0, 80)) : null,
                  st.note ? h("div", { class: "small muted" }, st.note) : null,
                  !st.available ? h("div", { class: "small muted", style: { marginTop: "3px" } }, t.install) : null,
                  st.available && x.runnable && x.template ? h("div", { style: { marginTop: "4px" } }, h("button", { class: "small", type: "button", onclick: () => onTry(t.id) }, "Try it")) : null,
                ),
              );
            }),
          ),
        ),
      ),
    ),
  );
}

function scratchPad(list, initial) {
  const runnable = list.filter((x) => x.runnable);
  if (!runnable.length) return null;
  const select = h("select", { "aria-label": "Tool" }, runnable.map((x) => h("option", { value: x.tool.id }, `${x.tool.name}${x.status && x.status.available ? "" : " (not installed)"}`)));
  const file = h("input", { type: "text", style: { width: "220px" }, "aria-label": "File name" });
  const ed = editor("", { rows: 16 });
  const out = h("div");
  const loadTemplate = async () => {
    try {
      const t = await api.get(`/api/tools/template/${select.value}`);
      file.value = t.file;
      ed.set(t.text);
    } catch (e) {
      file.value = `input.${(runnable.find((x) => x.tool.id === select.value) || {}).tool?.extension || "txt"}`;
      ed.set("");
    }
  };
  const run = async () => {
    mount(out, loading(`Running ${select.value}`));
    try {
      const r = await api.post("/api/tools/run", { tool: select.value, files: [{ name: file.value, content: ed.get() }], main: file.value, timeout_secs: 300 });
      const ok = r.verdict === "verified";
      mount(
        out,
        h(
          "div",
          { class: "stack" },
          h("div", { class: `notice ${ok ? "ok" : r.verdict === "falsified" ? "bad" : "warn"}` }, `${r.tool}: ${r.verdict}`, r.timed_out ? " (timed out)" : "", ` in ${r.duration_ms} ms`, h("div", { class: "small mono muted" }, r.command.join(" "))),
          r.items.length ? h("table", null, h("tbody", null, r.items.map((i) => h("tr", null, h("td", null, i.name), h("td", null, badge(i.status, i.status === "verified" ? "ok" : i.status === "falsified" ? "bad" : "warn")), h("td", { class: "small" }, i.detail))))) : null,
          r.stdout ? h("details", { open: !ok }, h("summary", { class: "small" }, "output"), h("pre", null, r.stdout.slice(0, 20000))) : null,
          r.stderr ? h("details", { open: !ok }, h("summary", { class: "small" }, "errors"), h("pre", null, r.stderr.slice(0, 20000))) : null,
        ),
      );
    } catch (e) {
      mount(out, errorBox(e));
    }
  };
  select.addEventListener("change", loadTemplate);
  if (initial) select.value = initial;
  loadTemplate();
  const box = h(
    "div",
    { class: "card", style: { marginTop: "18px" } },
    h("h3", null, "Scratchpad"),
    h("p", { class: "muted small" }, "Runs the tool in a fresh temporary directory with a time limit. Kurt only accepts these requests from its own pages on this machine."),
    h("div", { class: "row", style: { marginBottom: "8px" } }, select, file, h("button", { class: "primary", type: "button", onclick: run }, "Run")),
    ed,
    h("div", { style: { marginTop: "10px" } }, out),
  );
  if (initial) setTimeout(() => box.scrollIntoView({ behavior: "smooth" }), 50);
  return box;
}
