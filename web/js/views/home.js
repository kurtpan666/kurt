// Overview: what Kurt is, the state of its knowledge, and where to start.

import { api, h, mount, loading, shortDigest, plural, ago } from "../ui.js";
import { refreshStatus } from "../app.js";

const EXAMPLES = [
  "Does iO plus one-way functions give public-key encryption?",
  "Can we build public-key encryption from one-way functions?",
  "If NP ⊆ BPP, does the polynomial hierarchy collapse?",
  "Is Groth16 post-quantum?",
  "What follows from LWE?",
  "If P = NP, which worlds remain?",
];

export async function render(main) {
  mount(main, loading("Loading"));
  const st = (await refreshStatus()) || {};
  const kb = st.kb || {};
  const q = h("input", { type: "text", placeholder: "Ask about primitives, assumptions, constructions or complexity classes", "aria-label": "Question" });
  const go = (text) => {
    location.hash = `#/ask?q=${encodeURIComponent(text)}`;
  };
  q.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && q.value.trim()) go(q.value.trim());
  });
  const last = st.corpus && st.corpus.last_sync;
  const corpusLine = last
    ? last.error
      ? h("div", { class: "notice warn small" }, `Last sync ${ago(last.at)}: ${last.error}`)
      : h("div", { class: "muted small" }, `Last sync ${ago(last.at)}: ${last.received} papers from ${last.source}`)
    : h("div", { class: "muted small" }, "Not synced yet. The bibliography of the knowledge base is loaded.");

  mount(
    main,
    h(
      "section",
      { class: "hero" },
      h("h1", null, "Kurt"),
      h(
        "p",
        { class: "tag" },
        "A research assistant for provable cryptography and complexity theory. Its answers are derivations from a curated knowledge base, and each derivation is a certificate that a small trusted kernel re-checks before you see it.",
      ),
      h("div", { class: "askbox", style: { marginTop: "18px" } }, q, h("button", { class: "primary", type: "button", onclick: () => q.value.trim() && go(q.value.trim()) }, "Ask")),
      h("div", { class: "examples" }, EXAMPLES.map((x) => h("button", { type: "button", onclick: () => go(x) }, x))),
    ),
    h(
      "div",
      { class: "cards", style: { marginTop: "26px" } },
      h(
        "a",
        { class: "card", href: "#/concepts", style: { color: "inherit", textDecoration: "none" } },
        h("div", { class: "muted small" }, "Knowledge base"),
        h("div", { class: "big" }, kb.concepts ?? "..."),
        h("div", null, "concepts"),
        h("div", { class: "muted small", style: { marginTop: "6px" } }, `${kb.facts ?? 0} facts, ${kb.rules ?? 0} rules, ${kb.derived ?? 0} derived statements, ${kb.references ?? 0} references`),
        h("div", { class: "digest", style: { marginTop: "4px" } }, `theory ${shortDigest(kb.digest)}`),
      ),
      h(
        "a",
        { class: "card", href: "#/corpus", style: { color: "inherit", textDecoration: "none" } },
        h("div", { class: "muted small" }, "Corpus"),
        h("div", { class: "big" }, st.corpus ? st.corpus.papers : "..."),
        h("div", null, "papers"),
        h("div", { style: { marginTop: "6px" } }, corpusLine),
      ),
      h(
        "a",
        { class: "card", href: "#/papers", style: { color: "inherit", textDecoration: "none" } },
        h("div", { class: "muted small" }, "Papers read"),
        h("div", { class: "big" }, st.papers ?? 0),
        h("div", null, "analysed PDFs"),
        h("div", { class: "muted small", style: { marginTop: "6px" } }, st.pdftotext ? "Text extraction: pdftotext (poppler)" : "Text extraction: built-in PDF parser"),
      ),
      h(
        "a",
        { class: "card", href: "#/tools", style: { color: "inherit", textDecoration: "none" } },
        h("div", { class: "muted small" }, "Formal tools"),
        h("div", { class: "big" }, st.tools_available ?? "?"),
        h("div", null, "installed"),
        h("div", { class: "muted small", style: { marginTop: "6px" } }, "EasyCrypt, CryptoVerif, ProVerif, Tamarin, Squirrel, Coq, Lean, Isabelle, F*, Z3, cvc5 and more"),
      ),
    ),
    h(
      "div",
      { class: "grid2", style: { marginTop: "26px" } },
      h(
        "div",
        { class: "card" },
        h("h3", null, "How Kurt reasons"),
        h(
          "p",
          null,
          "The knowledge base states results from the literature as facts in Kurt Logic, a Horn-clause language: black-box constructions and separations, inclusions between complexity classes, conditional collapses, barriers, and what each construction is based on. Every fact cites its source.",
        ),
        h(
          "p",
          null,
          "A question becomes a query. The engine derives the answer and records a certificate: a numbered derivation whose every line is a fact, an assumption you made, or a rule applied to earlier lines. The kernel checks the certificate against the theory, identified by its SHA-256 digest, and the certificate can be exported to Coq, Lean 4 or Isabelle/HOL for an independent check.",
        ),
        h("p", { class: "muted small" }, "Named after Kurt Gödel, as Claude is named after Claude Shannon."),
      ),
      h(
        "div",
        { class: "card" },
        h("h3", null, "Start here"),
        h(
          "ul",
          null,
          h("li", null, h("a", { href: "#/primitives" }, "The map of primitives"), ": what implies what, which separations block which constructions, and how the picture changes under assumptions."),
          h("li", null, h("a", { href: "#/complexity" }, "Complexity classes"), ": the inclusion diagram and Impagliazzo's worlds, for instance assuming P = NP or that graph isomorphism were NP-complete."),
          h("li", null, h("a", { href: "#/papers" }, "Read a paper"), ": drop a PDF to see its structure, the concepts and claims it contains, how the claims stand against the knowledge base, and directions for extending it."),
          h("li", null, h("a", { href: "#/corpus" }, "The corpus"), ": papers from news.snark.express and the bibliography, searchable by concept."),
          h("li", null, h("a", { href: "#/games" }, "Game-hopping proofs"), " checked exactly, and ", h("a", { href: "#/protocols" }, "protocols"), " compiled to ProVerif, Tamarin and Verifpal (try the Needham-Schroeder example)."),
        ),
      ),
    ),
  );
}
