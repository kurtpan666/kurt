// LaTeX to HTML, fast enough to run on every keystroke.
//
// The document is cut into top-level blocks (paragraphs, headings,
// environments), each carrying the source lines it came from, so that the
// preview can patch only what changed and jump between source and output.
// Mathematics goes through KaTeX with the document's own macros.

import katex from "katex";
import { esc } from "./esc";

export type Kind = "cmd" | "open" | "close" | "lb" | "rb" | "math" | "dmath" | "comment" | "verb" | "par" | "text";
export interface Tok {
  k: Kind;
  s: string;
  a: number;
  b: number;
}

const VERB = ["verbatim", "verbatim*", "lstlisting", "minted", "comment", "Verbatim", "alltt"];

export function lex(src: string): Tok[] {
  const out: Tok[] = [];
  const n = src.length;
  let i = 0;
  let inline = false;
  const push = (k: Kind, s: string, a: number, b: number) => out.push({ k, s, a, b });
  while (i < n) {
    const c = src[i];
    const a = i;
    if (c === "\\") {
      const m = /^\\([a-zA-Z@]+\*?|[^])/.exec(src.slice(i, i + 40));
      const name = m ? m[1] : "";
      i += 1 + name.length;
      push("cmd", name, a, i);
      if (name === "verb" || name === "verb*") {
        const d = src[i];
        const e = src.indexOf(d, i + 1);
        const end = e < 0 ? n : e;
        push("verb", src.slice(i + 1, end), i, Math.min(end + 1, n));
        i = Math.min(end + 1, n);
      } else if (name === "begin") {
        const g = /^\s*\{([^{}\\\n]*)\}/.exec(src.slice(i, i + 60));
        if (g && VERB.includes(g[1])) {
          const open = i + g[0].indexOf("{");
          push("open", "{", open, open + 1);
          push("text", g[1], open + 1, open + 1 + g[1].length);
          push("close", "}", open + 1 + g[1].length, i + g[0].length);
          i += g[0].length;
          const stop = src.indexOf(`\\end{${g[1]}}`, i);
          const e = stop < 0 ? n : stop;
          push("verb", src.slice(i, e), i, e);
          i = e;
        }
      }
    } else if (c === "{") push("open", c, a, ++i);
    else if (c === "}") push("close", c, a, ++i);
    else if (c === "[") push("lb", c, a, ++i);
    else if (c === "]") push("rb", c, a, ++i);
    else if (c === "$") {
      if (!inline && src[i + 1] === "$") {
        i += 2;
        push("dmath", "$$", a, i);
      } else {
        inline = !inline;
        push("math", "$", a, ++i);
      }
    } else if (c === "%") {
      let j = src.indexOf("\n", i);
      if (j < 0) j = n;
      push("comment", src.slice(i, j), a, j);
      i = j;
      if (i < n) {
        i++;
        while (i < n && (src[i] === " " || src[i] === "\t")) i++;
        if (src[i] === "\n") {
          let k = i;
          while (k < n && /\s/.test(src[k])) k++;
          push("par", "", i, k);
          inline = false;
          i = k;
        }
      }
    } else {
      let j = i;
      let par = -1;
      while (j < n) {
        const d = src[j];
        if (d === "\\" || d === "{" || d === "}" || d === "[" || d === "]" || d === "$" || d === "%") break;
        if (d === "\n") {
          let k = j + 1;
          while (k < n && (src[k] === " " || src[k] === "\t" || src[k] === "\r")) k++;
          if (src[k] === "\n") {
            par = j;
            break;
          }
        }
        j++;
      }
      if (par >= 0) {
        if (par > i) push("text", src.slice(i, par), i, par);
        let k = par;
        while (k < n && /\s/.test(src[k])) k++;
        push("par", "", par, k);
        inline = false;
        i = k;
      } else {
        push("text", src.slice(i, j), i, j);
        i = j;
      }
    }
  }
  return out;
}

export interface Block {
  html: string;
  /** 1-based source lines. */
  line: number;
  end: number;
}

export interface OutlineItem {
  level: number;
  number: string;
  title: string;
  line: number;
  kind: "section" | "statement";
}

export interface BibItem {
  key: string;
  /** What stands for the work in print: "HILL99", "4" or "Naor, 1991". */
  label?: string;
  /** Its authors as a sentence names them. */
  who?: string;
  year?: string;
  text: string;
  url?: string;
  /** Cited, and not in the bibliography. */
  missing?: boolean;
}

export interface RenderResult {
  blocks: Block[];
  outline: OutlineItem[];
  labels: Map<string, { text: string; line: number }>;
  macros: Record<string, string>;
  title: string;
}

interface Thm {
  title: string;
  counter: string;
  numbered: boolean;
  style: string;
}

const THM_DEFAULT: Record<string, string> = {
  theorem: "Theorem", thm: "Theorem", lemma: "Lemma", lem: "Lemma", definition: "Definition", defn: "Definition",
  corollary: "Corollary", cor: "Corollary", proposition: "Proposition", prop: "Proposition", claim: "Claim",
  conjecture: "Conjecture", assumption: "Assumption", construction: "Construction", remark: "Remark",
  example: "Example", fact: "Fact", observation: "Observation", notation: "Notation", problem: "Problem",
  protocol: "Protocol", game: "Game", experiment: "Experiment", hybrid: "Hybrid",
};
const UPRIGHT = /^(definition|remark|example|construction|notation|protocol|game|experiment|problem|assumption|hybrid)$/i;
const MATH_ENVS = /^(equation|align|gather|multline|eqnarray|flalign|alignat|displaymath|math)\*?$/;
const SECTIONS: Record<string, number> = { part: 0, chapter: 0, section: 1, subsection: 2, subsubsection: 3, paragraph: 4, subparagraph: 4 };

