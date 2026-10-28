// Kernel-checked proofs: steps, verification status, sources, the
// derivation graph and export to proof assistants.

import { api, badge, codeBlock, download, h, loading, modal, mount, refLink, shortDigest, toast } from "./ui.js";
import { graphView } from "./graph.js";

function why(step, steps) {
  switch (step.by) {
    case "axiom":
      return step.cite && step.cite.length ? ["fact, ", step.cite.map((c, i) => [i ? ", " : "", refLink(c)])] : "fact";
    case "hypothesis":
      return "hypothesis";
    case "builtin":
      return "built-in";
    case "rule":
      return [h("span", { class: "mono" }, step.name), step.from && step.from.length ? ` from ${step.from.map((i) => i + 1).join(", ")}` : ""];
    default:
      return step.by;
  }
}

/** One proof (kurt_kb::reason::Proof). */
export function proofView(p, { compact = false } = {}) {
  const steps = p.steps || [];
  const verified = p.verified
    ? badge("kernel-checked", "ok", `The trusted kernel re-checked this certificate. Certificate digest ${p.kernel ? p.kernel.digest : ""}`)
    : badge("not verified", "bad", p.error || "");
  const conditional = p.conditional ? badge("uses hypotheses", "hyp", "The derivation depends on the assumptions you made.") : null;
  const goalText = steps.length ? steps[steps.length - 1].text : p.pretty;

  const list = h(
    "ol",
    { class: "proof-steps" },
    steps.map((st, i) =>
      h(
        "li",
        { class: `${i === steps.length - 1 ? "goal" : ""} ${st.by === "hypothesis" ? "hyp" : ""}`, title: st.note || "" },
        h("span", { class: "n" }, `${i + 1}`),
        h("span", { class: "txt" }, st.text, h("span", { class: "atom" }, st.atom)),
        h("span", { class: "why" }, why(st, steps)),
      ),
    ),
  );
  const graphBox = h("div", { class: "hidden", style: { padding: "0 14px 12px" } });
  let graphLoaded = false;
  const toggleGraph = async () => {
    graphBox.classList.toggle("hidden");
    if (graphLoaded) return;
    graphLoaded = true;
    mount(graphBox, loading("Laying out the derivation"));
    try {
      const g = await api.post("/api/proof/graph", { certificate: p.certificate });
      const height = Math.min(520, Math.max(220, g.layout.height + 40));
      mount(
        graphBox,
        graphView({
          nodes: g.nodes,
          edges: g.layout.edges.map((e) => ({ from: e.from, to: e.to })),
          layout: g.layout,
          height,
          nodeClass: (n) => `proofnode ${n.by} ${n.goal ? "goal" : ""}`,
          title: (n) => `${n.index}. ${n.label}\n${n.text}${n.name ? `\n(${n.by} ${n.name})` : ""}`,
        }),
      );
    } catch (e) {
      mount(graphBox, h("div", { class: "notice bad" }, e.message));
    }
  };

  const exportTo = async (target) => {
    try {
      const r = await api.post("/api/proof/export", { certificate: p.certificate, target });
      const out = h("div", { class: "stack" });
      const run = h("button", { type: "button" }, `Check with ${r.tool}`);
      run.addEventListener("click", async () => {
        run.disabled = true;
        run.textContent = `Running ${r.tool}...`;
        try {
          const res = await api.post("/api/proof/run", { certificate: p.certificate, target });
          out.append(
            h(
              "div",
              { class: `notice ${res.verdict === "verified" ? "ok" : "bad"}` },
              `${res.tool}: ${res.verdict} in ${res.duration_ms} ms`,
              res.stderr || res.stdout ? h("pre", { style: { marginTop: "8px" } }, (res.stdout + res.stderr).slice(0, 4000)) : null,
            ),
          );
        } catch (e) {
          out.append(h("div", { class: "notice warn" }, e.message));
        } finally {
          run.disabled = false;
          run.textContent = `Check with ${r.tool}`;
        }
      });
      out.append(
        h("p", { class: "muted" }, `The derivation as a ${r.tool} file: the facts and rules it uses become axioms, and each line becomes a step that ${r.tool}'s own kernel checks independently of Kurt.`),
        codeBlock(r.text, { name: r.file_name, actions: [run] }),
      );
      modal(`Certificate in ${r.tool}`, out);
    } catch (e) {
      toast(e.message, "bad");
    }
  };

  const alts = (p.alternatives || []).length;
  const altBox = h("div", { class: "hidden", style: { padding: "0 14px 12px" } });
  if (alts) {
    altBox.append(h("p", { class: "muted small" }, "Independent derivations of the same statement, each checked by the kernel:"));
    for (const a of p.alternatives) altBox.append(proofView({ ...a, alternatives: [] }, { compact: true }));
  }

  const head = h(
    "div",
    { class: "proof-head" },
    h("div", { class: "grow" }, compact ? null : h("div", { class: "proof-goal" }, goalText), h("div", { class: "row", style: { marginTop: compact ? 0 : "4px" } }, verified, conditional, p.kernel ? h("span", { class: "digest", title: p.kernel.digest }, `certificate ${shortDigest(p.kernel.digest)}`) : null, p.kernel ? h("span", { class: "muted small" }, `${p.kernel.lines} lines, depth ${p.kernel.depth}`) : null)),
  );
  const foot = h(
    "div",
    { class: "proof-foot" },
    h("button", { class: "small", type: "button", onclick: toggleGraph }, "Derivation graph"),
    alts ? h("button", { class: "small", type: "button", onclick: () => altBox.classList.toggle("hidden") }, `${alts} other ${alts === 1 ? "derivation" : "derivations"}`) : null,
    h("span", { class: "muted small", style: { marginLeft: "6px" } }, "Export:"),
    ["coq", "lean", "isabelle"].map((t) => h("button", { class: "small ghost", type: "button", onclick: () => exportTo(t) }, { coq: "Coq", lean: "Lean 4", isabelle: "Isabelle" }[t])),
    h("button", { class: "small ghost", type: "button", onclick: () => download("certificate.json", JSON.stringify(p.certificate, null, 2), "application/json") }, "JSON"),
    p.error ? h("span", { class: "small", style: { color: "var(--bad)" } }, p.error) : null,
  );
  return h("div", { class: "proof" }, head, list, graphBox, altBox, foot);
}

