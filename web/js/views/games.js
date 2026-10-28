// Games: game-hopping proofs in the .hop language, checked exactly.

import { api, h, mount, loading, errorBox, badge, codeBlock, editor, store, empty, toast } from "../ui.js";

const NEGL = { negligible: ["negligible", "ok"], conditional: ["negligible under sub-exponential hardness", "warn"], not_negligible: ["not negligible", "bad"] };

export async function render(main) {
  const ed = editor(store.get("gamesSource", ""), { rows: 26, onInput: (v) => store.set("gamesSource", v) });
  const out = h("div", null, empty("Write or load a proof, then check it."));
  const examples = h("select", { "aria-label": "Examples" }, h("option", { value: "" }, "Examples"));
  let list = [];

  const check = async () => {
    mount(out, loading("Checking"));
    try {
      const r = await api.post("/api/games/check", { source: ed.get() });
      mount(out, h("div", { class: "stack" }, r.reports.map(reportView)));
    } catch (e) {
      if (e.line) ed.markError(e.line);
      mount(out, errorBox(e));
    }
  };

  mount(
    main,
    h(
      "div",
      { class: "page-head" },
      h(
        "div",
        null,
        h("h1", null, "Games"),
        h(
          "p",
          { class: "lede" },
          "A game-hopping proof lists games, the hops between them and how each hop is justified. Kurt chains the hops, adds the bounds exactly, checks the claimed bound, decides whether the advantage is negligible and why, evaluates concrete security, and writes an EasyCrypt skeleton in which each hop is a lemma left to prove.",
        ),
      ),
    ),
    h(
      "div",
      { class: "grid2" },
      h("div", null, h("div", { class: "row", style: { marginBottom: "8px" } }, examples, h("button", { class: "primary", type: "button", onclick: check }, "Check"), h("span", { class: "muted small" }, "Ctrl+Enter")), ed),
      out,
    ),
  );
  ed.textarea.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) check();
  });
  try {
    list = await api.get("/api/games/examples");
    for (const x of list) examples.append(h("option", { value: x.name }, x.name.replace(/\.hop$/, "").replace(/_/g, " ")));
  } catch (e) {}
  examples.addEventListener("change", () => {
    const x = list.find((y) => y.name === examples.value);
    if (x) {
      ed.set(x.source);
      store.set("gamesSource", x.source);
      check();
    }
    examples.value = "";
  });
  const draft = store.get("gamesDraft", null);
  if (draft) {
    store.set("gamesDraft", null);
    ed.set(draft);
    store.set("gamesSource", draft);
    toast("Loaded the draft from the paper");
  } else if (!ed.get().trim() && list.length) {
    ed.set(list[0].source);
    store.set("gamesSource", list[0].source);
  }
  if (ed.get().trim()) check();
}

