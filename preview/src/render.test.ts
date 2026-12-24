import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { Renderer, lex } from "./render";

const paper = readFileSync(new URL("../../examples/desk/paper.tex", import.meta.url).pathname, "utf8");

test("tokens cover the source", () => {
  const toks = lex(paper);
  let at = 0;
  for (const t of toks) {
    assert.ok(t.a >= at);
    at = t.b;
  }
});

test("the example paper renders with numbers and references", () => {
  const r = new Renderer().render(paper, [{ key: "HILL99", text: "Håstad et al." }]);
  const html = r.blocks.map((b) => b.html).join("\n");
  assert.match(html, /<h1>Commitments from Pseudorandomness,<br> and a Suspicious Encryption Scheme<\/h1>/);
  assert.match(html, /<span class="num">3<\/span>Naor’?'?s Commitment/);
  assert.match(html, /Definition 2\.1 <span class="thm-name">\(One-way function\)/);
  assert.match(html, /Lemma 2\.4\./);
  assert.match(html, /Theorem 4\.1\./);
  assert.match(html, /<a class="ref" data-line="\d+">Theorem 3\.2<\/a>/);
  assert.match(html, /class="katex/);
  assert.match(html, /data-cite="HILL99"/);
  assert.ok(!html.includes("??"), "every reference resolves");
  assert.ok(!html.includes("math-error"));
  assert.ok(!html.includes("katex-error"), html.match(/katex-error[^>]*>[^<]*/)?.[0]);
  assert.equal(r.labels.get("eq:prg")?.text, "Equation 1");
  const titles = r.outline.filter((o) => o.kind === "section").map((o) => `${o.number} ${o.title}`);
  assert.deepEqual(titles.slice(0, 3), ["1 Introduction", "2 Preliminaries", "3 Naor's Commitment"]);
  // Blocks know their source lines.
  const thm = r.blocks.find((b) => b.html.includes("data-stmt") && b.html.includes("Theorem 3.2"))!;
  assert.match(paper.split("\n")[thm.line - 1], /\\begin\{theorem\}\\label\{thm:naor\}/);
});

test("the box of a proof stands on its last line", () => {
  const html = (s: string) => new Renderer().render(s).blocks.map((b) => b.html).join("");
  assert.match(html("\\begin{proof}\nOne.\n\nTwo.\n\\end{proof}"), /Two\.\s*<span class="qed">□<\/span><\/p><\/div>$/);
  assert.match(html("\\begin{proof}\nAs\n\\[ a = b \\]\n\\end{proof}"), /<\/div><span class="qed">□<\/span><\/div>$/);
});

test("small things", () => {
  const r = new Renderer();
  const one = (s: string) => r.render(s).blocks.map((b) => b.html).join("");
  assert.equal(one("G\\\"odel and Erd\\H{o}s --- ``hi''"), "<p>Gödel and Erdős — “hi”</p>");
  assert.equal(one("\\newcommand{\\owf}{one-way function}An \\owf s."), "<p>An one-way functions.</p>");
  assert.match(one("\\begin{itemize}\\item a \\item b\\end{itemize}"), /<ul><li><p[^>]*>a<\/p><\/li><li><p[^>]*>b<\/p><\/li><\/ul>/);
  assert.match(one("\\begin{align}a&=b\\label{x}\\\\c&=d\\end{align} see \\eqref{x}"), /\(1\)<\/a>/);
  assert.match(one("\\begin{tabular}{cc}a & b \\\\ c & d\\end{tabular}"), /<tr><td>a<\/td><td>b<\/td><\/tr><tr><td>c<\/td><td>d<\/td><\/tr>/);
});