/** Macros of the cryptocode package and common habits, used unless the document defines them. */
const CRYPTO_MACROS: Record<string, string> = {
  "\\secpar": "\\lambda", "\\secparam": "1^\\lambda", "\\negl": "\\mathsf{negl}", "\\poly": "\\mathsf{poly}",
  "\\adv": "\\mathcal{A}", "\\bdv": "\\mathcal{B}", "\\ddv": "\\mathcal{D}", "\\advantage": "\\mathsf{Adv}^{#1}_{#2}",
  "\\pk": "\\mathsf{pk}", "\\sk": "\\mathsf{sk}", "\\vk": "\\mathsf{vk}", "\\kgen": "\\mathsf{KGen}", "\\enc": "\\mathsf{Enc}",
  "\\dec": "\\mathsf{Dec}", "\\sign": "\\mathsf{Sign}", "\\verify": "\\mathsf{Vfy}", "\\bin": "\\{0,1\\}", "\\bit": "\\{0,1\\}",
  "\\sample": "\\mathrel{\\leftarrow\\!\\!\\tiny\\$}", "\\getsr": "\\mathrel{\\leftarrow\\!\\!\\tiny\\$}", "\\concat": "\\|",
  "\\prob": "\\Pr\\left[#1\\right]", "\\NN": "\\mathbb{N}", "\\ZZ": "\\mathbb{Z}", "\\FF": "\\mathbb{F}", "\\GG": "\\mathbb{G}",
  "\\pcreturn": "\\mathbf{return}\\ ", "\\pcif": "\\mathbf{if}\\ ", "\\pcthen": "\\ \\mathbf{then}\\ ", "\\pcelse": "\\mathbf{else}\\ ",
  "\\pcfor": "\\mathbf{for}\\ ", "\\pcdo": "\\ \\mathbf{do}\\ ", "\\pcind": "\\quad", "\\pcwhile": "\\mathbf{while}\\ ",
  "\\pcassert": "\\mathbf{assert}\\ ", "\\pcabort": "\\mathbf{abort}", "\\pcparse": "\\mathbf{parse}\\ ", "\\pcfi": "\\mathbf{fi}",
  "\\colon": ":", "\\coloneqq": "\\mathrel{:=}", "\\Cref": "\\text{#1}", "\\cref": "\\text{#1}", "\\xspace": "",
};

const SYMBOLS: Record<string, string> = {
  "&": "&amp;", "%": "%", "$": "$", "#": "#", "_": "_", "{": "{", "}": "}", ",": " ", ";": " ", ":": " ", " ": " ", "!": "", "-": "",
  "/": "", "@": "", quad: " ", qquad: "  ", ldots: "…", dots: "…", textellipsis: "…", S: "§", P: "¶", copyright: "©",
  LaTeX: "L<span class='tex-a'>a</span>T<span class='tex-e'>e</span>X", TeX: "T<span class='tex-e'>e</span>X",
  textbackslash: "\\", ss: "ß", o: "ø", O: "Ø", aa: "å", AA: "Å", ae: "æ", AE: "Æ", l: "ł", L: "Ł", i: "ı",
  textendash: "–", textemdash: "—", dag: "†", ddag: "‡", checkmark: "✓", textbar: "|", textless: "&lt;", textgreater: "&gt;",
  textasciitilde: "~", textasciicircum: "^", noindent: "", indent: "", smallskip: "", medskip: "", bigskip: "", newpage: "",
  clearpage: "", centering: "", sloppy: "", protect: "", relax: "", maketitle: "", tableofcontents: "", appendix: "",
  hfill: " ", vfill: "", par: "", nobreak: "", qed: "", qedhere: "", frenchspacing: "", raggedright: "", balance: "",
  small: "", footnotesize: "", scriptsize: "", tiny: "", large: "", Large: "", LARGE: "", huge: "", Huge: "", normalsize: "",
  bfseries: "", itshape: "", rmfamily: "", sffamily: "", ttfamily: "", scshape: "", normalfont: "", hline: "", toprule: "",
  midrule: "", bottomrule: "", xspace: "", and: " · ",
};

const ACCENTS: Record<string, string> = { "'": "́", "`": "̀", "^": "̂", '"': "̈", "~": "̃", c: "̧", v: "̌", H: "̋", u: "̆", r: "̊", ".": "̇", "=": "̄", k: "̨" };

const FONT: Record<string, string> = {
  textbf: "b", textit: "i", emph: "em", textsc: "span class='sc'", texttt: "code", textsf: "span class='sf'", underline: "u",
  textrm: "span", textup: "span", textnormal: "span", mbox: "span class='nw'", text: "span", textsl: "i", uline: "u", textmd: "span",
  sout: "s", st: "s", textsuperscript: "sup", textsubscript: "sub", hl: "mark", fbox: "span class='fbox'",
};

const DROP_ARGS: Record<string, number> = {
  label: 1, index: 1, vspace: 1, hspace: 1, color: 1, pagestyle: 1, thispagestyle: 1, bibliographystyle: 1, setlength: 2,
  addtolength: 2, setcounter: 2, addtocounter: 2, hypersetup: 1, usepackage: 1, documentclass: 1, theoremstyle: 1,
  numberwithin: 2, thanks: 1, inst: 1, email: 1, institute: 1, date: 1, keywords: 1, captionsetup: 1, phantom: 1,
  input: 1, include: 1, nocite: 1, graphicspath: 1, definecolor: 3, pcalgostyle: 1, tikzset: 1, orcidID: 1, vphantom: 1,
  DeclareMathOperator: 2, newtheorem: 2, title: 1, author: 1, linespread: 1, addbibresource: 1, rule: 2, todo: 1,
};

const mathCache = new Map<string, string>();

