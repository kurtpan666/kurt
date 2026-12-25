import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { Renderer, lex, type BibItem } from "./render";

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

test("a label names the statement it stands in", () => {
  const src = "\\newtheorem{construction}{Construction}\\begin{construction}\\label{con}Let $G$ be.\\begin{enumerate}\\item\\label{one} a\\item b\\end{enumerate}\\label{late}\\end{construction}";
  const r = new Renderer().render(src);
  assert.deepEqual(["con", "one", "late"].map((l) => r.labels.get(l)?.text), ["Construction 1", "Item 1", "Construction 1"]);
  // Footnotes are counted as they are read.
  const notes = new Renderer().render("A\\footnote{first}\\begin{itemize}\\item B\\footnote{second}\\end{itemize}").blocks.map((b) => b.html).join("");
  assert.match(notes, /<sup>1<\/sup> first.*<sup>2<\/sup> second/);
});

test("citations as they are printed", () => {
  const cite = (src: string, bib: BibItem[]) => {
    const html = new Renderer().render(src, bib).blocks.map((b) => b.html).join("\n");
    return html.replace(/<[^>]+>/g, "");
  };
  const naor = { key: "Naor:bits", who: "Naor", year: "1991", text: "Moni Naor. Bit commitment." };
  const gm = { key: "gm", who: "Goldwasser and Micali", year: "1984", text: "Goldwasser and Micali. Probabilistic encryption." };
  const letters = [{ ...gm, label: "GM84" }, { ...naor, label: "Nao91" }];
  assert.equal(cite("\\cite{Naor:bits, gm}", letters), "[Nao91, GM84]");
  assert.equal(cite("\\cite[Thm.~3]{gm}", letters), "[GM84, Thm.\u00a03]");
  assert.equal(cite("\\citep[see][p. 3]{gm}", letters), "[see GM84, p. 3]");
  assert.equal(cite("\\citet{gm} and \\citeauthor{gm}, \\citeyear{gm}", letters), "Goldwasser and Micali [GM84] and Goldwasser and Micali, 1984");
  const names = [{ ...naor, label: "Naor, 1991" }];
  assert.equal(cite("\\citet{Naor:bits}, \\citep{Naor:bits}", names), "Naor [1991], [Naor, 1991]");
  // Not looked up yet, and not to be found.
  assert.equal(cite("\\cite{new}", letters), "[new]");
  const html = (bib: BibItem[]) => new Renderer().render("\\cite{new}\\bibliography{x}", bib).blocks.map((b) => b.html).join("");
  assert.doesNotMatch(html(letters), /missing/);
  assert.match(html([{ key: "new", text: "", missing: true }]), /class="cite missing"/);
  // The list stands in the order the style gives it, each behind its label.
  assert.match(cite("\\bibliography{x}", letters), /^References\[GM84\] Goldwasser.*\[Nao91\] Moni/);
  assert.match(cite("\\bibliography{x}", names), /^ReferencesMoni Naor/);
  const own = "\\cite{b}\\begin{thebibliography}{9}\\bibitem{a} A.\\bibitem{b} B.\\end{thebibliography}";
  assert.equal(cite(own, [{ key: "a", label: "1", text: "A." }, { key: "b", label: "2", text: "B." }]), "[2]\nReferences[1] A.[2] B.");
});

test("the box of a proof stands on its last line", () => {
  const html = (s: string) => new Renderer().render(s).blocks.map((b) => b.html).join("");
  assert.match(html("\\begin{proof}\nOne.\n\nTwo.\n\\end{proof}"), /Two\.\s*<span class="qed">□<\/span><\/p><\/div>$/);
  assert.match(html("\\begin{proof}\nAs\n\\[ a = b \\]\n\\end{proof}"), /<\/div><span class="qed">□<\/span><\/div>$/);
});

test("what follows a formula stays on its line", () => {
  const html = (s: string) => new Renderer().render(s).blocks.map((b) => b.html).join("");
  const text = (s: string) => html(s).replace(/<[^>]+>/g, "");
  assert.equal(text("Take $r$, so \\(k\\)-wise, and $P$'s."), "Take r, so k-wise, and P’s.");
  assert.match(html("Take $r$, so"), /class="mord">,(<\/span>)+ so/);
  assert.equal(text("$a$ , $b$--$c$ $d$"), "a , b–c d");
  assert.equal(text("($x$) \\emph{$y$}. $z$"), "(x) y. z");
  assert.equal(text("$\\frac$, so"), "\\frac, so", "a formula being typed is shown as it is");
});

test("a link leads to the web, or to a file beside the paper", () => {
  const one = (s: string) => new Renderer().render(s).blocks.map((b) => b.html).join("");
  const web = (to: string, shown: string) => `<p><a href="${to}" target="_blank" rel="noreferrer">${shown}</a></p>`;
  assert.equal(one("\\href{https://a.org/a\\%20b\\_c\\#d}{x}"), web("https://a.org/a%20b_c#d", "x"));
  assert.equal(one("\\url{https://a.org/a\\_b}"), web("https://a.org/a_b", "https://a.org/a_b"));
  assert.equal(one("\\href{www.a.org}{x}"), web("https://www.a.org", "x"));
  assert.equal(one("\\doi{10.1/x_y}"), web("https://doi.org/10.1/x_y", "10.1/x_y"));
  const file = (name: string, page: string, shown: string) => `<a class="file" data-file="${name}"${page}>${shown}</a>`;
  assert.equal(one("\\href{run:notes/b.tex}{x}"), `<p>${file("notes/b.tex", "", "x")}</p>`);
  // As an explanation points into its paper: the page is optional.
  const paper = "\\DeclareRobustCommand{\\paper}[2][1]{\\href[page=#1]{a \\& b.pdf}{#2}}";
  const [lemma, theorem] = [file("a &amp; b.pdf", ' data-page="7"', "Lemma 5"), file("a &amp; b.pdf", ' data-page="1"', "Theorem 1")];
  assert.equal(one(`${paper}By \\paper[7]{Lemma 5} and \\paper{Theorem 1}.`), `<p>By ${lemma} and ${theorem}.</p>`);
  // Nothing in a paper starts something else.
  for (const to of ["javascript:alert(1)", "x-apple.systempreferences:a", "#a", ""]) assert.equal(one(`\\href{${to}}{x}`), "<p>x</p>");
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