function reportView(r) {
  const [nl, nk] = NEGL[r.negligibility] || [r.negligibility, ""];
  const stepFor = (from, to) => r.steps.find((s) => s.from === from && s.to === to);
  const chain = h("div", { class: "chain" });
  r.chain.forEach((g, i) => {
    if (i) {
      const s = stepFor(r.chain[i - 1], g);
      chain.append(h("div", { class: "hop", title: s ? s.comment || "" : "" }, h("span", null, s ? s.justification : ""), h("span", { class: "arrow" }, "→"), h("span", { class: "mono" }, s ? s.bound : "")));
    }
    const decl = r.games.find((x) => x.id === g);
    chain.append(h("div", { class: "game", title: decl ? decl.description : "" }, h("b", null, g)));
  });
  const concrete = r.concrete;
  return h(
    "div",
    { class: "card" },
    h("div", { class: "spread" }, h("h3", { style: { margin: 0 } }, r.title || r.name), badge(nl, nk)),
    h("div", { class: "muted small" }, `adversary ${r.adversary}, security parameter ${r.security}`, r.assumptions.length ? `, assuming ${r.assumptions.join(", ")}` : ""),
    chain,
    h("dl", { class: "kv" }, h("dt", null, "Advantage ≤"), h("dd", { class: "mono" }, r.derived), h("dt", null, "Last game"), h("dd", { class: "mono" }, r.final_term ?? ""), r.factor !== "1" ? [h("dt", null, "Factor"), h("dd", { class: "mono" }, r.factor)] : null),
    r.claim
      ? h(
          "div",
          { class: `notice ${r.claim.holds ? "ok" : "bad"}`, style: { margin: "10px 0" } },
          r.claim.holds ? "The claimed bound " : "The claimed bound ",
          h("code", null, r.claim.claim),
          r.claim.holds ? ` follows (${r.claim.method}).` : ` does not follow from the hops (${r.claim.method}).`,
          r.claim.residual ? h("div", { class: "small" }, "Missing: ", h("code", null, r.claim.residual)) : null,
        )
      : null,
    h(
      "table",
      null,
      h("thead", null, h("tr", null, h("th", null, "Term"), h("th", null, "Negligible?"), h("th", null, "Why"))),
      h("tbody", null, r.terms.map((t) => h("tr", null, h("td", { class: "mono" }, t.term), h("td", null, badge(...(NEGL[t.negligibility] || [t.negligibility, ""]))), h("td", { class: "small" }, t.reason)))),
    ),
    concrete
      ? h(
          "div",
          { style: { marginTop: "12px" } },
          h("h4", null, `Concrete security: ${concrete.security_bits.toFixed(1)} bits`),
          h("div", { class: "small muted" }, concrete.assignments.map(([k, v]) => `${k} = ${v}`).join(", ")),
          h(
            "div",
            { class: "bars", style: { marginTop: "6px" } },
            concrete.terms.map(([t, l]) => {
              const width = Math.max(2, Math.min(100, 100 * (1 - Math.max(0, -l) / Math.max(1, concrete.security_bits * 1.6))));
              return h("div", { class: "bar" }, h("div", { class: "track" }, h("div", { class: "fill", style: { width: `${width}%` } }), h("span", { class: "lbl mono" }, t)), h("span", { class: "num" }, `2^${l.toFixed(1)}`));
            }),
          ),
        )
      : null,
    r.warnings.map((w) => h("div", { class: "notice warn small", style: { marginTop: "8px" } }, w)),
    h("details", { style: { marginTop: "12px" } }, h("summary", null, "EasyCrypt skeleton"), codeBlock(r.easycrypt, { name: `${r.name}.ec`, actions: [runButton("easycrypt", `${r.name}.ec`, r.easycrypt)] })),
    r.smtlib ? h("details", null, h("summary", null, "SMT-LIB check of the claimed bound"), codeBlock(r.smtlib, { name: `${r.name}.smt2`, actions: [runButton("z3", `${r.name}.smt2`, r.smtlib), runButton("cvc5", `${r.name}.smt2`, r.smtlib)] })) : null,
  );
}

export function runButton(tool, name, text, onResult) {
  const b = h("button", { class: "small", type: "button" }, `Run ${tool}`);
  b.addEventListener("click", async () => {
    b.disabled = true;
    const label = b.textContent;
    b.textContent = `Running ${tool}...`;
    try {
      const r = await api.post("/api/tools/run", { tool, files: [{ name, content: text }], main: name, timeout_secs: 300 });
      const ok = r.verdict === "verified";
      toast(`${tool}: ${r.verdict} (${r.duration_ms} ms)`, ok ? "" : "bad");
      if (onResult) onResult(r);
      else b.after(h("div", { class: `notice ${ok ? "ok" : "warn"} small`, style: { marginTop: "6px" } }, `${tool}: ${r.verdict}`, r.items && r.items.length ? h("ul", null, r.items.map((i) => h("li", null, `${i.name}: ${i.status}`))) : null, !ok ? h("pre", null, (r.stdout + r.stderr).slice(0, 3000)) : null));
    } catch (e) {
      toast(e.message, "bad");
    } finally {
      b.disabled = false;
      b.textContent = label;
    }
  });
  return b;
}
