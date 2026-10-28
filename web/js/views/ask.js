// Ask: questions in English or Kurt Logic, answered with checked proofs.

import { api, h, mount, loading, errorBox, conceptLink, badge, empty } from "../ui.js";
import { assumeBar, getHypotheses, status } from "../state.js";
import { proofView, whyNotView } from "../proof.js";

const EXAMPLES = [
  ["Does OWF imply PKE?", "Implication, with the black-box separation that blocks it"],
  ["Does iO plus one-way functions give public-key encryption?", "A joint construction"],
  ["What follows from LWE?", "Consequences"],
  ["How do we construct collision-resistant hash functions?", "Constructions"],
  ["If NP ⊆ BPP, does the polynomial hierarchy collapse?", "A conditional collapse"],
  ["Is Groth16 post-quantum?", "Quantum attacks"],
  ["Which barriers constrain P vs NP?", "Barriers"],
  ["implies_bb(owf, X)", "A Kurt Logic query"],
];

function bindingView(answer) {
  const entries = Object.entries(answer.bindings || {});
  if (!entries.length) return h("div", { class: "bindings" }, "Yes.");
  return h(
    "div",
    { class: "bindings" },
    entries.map(([v, b], i) => [i ? ", " : "", h("span", { class: "mono muted" }, `${v} = `), /^[a-z][a-z0-9_]*$/.test(b.term) ? conceptLink(b.term, b.label) : b.label]),
  );
}

export async function render(main, _params, query) {
  const input = h("input", { type: "text", placeholder: "Ask in English, or write a Kurt Logic query such as implies(owf, X)", "aria-label": "Question" });
  const out = h("div", { style: { marginTop: "18px" } });
  const bar = assumeBar();

  const run = async (text) => {
    if (!text.trim()) return;
    input.value = text;
    history.replaceState(null, "", `#/ask?q=${encodeURIComponent(text)}`);
    mount(out, loading("Deriving and checking certificates"));
    try {
      const r = await api.post("/api/ask", { question: text, hypotheses: getHypotheses(), limit: 60 });
      mount(out, await answerView(r));
    } catch (e) {
      mount(out, errorBox(e));
    }
  };
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") run(input.value);
  });

  mount(
    main,
    h(
      "div",
      { class: "page-head" },
      h("div", null, h("h1", null, "Ask"), h("p", { class: "lede" }, "Questions are translated into Kurt Logic queries; the translation is shown so you can check it. Answers are derivations whose certificates the kernel has re-checked.")),
    ),
    h("div", { class: "askbox" }, input, h("button", { class: "primary", type: "button", onclick: () => run(input.value) }, "Ask")),
    h("div", { style: { marginTop: "10px" } }, bar),
    h("div", { class: "examples" }, EXAMPLES.map(([q, t]) => h("button", { type: "button", title: t, onclick: () => run(q) }, q))),
    out,
  );
  if (status.value && status.value.oracle) {
    const oracleOut = h("div");
    const btn = h("button", { type: "button" }, "Propose queries with Claude");
    btn.addEventListener("click", async () => {
      if (!input.value.trim()) return;
      btn.disabled = true;
      mount(oracleOut, loading(`Asking ${status.value.oracle.model}, then checking every proposal`));
      try {
        const r = await api.post("/api/oracle", { question: input.value });
        mount(
          oracleOut,
          h(
            "div",
            { class: "stack", style: { marginTop: "10px" } },
            r.results.map((x) =>
              h(
                "div",
                { class: "card tight" },
                h("div", { class: "row" }, badge({ verified: "kernel-checked answers", not_derivable: "not derivable", invalid: "invalid query", unverified: "unverified" }[x.status] || x.status, x.status === "verified" ? "ok" : x.status === "invalid" ? "bad" : "warn"), h("code", null, x.proposal.query), x.proposal.hypotheses.map((hh) => h("span", { class: "chip plain mono" }, hh))),
                h("p", { class: "small muted", style: { margin: "6px 0" } }, "Proposal (not trusted): ", x.proposal.rationale),
                x.status === "verified" ? h("button", { class: "small", type: "button", onclick: () => run(x.proposal.query) }, "Show the answers") : x.error ? h("div", { class: "small" }, x.error) : null,
              ),
            ),
            r.missing_concepts.length ? h("div", { class: "notice small" }, "Concepts the knowledge base lacks: ", r.missing_concepts.join(", ")) : null,
          ),
        );
      } catch (e) {
        mount(oracleOut, errorBox(e));
      } finally {
        btn.disabled = false;
      }
    });
    out.before(h("div", { class: "card", style: { marginTop: "12px" } }, h("div", { class: "spread" }, h("div", { class: "small muted" }, "Optional: a language model proposes Kurt Logic queries for open-ended questions. Its proposals are never trusted; each one is run and only kernel-checked answers count."), btn), oracleOut));
  }
  const q = query.get("q");
  if (q) run(q);
  else mount(out, empty("Ask something, or pick an example above."));
  return () => bar.dispose();
}