/** The "why not" explanation of a failed query (kurt_logic::WhyNot). */
export function whyNotView(w) {
  if (!w) return null;
  const attempts = w.attempts || [];
  const near = w.near_misses || [];
  return h(
    "div",
    { class: "card" },
    h("h3", null, "Why Kurt cannot derive it"),
    h(
      "p",
      { class: "muted" },
      "Each rule that could conclude the statement, how far its premises could be met, and the premise that blocked it. Nothing here is known to be false: it is not derivable from the knowledge base and your assumptions.",
    ),
    attempts.length
      ? h(
          "table",
          null,
          h("thead", null, h("tr", null, h("th", null, "Rule"), h("th", null, "Premises met"), h("th", null, "Blocked at"))),
          h(
            "tbody",
            null,
            attempts.map((a) =>
              h(
                "tr",
                null,
                h("td", { class: "mono" }, a.rule),
                h("td", null, a.satisfied.length ? a.satisfied.map((x) => h("div", { class: "mono small" }, x)) : h("span", { class: "muted" }, "none"), h("div", { class: "muted small" }, `${a.progress} of ${a.body_len}`)),
                h("td", { class: "mono small" }, a.blocked_at),
              ),
            ),
          ),
        )
      : h("p", null, "No rule of the knowledge base concludes a statement of this form."),
    near.length
      ? h("div", { style: { marginTop: "10px" } }, h("h4", null, "Related facts that do hold"), h("div", { class: "chips" }, near.map((n) => h("span", { class: "chip plain mono" }, n))))
      : null,
  );
}