/** An address as hyperref reads it: `\\%` stands for `%`. */
const address = (s: string) => s.trim().replace(/\\([%#_&~{}$])/g, "$1");

/** What leads to a page of the web, or to a file beside the paper, which Kurt
 *  opens itself. A paper is the work of strangers: other addresses, which
 *  could start something, are no links. */
function link(to: string, html: string, page?: string): string {
  const web = /^www\./i.test(to) ? `https://${to}` : to.replace(/^doi:\s*/i, "https://doi.org/");
  if (/^(https?:\/\/|mailto:)/i.test(web)) return `<a href="${esc(web)}" target="_blank" rel="noreferrer">${html}</a>`;
  const file = to.replace(/^(?:file|run):/i, "");
  if (!file || /^(?:[a-z][a-z0-9+.-]*:|\/\/|#)/i.test(file)) return html;
  return `<a class="file" data-file="${esc(file)}"${page ? ` data-page="${page}"` : ""}>${html}</a>`;
}

export class Renderer {
  private src = "";
  private toks: Tok[] = [];
  private lineStarts: number[] = [];
  private macros: Record<string, string> = {};
  /** Commands with `n` arguments; `first` is what an optional first one is
   *  without being given. */
  private textMacros = new Map<string, { n: number; body: string; first?: string }>();
  private macroKey = "";
  private thms = new Map<string, Thm>();
  private within = new Map<string, number>();
  private counters = new Map<string, number>();
  private sec = [0, 0, 0];
  private appendix = false;
  private eq = 0;
  private fig = 0;
  private tab = 0;
  private foot: string[] = [];
  private labels = new Map<string, { text: string; line: number }>();
  private outline: OutlineItem[] = [];
  private current = "";
  private style = "plain";
  private bib: BibItem[] = [];
  private cites = new Map<string, BibItem>();
  title = "";
  private author = "";
  private dateText = "";

  render(src: string, bib: BibItem[] = []): RenderResult {
    this.src = src;
    this.toks = lex(src);
    this.lineStarts = [0];
    for (let i = 0; i < src.length; i++) if (src.charCodeAt(i) === 10) this.lineStarts.push(i + 1);
    this.macros = { ...CRYPTO_MACROS };
    this.textMacros.clear();
    this.thms.clear();
    this.within.clear();
    this.counters.clear();
    this.sec = [0, 0, 0];
    this.appendix = false;
    this.eq = this.fig = this.tab = 0;
    this.foot = [];
    this.labels.clear();
    this.outline = [];
    this.current = "";
    this.style = "plain";
    this.bib = bib;
    this.cites.clear();
    for (const b of bib) this.cites.set(b.key, b);
    this.title = this.author = this.dateText = "";

    const T = this.toks;
    let start = 0;
    let end = T.length;
    for (let i = 0; i < T.length; i++) {
      if (T[i].k === "cmd" && (T[i].s === "begin" || T[i].s === "end")) {
        const g = this.group(i + 1);
        if (g && this.text(g[0], g[1]).trim() === "document") {
          if (T[i].s === "begin") start = g[2];
          else {
            end = i;
            break;
          }
        }
      }
    }
    this.preamble(0, start > 0 ? start : T.length);
    this.macroKey = JSON.stringify(this.macros);
    const blocks: Block[] = [];
    this.blocks(start, end, blocks);
    if (this.foot.length) {
      blocks.push({ html: `<div class="footnotes">${this.foot.map((f, i) => `<p><sup>${i + 1}</sup> ${f}</p>`).join("")}</div>`, line: this.line(src.length), end: this.line(src.length) });
    }
    // References are resolved once every label is known.
    const fix = (s: string) =>
      s.replace(/\u0001(\w*):([^\u0001]*)\u0001/g, (_, cmd: string, name: string) => {
        const l = this.labels.get(name);
        if (!l) return `<span class="ref missing" title="undefined label ${esc(name)}">??</span>`;
        const short = l.text.replace(/^[A-Za-z]+ /, "");
        const shown = cmd === "eqref" ? `(${short})` : /^[cC]ref|autoref|vref/.test(cmd) ? l.text : short;
        return `<a class="ref" data-line="${l.line}">${esc(shown)}</a>`;
      });
    for (const b of blocks) b.html = fix(b.html);
    return { blocks, outline: this.outline, labels: this.labels, macros: this.macros, title: this.title };
  }

  // ---------------------------------------------------------------- helpers

  private line(off: number): number {
    let lo = 0;
    let hi = this.lineStarts.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (this.lineStarts[mid] <= off) lo = mid;
      else hi = mid - 1;
    }
    return lo + 1;
  }

  private blank(i: number): number {
    const T = this.toks;
    while (i < T.length && (T[i].k === "comment" || (T[i].k === "text" && !T[i].s.trim()))) i++;
    return i;
  }

  private close(open: number): number {
    const T = this.toks;
    let d = 0;
    for (let k = open; k < T.length; k++) {
      if (T[k].k === "open") d++;
      else if (T[k].k === "close" && --d === 0) return k;
    }
    return T.length;
  }

  /** `{...}` at i: [first, end (exclusive), next]. */
  private group(i: number): [number, number, number] | null {
    i = this.blank(i);
    if (this.toks[i]?.k !== "open") return null;
    const c = this.close(i);
    return [i + 1, c, Math.min(c + 1, this.toks.length)];
  }

  private opt(i: number): [number, number, number] | null {
    const T = this.toks;
    i = this.blank(i);
    if (T[i]?.k !== "lb") return null;
    let d = 0;
    for (let k = i + 1; k < T.length; k++) {
      if (T[k].k === "open") d++;
      else if (T[k].k === "close") {
        if (d-- === 0) return null;
      } else if (T[k].k === "rb" && d === 0) return [i + 1, k, k + 1];
      else if (T[k].k === "par") return null;
    }
    return null;
  }

  private text(a: number, b: number): string {
    if (a >= b) return "";
    return this.src.slice(this.toks[a].a, this.toks[b - 1].b);
  }

  private envEnd(from: number, end: number, name: string): number {
    const T = this.toks;
    let d = 0;
    for (let k = from; k < end; k++) {
      if (T[k].k === "cmd" && (T[k].s === "begin" || T[k].s === "end")) {
        const g = this.group(k + 1);
        if (g && this.text(g[0], g[1]).trim() === name) {
          if (T[k].s === "begin") d++;
          else if (d-- === 0) return k;
        }
      }
    }
    return end;
  }

  // --------------------------------------------------------------- preamble

  private preamble(a: number, b: number): void {
    const T = this.toks;
    for (let i = a; i < b; i++) {
      if (T[i].k !== "cmd") continue;
      const next = this.definition(i);
      if (next > i) i = next - 1;
    }
  }

  /** Handles a definition at i; returns the index after it, or i. */
  private definition(i: number): number {
    const T = this.toks;
    const name = T[i].s.replace(/\*$/, "");
    if (/^(newcommand|renewcommand|providecommand|DeclareRobustCommand)$/.test(name)) {
      let k = this.blank(i + 1);
      let macro = "";
      const g = this.group(k);
      if (g) {
        macro = this.text(g[0], g[1]).trim();
        k = g[2];
      } else if (T[k]?.k === "cmd") {
        macro = "\\" + T[k].s;
        k++;
      }
      let n = 0;
      let first: string | undefined;
      const o = this.opt(k);
      if (o) {
        n = parseInt(this.text(o[0], o[1]), 10) || 0;
        k = o[2];
        const d = this.opt(k);
        if (d) {
          first = this.text(d[0], d[1]);
          k = d[2];
        }
      }
      const body = this.group(k);
      if (macro.startsWith("\\") && body) {
        const text = this.text(body[0], body[1]);
        this.macros[macro] = text;
        this.textMacros.set(macro.slice(1), { n, body: text, first });
        return body[2];
      }
    } else if (name === "def" || name === "gdef") {
      const m = T[i + 1];
      if (m?.k === "cmd") {
        let k = i + 2;
        let n = 0;
        while (k < T.length && T[k].k === "text") {
          n = Math.max(n, (T[k].s.match(/#/g) || []).length);
          k++;
        }
        const body = this.group(k);
        if (body) {
          const text = this.text(body[0], body[1]);
          this.macros["\\" + m.s] = text;
          this.textMacros.set(m.s, { n, body: text });
          return body[2];
        }
      }
    } else if (name === "DeclareMathOperator") {
      const g = this.group(i + 1);
      const body = g && this.group(g[2]);
      if (g && body) {
        const star = T[i].s.endsWith("*") ? "*" : "";
        this.macros[this.text(g[0], g[1]).trim()] = `\\operatorname${star}{${this.text(body[0], body[1])}}`;
        return body[2];
      }
    } else if (name === "DeclarePairedDelimiter") {
      const g = this.group(i + 1);
      const l = g && this.group(g[2]);
      const r = l && this.group(l[2]);
      if (g && l && r) {
        this.macros[this.text(g[0], g[1]).trim()] = `\\left${this.text(l[0], l[1])} #1 \\right${this.text(r[0], r[1])}`;
        return r[2];
      }
    } else if (name === "newtheorem" || name === "spnewtheorem") {
      const env = this.group(i + 1);
      if (env) {
        const shared = this.opt(env[2]);
        const title = this.group(shared ? shared[2] : env[2]);
        if (title) {
          const w = this.opt(title[2]);
          const envName = this.text(env[0], env[1]).trim();
          const sharedName = shared ? this.text(shared[0], shared[1]).trim() : "";
          const counter = sharedName ? this.thms.get(sharedName)?.counter ?? sharedName : envName;
          if (w) {
            const lv = SECTIONS[this.text(w[0], w[1]).trim()];
            if (lv) this.within.set(counter, lv);
          }
          this.thms.set(envName, { title: this.inline(title[0], title[1]), counter, numbered: !T[i].s.endsWith("*"), style: this.style });
          return w ? w[2] : title[2];
        }
      }
    } else if (name === "theoremstyle") {
      const g = this.group(i + 1);
      if (g) {
        this.style = this.text(g[0], g[1]).trim();
        return g[2];
      }
    } else if (name === "title" || name === "author" || name === "date") {
      const o = this.opt(i + 1);
      const g = this.group(o ? o[2] : i + 1);
      if (g) {
        const html = this.inline(g[0], g[1]);
        if (name === "title") this.title = html;
        else if (name === "author") this.author = this.author ? `${this.author} · ${html}` : html;
        else this.dateText = html;
        return g[2];
      }
    } else if (name === "numberwithin") {
      const g = this.group(i + 1);
      const w = g && this.group(g[2]);
      if (g && w) {
        const lv = SECTIONS[this.text(w[0], w[1]).trim()];
        if (lv) this.within.set(this.text(g[0], g[1]).trim(), lv);
        return w[2];
      }
    }
    return i;
  }

  // ------------------------------------------------------------------ blocks

  private secNumber(level: number): string {
    const parts: string[] = [];
    for (let k = 0; k < Math.min(level, 3); k++) {
      if (!this.sec[k] && k > 0) break;
      parts.push(k === 0 && this.appendix ? String.fromCharCode(64 + this.sec[0]) : String(this.sec[k]));
    }
    return this.sec[0] ? parts.join(".") : "";
  }

  private blocks(a: number, b: number, out: Block[]): void {
    const T = this.toks;
    let i = a;
    let pStart = -1;
    const flush = (end: number) => {
      if (pStart < 0) return;
      const html = this.inline(pStart, end).trim();
      if (html) out.push({ html: `<p>${html}</p>`, line: this.line(T[pStart].a), end: this.line(T[Math.max(pStart, end - 1)].b) });
      pStart = -1;
    };
    const block = (html: string, from: number, to: number) => {
      if (html) out.push({ html, line: this.line(T[from].a), end: this.line(T[Math.min(to, T.length) - 1].b) });
    };
    while (i < b) {
      const t = T[i];
      if (t.k === "par") {
        flush(i);
        i++;
        continue;
      }
      if (t.k === "dmath" || (t.k === "cmd" && t.s === "[")) {
        flush(i);
        const closer = t.k === "dmath" ? (x: Tok) => x.k === "dmath" : (x: Tok) => x.k === "cmd" && x.s === "]";
        let j = i + 1;
        while (j < b && !closer(T[j])) j++;
        block(`<div class="math">${this.math(this.text(i + 1, j), true)}</div>`, i, j + 1);
        i = j + 1;
        continue;
      }
      if (t.k === "cmd") {
        const bare = t.s.replace(/\*$/, "");
        const d = this.definition(i);
        if (d > i) {
          if (pStart < 0) {
            i = d;
            continue;
          }
          // Inside a paragraph the definition is skipped by `inline`.
        }
        if (bare in SECTIONS) {
          flush(i);
          const level = SECTIONS[bare];
          const o = this.opt(i + 1);
          const g = this.group(o ? o[2] : i + 1);
          if (g) {
            const numbered = !t.s.endsWith("*") && level >= 1 && level <= 3;
            let number = "";
            if (numbered) {
              this.sec[level - 1]++;
              for (let k = level; k < 3; k++) this.sec[k] = 0;
              for (const [c, w] of this.within) if (w >= level) this.counters.set(c, 0);
              if ((this.within.get("equation") ?? 0) >= level) this.eq = 0;
              number = this.secNumber(level);
              this.current = `${this.appendix ? "Appendix" : "Section"} ${number}`;
            }
            const title = this.inline(g[0], g[1]);
            const line = this.line(t.a);
            this.outline.push({ level, number, title: title.replace(/<[^>]+>/g, ""), line, kind: "section" });
            this.anchor = { text: this.current, line };
            const tag = level <= 1 ? "h2" : level === 2 ? "h3" : level === 3 ? "h4" : "h5";
            block(`<${tag}>${number ? `<span class="num">${number}</span>` : ""}${title}</${tag}>`, i, g[2]);
            i = g[2];
            continue;
          }
        }
        if (bare === "maketitle") {
          flush(i);
          block(this.titleBlock(), i, i + 1);
          i++;
          continue;
        }
        if (bare === "appendix") {
          this.appendix = true;
          this.sec = [0, 0, 0];
          i++;
          continue;
        }
        if (bare === "bibliography" || bare === "printbibliography") {
          flush(i);
          const g = bare === "bibliography" ? this.group(i + 1) : null;
          const next = g ? g[2] : i + 1;
          block(this.bibliography(), i, next);
          i = next;
          continue;
        }
        if (bare === "begin") {
          const g = this.group(i + 1);
          if (g) {
            const env = this.text(g[0], g[1]).trim();
            const stop = this.envEnd(g[2], b, env);
            const after = this.group(stop + 1)?.[2] ?? Math.min(stop + 1, b);
            // First the text before it: its labels and footnotes come first.
            flush(i);
            block(this.environment(env, g[2], stop, i), i, Math.max(after, i + 1));
            i = Math.max(after, i + 1);
            continue;
          }
        }
      }
      if (pStart < 0 && !(t.k === "text" && !t.s.trim()) && t.k !== "comment") pStart = i;
      i++;
    }
    flush(b);
  }

  private anchor: { text: string; line: number } = { text: "", line: 1 };

  private titleBlock(): string {
    if (!this.title) return "";
    return `<header class="title"><h1>${this.title}</h1>${this.author ? `<div class="authors">${this.author}</div>` : ""}${this.dateText ? `<div class="date">${this.dateText}</div>` : ""}</header>`;
  }

  private bibliography(): string {
    const items = this.bib
      .filter((b) => !b.missing)
      .map((b) => ({ key: b.key, html: `${esc(b.text)}${b.url ? ` ${link(b.url, "↗")}` : ""}` }));
    return items.length ? this.references(items) : "";
  }

  /** The list of references, each behind its label. */
  private references(items: { key: string; html: string }[]): string {
    const labels = items.map((i) => this.label(i.key));
    // Names and years stand in the entries already.
    const byName = labels.some((l) => l.includes(" "));
    const width = Math.max(...labels.map((l) => l.length)) + 2;
    const list = items.map((i, n) => `<li id="bib-${esc(i.key)}">${byName ? "" : `<span class="bibkey">[${esc(labels[n])}] </span>`}${i.html}</li>`);
    return `<section class="bib"><h2>References</h2><ul style="--w:${byName ? 2 : width}">${list.join("")}</ul></section>`;
  }

  private label(key: string): string {
    return this.cites.get(key)?.label || key;
  }

  /** `\cite` and its relatives, as they are printed. */
  private citation(cmd: string, keys: string[], notes: string[]): string {
    const link = (key: string, shown: string) => {
      const b = this.cites.get(key);
      const title = b?.missing ? `${key} is not in the bibliography` : b ? `${key}: ${b.text}` : key;
      return `<a class="cite${b?.missing ? " missing" : ""}" data-cite="${esc(key)}" title="${esc(title)}">${esc(shown)}</a>`;
    };
    const work = (key: string) => this.cites.get(key);
    if (cmd === "citeyear") return keys.map((k) => link(k, work(k)?.year || this.label(k))).join(", ");
    if (cmd === "citeauthor") return keys.map((k) => link(k, work(k)?.who || this.label(k))).join(", ");
    const [before, after] = notes.length > 1 ? notes : ["", notes[0] ?? ""];
    const wrap = (inner: string) => `<span class="cites">[${before ? before + " " : ""}${inner}${after ? ", " + after : ""}]</span>`;
    if (/^(citet|citealt|textcite)$/.test(cmd) && keys.every((k) => work(k)?.who)) {
      // Under a style with names, the label repeats them: the year is left.
      const rest = (k: string) => this.label(k).replace(`${work(k)!.who}, `, "");
      return keys.map((k) => `${esc(work(k)!.who!)} ${wrap(link(k, rest(k)))}`).join(", ");
    }
    return wrap(keys.map((k) => link(k, this.label(k))).join(", "));
  }

  private inner(a: number, b: number): string {
    const out: Block[] = [];
    this.blocks(a, b, out);
    return out.map((x) => x.html.replace(/^<(\w+)/, `<$1 data-l="${x.line}" data-e="${x.end}"`)).join("");
  }

  private environment(env: string, a: number, b: number, at: number): string {
    const T = this.toks;
    const bare = env.replace(/\*$/, "");
    const line = this.line(T[at].a);
    if (MATH_ENVS.test(env)) return `<div class="math">${this.displayEnv(env, a, b, line)}</div>`;
    let thm = this.thms.get(env) ?? this.thms.get(bare);
    let restTitle: [number, number, number] | null = null;
    if (bare === "restatable") {
      restTitle = this.opt(a);
      const k = this.group(restTitle ? restTitle[2] : a);
      const m = k && this.group(k[2]);
      if (k) {
        const name = this.text(k[0], k[1]).trim();
        thm = this.thms.get(name) ?? (THM_DEFAULT[name] ? { title: THM_DEFAULT[name], counter: name, numbered: true, style: "plain" } : undefined);
        a = m ? m[2] : k[2];
      }
    }
    if (!thm && THM_DEFAULT[bare]) thm = { title: THM_DEFAULT[bare], counter: bare, numbered: true, style: UPRIGHT.test(bare) ? "definition" : "plain" };
    if (thm) {
      const o = restTitle ?? this.opt(a);
      if (o && !restTitle) a = o[2];
      let number = "";
      if (thm.numbered && !env.endsWith("*")) {
        const c = (this.counters.get(thm.counter) ?? 0) + 1;
        this.counters.set(thm.counter, c);
        const w = this.within.get(thm.counter);
        const prefix = w ? this.secNumber(w) : "";
        number = prefix ? `${prefix}.${c}` : String(c);
      }
      const plainTitle = thm.title.replace(/<[^>]+>/g, "");
      const head = `${plainTitle}${number ? " " + number : ""}`;
      const name = o ? this.inline(o[0], o[1]) : "";
      this.outline.push({ level: 5, number, title: head + (name ? ` (${name.replace(/<[^>]+>/g, "")})` : ""), line, kind: "statement" });
      const saved = this.anchor;
      this.anchor = { text: head, line };
      const body = this.inner(a, b);
      this.anchor = saved;
      const upright = thm.style === "definition" || thm.style === "remark" || UPRIGHT.test(plainTitle);
      return `<div class="thm${upright ? " upright" : ""}" data-stmt="${line}"><span class="thm-head">${esc(head)}${name ? ` <span class="thm-name">(${name})</span>` : ""}.</span> ${body}</div>`;
    }
    switch (bare) {
      case "proof":
      case "proofsketch":
      case "IEEEproof": {
        const o = this.opt(a);
        const head = o ? this.inline(o[0], o[1]) : "Proof";
        const body = this.inner(o ? o[2] : a, b);
        const box = `<span class="qed">□</span>`;
        // On the last line of the text, as in print, if it ends with text.
        const boxed = body.endsWith("</p>") ? `${body.slice(0, -"</p>".length)}${box}</p>` : body + box;
        return `<div class="proof"><span class="proof-head">${head}.</span> ${boxed}</div>`;
      }
      case "abstract":
        return `<section class="abstract"><h6>Abstract</h6>${this.inner(a, b)}</section>`;
      case "itemize":
      case "enumerate":
      case "description":
      case "compactitem":
      case "compactenum": {
        const o = this.opt(a);
        return this.list(bare.includes("enum") ? "ol" : bare === "description" ? "dl" : "ul", o ? o[2] : a, b);
      }
      case "quote":
      case "quotation":
        return `<blockquote>${this.inner(a, b)}</blockquote>`;
      case "center":
      case "flushleft":
      case "flushright":
      case "minipage":
      case "small":
        return `<div class="${bare}">${this.inner(bare === "minipage" ? this.group(this.opt(a)?.[2] ?? a)?.[2] ?? a : a, b)}</div>`;
      case "figure":
      case "table":
      case "wrapfigure":
      case "algorithm": {
        const o = this.opt(a);
        const kind = bare === "table" ? "Table" : bare === "algorithm" ? "Algorithm" : "Figure";
        const n = kind === "Table" ? ++this.tab : ++this.fig;
        const saved = this.anchor;
        this.anchor = { text: `${kind} ${n}`, line };
        this.floatLabel = `${kind} ${n}`;
        const body = this.inner(o ? o[2] : a, b);
        this.anchor = saved;
        return `<figure>${body}</figure>`;
      }
      case "tabular":
      case "tabular*":
      case "tabularx":
      case "array": {
        let k = a;
        if (bare !== "tabular") k = this.group(k)?.[2] ?? k;
        const o = this.opt(k);
        if (o) k = o[2];
        k = this.group(k)?.[2] ?? k;
        return this.table(k, b);
      }
      case "verbatim":
      case "lstlisting":
      case "minted":
      case "Verbatim":
      case "alltt":
        return `<pre>${esc(this.text(a, b).replace(/^\n/, ""))}</pre>`;
      case "comment":
        return "";
      case "tikzpicture":
      case "tikzcd":
      case "pgfpicture":
        return `<div class="placeholder">TikZ figure · compile to see it</div>`;
      case "pseudocode":
      case "pcvstack":
      case "pchstack":
        return `<div class="pseudo">${this.pseudo(this.text(a, b))}</div>`;
      case "thebibliography": {
        const g = this.group(a);
        return this.thebib(g ? g[2] : a, b);
      }
      case "document":
        return this.inner(a, b);
      case "algorithmic":
      case "algorithmicx":
        return `<div class="algo">${this.inner(this.opt(a)?.[2] ?? a, b)}</div>`;
      default:
        return `<div class="env" data-env="${esc(env)}">${this.inner(a, b)}</div>`;
    }
  }

  private floatLabel = "";

  private list(tag: string, a: number, b: number): string {
    const T = this.toks;
    const items: string[] = [];
    const saved = this.anchor;
    let d = 0;
    let start = -1;
    let label = "";
    const close = (end: number) => {
      if (start < 0) return;
      const body = this.inner(start, end);
      items.push(tag === "dl" ? `<dt>${label}</dt><dd>${body}</dd>` : `<li${label ? ` data-label="${label.replace(/<[^>]+>/g, "")}"` : ""}>${body}</li>`);
    };
    for (let i = a; i < b; i++) {
      const t = T[i];
      if (t.k === "cmd" && t.s === "begin") d++;
      else if (t.k === "cmd" && t.s === "end") d--;
      else if (t.k === "cmd" && t.s === "item" && d === 0) {
        close(i);
        const o = this.opt(i + 1);
        label = o ? this.inline(o[0], o[1]) : "";
        start = o ? o[2] : i + 1;
        if (tag === "ol") this.anchor = { text: `Item ${items.length + 1}`, line: this.line(t.a) };
      }
    }
    close(b);
    this.anchor = saved;
    return `<${tag}>${items.join("")}</${tag}>`;
  }

  private table(a: number, b: number): string {
    // Rows end with `\\`, cells with `&`, both outside braces.
    const src = this.text(a, b).replace(/\\(hline|toprule|midrule|bottomrule|cline\{[^}]*\})/g, "");
    const rows: string[][] = [[]];
    let depth = 0;
    let cur = "";
    for (let i = 0; i < src.length; i++) {
      const c = src[i];
      if (c === "\\" && src[i + 1] === "\\" && depth === 0) {
        rows[rows.length - 1].push(cur);
        rows.push([]);
        cur = "";
        i++;
        continue;
      }
      if (c === "\\") {
        cur += c + (src[i + 1] ?? "");
        i++;
        continue;
      }
      if (c === "{") depth++;
      else if (c === "}") depth--;
      if (c === "&" && depth === 0) {
        rows[rows.length - 1].push(cur);
        cur = "";
        continue;
      }
      cur += c;
    }
    rows[rows.length - 1].push(cur);
    const body = rows
      .filter((r) => r.some((c) => c.trim()))
      .map((r) => `<tr>${r.map((c) => `<td>${this.sub(c).trim()}</td>`).join("")}</tr>`)
      .join("");
    return `<table>${body}</table>`;
  }

  private thebib(a: number, b: number): string {
    const T = this.toks;
    const items: { key: string; html: string }[] = [];
    let start = -1;
    let key = "";
    for (let i = a; i <= b; i++) {
      if (i === b || (T[i].k === "cmd" && T[i].s === "bibitem")) {
        if (start >= 0) items.push({ key, html: this.inline(start, i).trim() });
        if (i === b) break;
        const o = this.opt(i + 1);
        const g = this.group(o ? o[2] : i + 1);
        if (!g) break;
        key = this.text(g[0], g[1]).trim();
        start = g[2];
        i = g[2] - 1;
      }
    }
    return items.length ? this.references(items) : "";
  }

  /** cryptocode's pseudocode: lines of mathematics separated by `\\`. */
  private pseudo(src: string): string {
    const head = /^\s*\[[^\]]*\]/.exec(src);
    const body = head ? src.slice(head[0].length) : src;
    const proc = /\\procedure(?:\[[^\]]*\])?\s*\{((?:[^{}]|\{[^{}]*\})*)\}\s*\{([\s\S]*)\}\s*$/.exec(body);
    const title = proc ? `<div class="pseudo-title">${this.math(proc[1], false)}</div>` : "";
    const lines = (proc ? proc[2] : body)
      .split(/\\\\(?:\[[^\]]*\])?/)
      .map((l) => l.replace(/\\\\/g, "").trim())
      .filter((l) => l);
    return title + lines.map((l) => `<div class="pseudo-line">${this.math(l.replace(/\\t\b/g, "\\quad "), false)}</div>`).join("");
  }

  // -------------------------------------------------------------------- math

  math(tex: string, display: boolean): string {
    const key = (display ? "D" : "I") + this.macroKey + tex;
    const hit = mathCache.get(key);
    if (hit !== undefined) return hit;
    let html: string;
    try {
      html = katex.renderToString(tex, { displayMode: display, macros: { ...this.macros }, throwOnError: false, strict: "ignore", trust: false, output: "html" });
    } catch (e) {
      html = `<span class="math-error" title="${esc(String(e))}">${esc(tex)}</span>`;
    }
    if (mathCache.size > 6000) mathCache.clear();
    mathCache.set(key, html);
    return html;
  }

  /** Characters of the next text token that stand behind a formula already. */
  private taken = 0;

  /**
   * A formula in a line of text, the tokens from `a` to `b`, and `next` the
   * first token behind it. A comma or a hyphen that follows at once is set
   * with it: a browser would break the line between the two.
   */
  private formula(a: number, b: number, next: number, end: number): string {
    const tex = this.text(a, b);
    const after = this.toks[next];
    const tail = next < end && after.k === "text" && tex.trim() ? /^(?:[.,;:!?)]+|'s?(?![a-z'])|-(?!-))/.exec(after.s)?.[0] : undefined;
    if (tail) {
      const html = this.math(`${tex}\\text{${tail}}`, false);
      if (!/(katex|math)-error/.test(html)) {
        this.taken = tail.length;
        return html;
      }
    }
    return this.math(tex, false);
  }

  private displayEnv(env: string, a: number, b: number, line: number): string {
    let body = this.text(a, b);
    const starred = env.endsWith("*") || env === "displaymath" || env === "math";
    const bare = env.replace(/\*$/, "");
    if (bare === "alignat") body = body.replace(/^\s*\{[^}]*\}/, "");
    const rows = /^(align|gather|eqnarray|flalign|alignat)$/.test(bare);
    const within = this.within.get("equation");
    const prefix = within ? this.secNumber(within) : "";
    const tag = (row: string): string => {
      const labels = [...row.matchAll(/\\label\{([^}]*)\}/g)].map((m) => m[1]);
      let r = row.replace(/\\label\{[^}]*\}/g, "");
      if (starred || /\\(nonumber|notag)\b/.test(r)) return r.replace(/\\(nonumber|notag)\b/g, "");
      if (!r.trim()) return r;
      this.eq++;
      const n = prefix ? `${prefix}.${this.eq}` : String(this.eq);
      for (const l of labels) this.labels.set(l, { text: `Equation ${n}`, line });
      return `${r} \\tag{${n}}`;
    };
    if (rows) {
      // Split rows on top-level `\\`.
      const parts: string[] = [];
      let depth = 0;
      let cur = "";
      for (let i = 0; i < body.length; i++) {
        const c = body[i];
        if (c === "{") depth++;
        else if (c === "}") depth--;
        if (depth === 0 && c === "\\" && body[i + 1] === "\\") {
          parts.push(cur);
          cur = "";
          i++;
          continue;
        }
        cur += c;
      }
      parts.push(cur);
      body = parts.map(tag).join(" \\\\ ");
      const inner = bare === "gather" ? "gathered" : "aligned";
      if (bare === "eqnarray") body = body.replace(/&\s*([=<>]|\\[a-z]+)\s*&/g, "&$1");
      // Tags only work in the numbered environments of KaTeX.
      return this.math(`\\begin{${bare === "gather" ? "gather*" : "align*"}}${body}\\end{${bare === "gather" ? "gather*" : "align*"}}`, true) || inner;
    }
    return this.math(tag(body), true);
  }

  // ------------------------------------------------------------------ inline

  private expand(name: string, i: number): [string, number] | null {
    const m = this.textMacros.get(name);
    if (!m) return null;
    const args: string[] = [];
    let k = i;
    if (m.first !== undefined) {
      const o = this.opt(k);
      args.push(o ? this.text(o[0], o[1]) : m.first);
      if (o) k = o[2];
    }
    while (args.length < m.n) {
      const g = this.group(k);
      if (!g) break;
      args.push(this.text(g[0], g[1]));
      k = g[2];
    }
    return [m.body.replace(/#(\d)/g, (_, d) => args[+d - 1] ?? ""), k];
  }

  private depth = 0;

  /** Renders LaTeX given as a string (macro bodies). */
  private sub(src: string): string {
    if (this.depth > 8) return esc(src);
    const save = [this.src, this.toks, this.lineStarts] as const;
    this.depth++;
    this.src = src;
    this.toks = lex(src);
    const html = this.inline(0, this.toks.length);
    [this.src, this.toks, this.lineStarts] = save as unknown as [string, Tok[], number[]];
    this.depth--;
    return html;
  }

  inline(a: number, b: number): string {
    const T = this.toks;
    let out = "";
    let i = a;
    const end = Math.min(b, T.length);
    while (i < end) {
      const t = T[i];
      switch (t.k) {
        case "text": {
          let s = t.s.slice(this.taken);
          this.taken = 0;
          const prev = T[i - 1];
          if (i > a && prev?.k === "cmd" && /^[a-zA-Z]/.test(prev.s) && prev.b === t.a) s = s.replace(/^[ \t\n]+/, "");
          out += esc(s).replace(/---/g, "—").replace(/--/g, "–").replace(/``/g, "“").replace(/''/g, "”").replace(/~/g, " ").replace(/`/g, "‘");
          i++;
          break;
        }
        case "comment":
        case "open":
        case "close":
          i++;
          break;
        case "par":
          out += " ";
          i++;
          break;
        case "lb":
          out += "[";
          i++;
          break;
        case "rb":
          out += "]";
          i++;
          break;
        case "verb":
          out += `<code>${esc(t.s)}</code>`;
          i++;
          break;
        case "math":
        case "dmath": {
          let j = i + 1;
          while (j < end && T[j].k !== t.k && T[j].k !== "par") j++;
          out += t.k === "dmath" ? this.math(this.text(i + 1, j), true) : this.formula(i + 1, j, j + 1, end);
          i = j + 1;
          break;
        }
        case "cmd":
          [i, out] = this.command(i, end, out);
          break;
      }
    }
    return out;
  }

  private command(i: number, end: number, out: string): [number, string] {
    const T = this.toks;
    const name = T[i].s;
    const bare = name.replace(/\*$/, "");
    const d = this.definition(i);
    if (d > i) return [d, out];
    if (bare === "(" || bare === "[") {
      const closer = bare === "(" ? ")" : "]";
      let j = i + 1;
      while (j < end && !(T[j].k === "cmd" && T[j].s === closer)) j++;
      return [j + 1, out + (bare === "[" ? this.math(this.text(i + 1, j), true) : this.formula(i + 1, j, j + 1, end))];
    }
    const x = this.expand(bare, i + 1);
    if (x) return [x[1], out + this.sub(x[0])];
    if (/^(ref|eqref|cref|Cref|autoref|pageref|vref|nameref)$/.test(bare)) {
      const g = this.group(i + 1);
      if (!g) return [i + 1, out];
      const refs = this.text(g[0], g[1]).split(",").map((r) => `\u0001${bare}:${r.trim()}\u0001`);
      return [g[2], out + refs.join(", ")];
    }
    if (/^(cite|citep|citet|citealp|citealt|citeauthor|citeyear|parencite|textcite|autocite|footcite)$/.test(bare)) {
      let k = i + 1;
      const notes: string[] = [];
      for (let o = this.opt(k); o; o = this.opt(k)) {
        notes.push(this.inline(o[0], o[1]));
        k = o[2];
      }
      const g = this.group(k);
      if (!g) return [k, out];
      const keys = this.text(g[0], g[1]).split(",").map((s) => s.trim()).filter(Boolean);
      return [g[2], out + this.citation(bare, keys, notes)];
    }
    if (bare === "label") {
      const g = this.group(i + 1);
      if (g) this.labels.set(this.text(g[0], g[1]).trim(), this.anchor);
      return [g ? g[2] : i + 1, out];
    }
    if (bare === "footnote") {
      const g = this.group(i + 1);
      if (!g) return [i + 1, out];
      this.foot.push(this.inline(g[0], g[1]));
      return [g[2], `${out}<sup class="fn">${this.foot.length}</sup>`];
    }
    if (bare === "caption") {
      const o = this.opt(i + 1);
      const g = this.group(o ? o[2] : i + 1);
      if (!g) return [i + 1, out];
      return [g[2], `${out}<figcaption><b>${esc(this.floatLabel)}.</b> ${this.inline(g[0], g[1])}</figcaption>`];
    }
    if (bare === "includegraphics") {
      const o = this.opt(i + 1);
      const g = this.group(o ? o[2] : i + 1);
      if (!g) return [i + 1, out];
      const file = this.text(g[0], g[1]).trim();
      const img = /\.(png|jpe?g|gif|svg|webp)$/i.test(file)
        ? `<img alt="" data-src="${esc(file)}">`
        : `<span class="placeholder">${esc(file)}</span>`;
      return [g[2], out + img];
    }
    if (bare === "href") {
      const o = this.opt(i + 1);
      const u = this.group(o ? o[2] : i + 1);
      const g = u && this.group(u[2]);
      if (!u || !g) return [i + 1, out];
      const page = o && /(?:^|,)\s*page\s*=\s*(\d+)/.exec(this.text(o[0], o[1]));
      return [g[2], out + link(address(this.text(u[0], u[1])), this.inline(g[0], g[1]), page?.[1])];
    }
    if (bare === "url" || bare === "doi") {
      const g = this.group(i + 1);
      if (!g) return [i + 1, out];
      const u = address(this.text(g[0], g[1]));
      return [g[2], out + link(bare === "doi" ? "doi:" + u : u, esc(u))];
    }
    if (bare === "\\" || bare === "newline" || bare === "linebreak") {
      const o = bare === "\\" ? this.opt(i + 1) : null;
      return [o ? o[2] : i + 1, out + "<br>"];
    }
    if (bare === "item") return [i + 1, out + " • "];
    if (bare === "begin" || bare === "end") {
      const g = this.group(i + 1);
      if (!g) return [i + 1, out];
      if (bare === "begin") {
        const env = this.text(g[0], g[1]).trim();
        const stop = this.envEnd(g[2], end, env);
        const after = this.group(stop + 1)?.[2] ?? stop + 1;
        return [Math.max(after, i + 1), out + this.environment(env, g[2], stop, i)];
      }
      return [g[2], out];
    }
    if (bare in FONT) {
      const g = this.group(i + 1);
      if (!g) return [i + 1, out];
      const tag = FONT[bare];
      return [g[2], `${out}<${tag}>${this.inline(g[0], g[1])}</${tag.split(" ")[0]}>`];
    }
    if (bare in ACCENTS) {
      const symbol = !/^[a-zA-Z]/.test(bare);
      const k = symbol ? i + 1 : this.blank(i + 1);
      const n = T[k];
      if (n?.k === "open") {
        const c = this.close(k);
        const inner = this.text(k + 1, c).trim().replace(/^\\([ij])$/, "$1");
        return [c + 1, out + (inner ? esc(inner[0] + ACCENTS[bare]).normalize("NFC") + esc(inner.slice(1)) : symbol ? esc(bare) : "")];
      }
      if (n?.k === "text") {
        const s = symbol ? n.s : n.s.trimStart();
        if (/^\p{L}/u.test(s)) {
          const rest = s.slice(1);
          return [k + 1, out + (s[0] + ACCENTS[bare]).normalize("NFC") + esc(rest)];
        }
      }
    }
    if (bare in DROP_ARGS) {
      let k = i + 1;
      for (let o = this.opt(k); o; o = this.opt(k)) k = o[2];
      for (let n = 0; n < DROP_ARGS[bare]; n++) {
        const g = this.group(k);
        if (!g) break;
        k = g[2];
      }
      return [k, out];
    }
    if (bare in SYMBOLS) return [i + 1, out + SYMBOLS[bare]];
    if (bare in SECTIONS) {
      const g = this.group(i + 1);
      if (!g) return [i + 1, out];
      return [g[2], `${out}<b class="runin">${this.inline(g[0], g[1])}</b> `];
    }
    if (/^(ensuremath)$/.test(bare)) {
      const g = this.group(i + 1);
      if (!g) return [i + 1, out];
      return [g[2], out + this.math(this.text(g[0], g[1]), false)];
    }
    // A math macro used in text, such as \secpar: let KaTeX render it.
    if (this.macros["\\" + bare] !== undefined) return [i + 1, out + this.math("\\" + bare, false)];
    // Unknown: the name is dropped, what follows is kept.
    return [i + 1, out];
  }
}