async function answerView(r) {
  const it = r.interpretation || {};
  const resp = r.response;
  const head = h(
    "div",
    { class: "card" },
    h("div", { class: "reading" }, it.reading || ""),
    r.query ? h("div", { class: "row" }, h("span", { class: "muted small" }, "Query"), h("code", null, r.query)) : null,
    r.hypotheses && r.hypotheses.length ? h("div", { class: "row", style: { marginTop: "6px" } }, h("span", { class: "muted small" }, "Assuming"), r.hypotheses.map((x) => h("span", { class: "chip", style: { background: "var(--hyp-soft)", color: "var(--hyp)" } }, x))) : null,
  );
  if (!resp) {
    return h("div", null, head, h("div", { class: "notice warn", style: { marginTop: "12px" } }, "Kurt could not turn this into a query. Try naming the primitives or classes involved, or write the query directly, e.g. implies(owf, prf)."));
  }
  const parts = [head];
  if (resp.contradictions && resp.contradictions.length) {
    parts.push(
      h(
        "div",
        { class: "card" },
        h("h3", null, "Your assumptions contradict the knowledge base"),
        h("p", { class: "muted" }, "Everything follows from a contradiction, so the answers below should be read with care. Each contradiction is itself a checked derivation:"),
        resp.contradictions.map((p) => proofView(p)),
      ),
    );
  }
  if (!resp.answers.length) {
    parts.push(h("div", { class: "notice", style: { marginTop: "14px" } }, "Not derivable."));
    // For an implication, look for a separation that rules it out.
    const m = (r.query || "").match(/^implies(?:_bb)?\(\s*([a-z0-9_]+)\s*,\s*([a-z0-9_]+)\s*\)$/);
    if (m) {
      try {
        const sep = await api.post("/api/ask", { question: `bb_separated(${m[1]}, ${m[2]})`, hypotheses: r.hypotheses || [] });
        if (sep.response && sep.response.answers.length) {
          parts.push(
            h(
              "div",
              { class: "card" },
              h("h3", null, "There is a black-box separation"),
              h("p", { class: "muted" }, "No construction of this kind can treat the primitive as a black box. Non-black-box techniques are not ruled out."),
              sep.response.answers[0].proofs.map((p) => proofView(p)),
            ),
          );
        }
      } catch (e) {}
    }
    const w = whyNotView(resp.why_not);
    if (w) parts.push(w);
    return h("div", { class: "stack" }, parts);
  }
  parts.push(
    h(
      "div",
      { class: "card" },
      h(
        "div",
        { class: "spread" },
        h("h3", null, resp.answers.length === 1 ? "Answer" : `${resp.answers.length} answers${resp.truncated ? " (more exist)" : ""}`),
        h("span", { class: "muted small" }, `${resp.facts} statements derived in ${resp.elapsed_ms.toFixed(1)} ms`),
      ),
      resp.answers.map((a) => h("div", { class: "answer" }, bindingView(a), a.proofs.map((p) => proofView(p)))),
    ),
  );
  return h("div", { class: "stack" }, parts);
}
