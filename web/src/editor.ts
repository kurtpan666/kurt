// The source editor: CodeMirror with languages for LaTeX, Kurt's own
// formats and the proof tools, LaTeX completion, and diagnostics.

import { autocompletion, closeBrackets, closeBracketsKeymap, completionKeymap, type Completion, type CompletionContext, type CompletionResult, snippetCompletion } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { HighlightStyle, StreamLanguage, bracketMatching, foldGutter, foldService, indentOnInput, syntaxHighlighting, type StreamParser } from "@codemirror/language";
import { type Diagnostic, lintGutter, setDiagnostics } from "@codemirror/lint";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { Compartment, EditorState, type Extension } from "@codemirror/state";
import { EditorView, drawSelection, highlightActiveLine, highlightActiveLineGutter, keymap, lineNumbers } from "@codemirror/view";
import { tags as tg } from "@lezer/highlight";

// ---------------------------------------------------------------- languages

const latex: StreamParser<{ math: number; verb: string }> = {
  name: "latex",
  startState: () => ({ math: 0, verb: "" }),
  token(s, st) {
    if (st.verb) {
      if (s.match(`\\end{${st.verb}}`)) {
        st.verb = "";
        return "keyword";
      }
      s.skipTo("\\end{" + st.verb + "}") || s.skipToEnd();
      return "string";
    }
    if (s.eatSpace()) return null;
    const c = s.peek();
    if (c === "%") {
      s.skipToEnd();
      return "comment";
    }
    if (c === "\\") {
      s.next();
      if (s.match(/^(begin|end)\s*\{([^}]*)\}/)) {
        const m = /\\(begin|end)\s*\{([^}]*)\}/.exec(s.current());
        if (m && m[1] === "begin" && /^(verbatim|lstlisting|minted|comment)\*?$/.test(m[2])) st.verb = m[2];
        return "keyword";
      }
      if (s.match(/^[a-zA-Z@]+\*?/)) {
        const w = s.current();
        if (/^\\(section|subsection|subsubsection|paragraph|chapter|title|author)\*?$/.test(w)) return "heading";
        if (/^\\(label|ref|eqref|cref|Cref|cite|citep|citet|autoref)\*?$/.test(w)) return "link";
        return st.math ? "atom" : "tagName";
      }
      const ch = s.next();
      if (ch === "(" || ch === "[") st.math = 1;
      else if (ch === ")" || ch === "]") st.math = 0;
      return "tagName";
    }
    if (c === "$") {
      s.next();
      s.eat("$");
      st.math = st.math ? 0 : 1;
      return "operator";
    }
    if (c === "{" || c === "}" || c === "[" || c === "]") {
      s.next();
      return "bracket";
    }
    if (st.math) {
      if (s.match(/^[0-9.]+/)) return "number";
      if (s.match(/^[\^_&=+\-<>|/*]/)) return "operator";
      s.next();
      return "variableName";
    }
    s.match(/^[^\\%${}\[\]]+/) || s.next();
    return null;
  },
};

interface Words {
  keywords: RegExp;
  types?: RegExp;
  line?: string;
  block?: [string, string];
  strings?: boolean;
}

function wordy(name: string, w: Words): StreamParser<{ block: boolean }> {
  return {
    name,
    startState: () => ({ block: false }),
    token(s, st) {
      if (st.block && w.block) {
        if (s.skipTo(w.block[1])) {
          s.match(w.block[1]);
          st.block = false;
        } else s.skipToEnd();
        return "comment";
      }
      if (s.eatSpace()) return null;
      if (w.line && s.match(w.line)) {
        s.skipToEnd();
        return "comment";
      }
      if (w.block && s.match(w.block[0])) {
        st.block = true;
        return "comment";
      }
      if (w.strings !== false && s.peek() === '"') {
        s.next();
        while (!s.eol()) {
          const ch = s.next();
          if (ch === "\\") s.next();
          else if (ch === '"') break;
        }
        return "string";
      }
      if (s.match(/^-?\d[\d.]*/)) return "number";
      if (s.match(/^[A-Za-z_][\w'.-]*/)) {
        const word = s.current();
        if (w.keywords.test(word)) return "keyword";
        if (w.types?.test(word)) return "typeName";
        return /^[A-Z]/.test(word) ? "className" : "variableName";
      }
      if (s.match(/^(->|=>|<->|<=|>=|:=|::|\|-|[=<>|&:+*/^~!-])/)) return "operator";
      s.next();
      return null;
    },
  };
}

const languages: Record<string, StreamParser<any>> = {
  tex: latex,
  sty: latex,
  cls: latex,
  bib: wordy("bibtex", { keywords: /^(article|inproceedings|book|misc|phdthesis|techreport|incollection|string)$/i, line: "%" }),
  hop: wordy("hop", { keywords: /^(proof|title|adversary|security|poly|bits|assume|game|hop|final|advantage|claim|concrete|reduction|by|times|identical|bad|statistical|bound|hybrid)$/, types: /^(Adv|Pr)$/, line: "#" }),
  anb: wordy("anb", { keywords: /^(protocol|title|roles|knows|secret|of|authenticate|on|fresh)$/, types: /^(aenc|senc|sign|pk|hash|mac|exp|h)$/, line: "#" }),
  kl: wordy("kl", { keywords: /^(holds|fails|implies|implies_bb|bb_separated|subset|not_subset|joint_implies|and|neq)$/, line: "%" }),
  v: wordy("coq", { keywords: /^(Theorem|Lemma|Proof|Qed|Defined|Definition|Fixpoint|Inductive|Record|Require|Import|Export|Section|End|Variable|Hypothesis|Axiom|Notation|forall|exists|fun|match|with|end|let|in|if|then|else|intros?|apply|rewrite|reflexivity|simpl|induction|destruct|split|assumption|auto|exact|unfold|Admitted|Module|Check|Print|Open|Scope)$/, types: /^(Prop|Type|Set|nat|bool|list)$/, block: ["(*", "*)"] }),
  lean: wordy("lean", { keywords: /^(theorem|lemma|def|structure|inductive|instance|class|namespace|end|open|import|variable|example|by|fun|match|with|let|in|if|then|else|do|have|show|from|at|intro|apply|exact|rw|simp|cases|induction|constructor|sorry|axiom|noncomputable|section|universe|where|calc|deriving|private|protected|theory)$/, types: /^(Prop|Type|Sort|Nat|Bool|List)$/, line: "--", block: ["/-", "-/"] }),
  thy: wordy("isabelle", { keywords: /^(theory|imports|begin|end|lemma|theorem|definition|fun|datatype|where|proof|qed|by|assumes|shows|fixes|have|show|from|using|then|thus|hence|apply|done|locale|context|abbreviation|primrec|and|obtain|next|case|auto|simp|blast|sorry)$/, block: ["(*", "*)"] }),
  ec: wordy("easycrypt", { keywords: /^(require|import|export|theory|end|module|type|op|pred|axiom|lemma|proof|qed|proc|var|return|if|else|while|forall|exists|fun|let|in|by|rewrite|apply|smt|auto|trivial|byequiv|byphoare|rnd|wp|sp|skip|inline|call|seq|admit|declare|clone|as|with|section|local|hoare|equiv|phoare|res|glob|abstract|realize)$/, types: /^(int|bool|real|unit|distr)$/, block: ["(*", "*)"] }),
  pv: wordy("proverif", { keywords: /^(free|type|fun|reduc|equation|query|event|process|let|in|out|new|if|then|else|forall|private|attacker|inj-event|not|channel|const|table|insert|get|phase|sync|letfun|set|noninterf|weaksecret|choice|among)$/, types: /^(bitstring|channel|bool|nat)$/, block: ["(*", "*)"] }),
  spthy: wordy("tamarin", { keywords: /^(theory|begin|end|builtins|functions|equations|rule|lemma|restriction|let|in|All|Ex|not|exists-trace|all-traces|sources|reuse|use_induction|Fr|In|Out|K|heuristic|predicates|tactic|macros)$/, line: "//", block: ["/*", "*/"] }),
  vp: wordy("verifpal", { keywords: /^(attacker|principal|knows|generates|leaks|private|public|password|queries|confidentiality|authentication|freshness|unlinkability|equivalence|phase|active|passive|precondition)$/, types: /^[A-Z_]+$/, line: "//" }),
  smt2: wordy("smtlib", { keywords: /^(assert|check-sat|declare-const|declare-fun|define-fun|set-logic|set-option|get-model|push|pop|forall|exists|let|ite|and|or|not|distinct|exit|get-value|declare-sort|define-sort)$/, types: /^(Int|Real|Bool|Array|BitVec)$/, line: ";" }),
  fst: wordy("fstar", { keywords: /^(module|open|let|rec|val|type|match|with|if|then|else|fun|assume|assert|requires|ensures|Lemma|Tot|GTot|Pure|ST|effect|in|and|begin|end|forall|exists|noeq|inline_for_extraction|private|unfold)$/, block: ["(*", "*)"], line: "//" }),
  ocv: wordy("cryptoverif", { keywords: /^(param|type|fun|const|proba|expand|equiv|query|event|process|let|in|out|new|if|then|else|find|suchthat|defined|return|foreach|do|channel|secret|forall|run|def|collision|letfun|table|insert|get|implementation)$/, block: ["(*", "*)"] }),
};
languages.cv = languages.ocv;

const highlight = HighlightStyle.define([
  { tag: tg.comment, color: "var(--muted)", fontStyle: "italic" },
  { tag: tg.keyword, color: "var(--syn-key)" },
  { tag: tg.tagName, color: "var(--syn-cmd)" },
  { tag: tg.atom, color: "var(--syn-math)" },
  { tag: tg.heading, color: "var(--ink)", fontWeight: "600" },
  { tag: tg.link, color: "var(--syn-ref)" },
  { tag: [tg.string, tg.number], color: "var(--syn-str)" },
  { tag: tg.operator, color: "var(--syn-op)" },
  { tag: tg.bracket, color: "var(--muted)" },
  { tag: [tg.typeName, tg.className], color: "var(--syn-math)" },
  { tag: tg.variableName, color: "var(--ink)" },
]);

const theme = EditorView.theme({
  "&": { height: "100%", fontSize: "13.5px", background: "transparent", color: "var(--ink)" },
  ".cm-scroller": { fontFamily: "var(--mono)", lineHeight: "1.65", overflow: "auto" },
  ".cm-content": { padding: "18px 0 40vh", caretColor: "var(--accent)" },
  ".cm-line": { padding: "0 18px 0 6px" },
  ".cm-gutters": { background: "transparent", border: "none", color: "var(--faint)" },
  ".cm-lineNumbers .cm-gutterElement": { padding: "0 6px 0 14px", minWidth: "34px", fontSize: "11.5px" },
  ".cm-activeLine": { background: "var(--line-hl)" },
  ".cm-activeLineGutter": { background: "transparent", color: "var(--ink-2)" },
  "&.cm-focused": { outline: "none" },
  ".cm-cursor": { borderLeftColor: "var(--accent)", borderLeftWidth: "1.5px" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground": { background: "var(--select)" },
  ".cm-selectionMatch": { background: "var(--match)" },
  ".cm-matchingBracket": { background: "var(--match)", outline: "none" },
  ".cm-tooltip": { background: "var(--panel)", border: "1px solid var(--rule)", borderRadius: "8px", boxShadow: "var(--shadow-2)", color: "var(--ink)", overflow: "hidden" },
  ".cm-tooltip-autocomplete ul li": { padding: "3px 10px", fontFamily: "var(--mono)", fontSize: "12.5px" },
  ".cm-tooltip-autocomplete ul li[aria-selected]": { background: "var(--accent-soft)", color: "var(--ink)" },
  ".cm-completionDetail": { color: "var(--muted)", fontStyle: "normal", marginLeft: "1em", fontFamily: "var(--sans)" },
  ".cm-panels": { background: "var(--paper-2)", color: "var(--ink)", borderColor: "var(--rule)" },
  ".cm-textfield, .cm-button": { background: "var(--panel)", border: "1px solid var(--rule)", borderRadius: "5px", color: "var(--ink)", backgroundImage: "none" },
  ".cm-foldGutter .cm-gutterElement": { color: "var(--faint)", cursor: "pointer" },
  ".cm-lintRange-error": { backgroundImage: "none", borderBottom: "1.5px wavy var(--bad)" },
  ".cm-lintRange-warning": { backgroundImage: "none", borderBottom: "1.5px wavy var(--warn)" },
  ".cm-lint-marker": { width: "8px", height: "8px" },
  ".cm-diagnostic": { fontFamily: "var(--sans)", fontSize: "12.5px", padding: "5px 10px" },
  ".cm-flash": { background: "var(--accent-soft)", transition: "background .8s" },
});

// ---------------------------------------------------------------- completion

const SNIPPETS: Completion[] = [
  ["theorem", "\\begin{theorem}\\label{thm:${name}}\n\t${}\n\\end{theorem}\n\\begin{proof}\n\t\n\\end{proof}", "theorem with proof"],
  ["lemma", "\\begin{lemma}\\label{lem:${name}}\n\t${}\n\\end{lemma}\n\\begin{proof}\n\t\n\\end{proof}", "lemma with proof"],
  ["definition", "\\begin{definition}[${name}]\\label{def:${label}}\n\t${}\n\\end{definition}", "definition"],
  ["games", "We use a sequence of games. Game $\\mathsf{G}_0$ is ${the real experiment}. In Game $\\mathsf{G}_1$ ${we replace ...}; then\n\\[\n\t|\\Pr[\\mathsf{G}_0] - \\Pr[\\mathsf{G}_1]| \\le \\mathsf{Adv}^{\\mathsf{${prf}}}(\\mathcal{B}).\n\\]", "sequence of games"],
  ["align", "\\begin{align}\n\t${} &= \\\\\n\t&= \n\\end{align}", "aligned equations"],
  ["equation", "\\begin{equation}\\label{eq:${name}}\n\t${}\n\\end{equation}", "numbered equation"],
  ["itemize", "\\begin{itemize}\n\t\\item ${}\n\\end{itemize}", "list"],
  ["enumerate", "\\begin{enumerate}\n\t\\item ${}\n\\end{enumerate}", "numbered list"],
  ["figure", "\\begin{figure}[t]\n\t\\centering\n\t${}\n\t\\caption{}\\label{fig:}\n\\end{figure}", "figure"],
].map(([label, body, detail]) => snippetCompletion(body, { label: "\\" + label, detail, type: "keyword", boost: 5 }));

const COMMANDS = "alpha beta gamma delta epsilon varepsilon lambda mu pi rho sigma tau phi varphi psi omega Gamma Delta Lambda Sigma Omega Pr mathsf mathcal mathbb mathrm mathbf textbf textit emph texttt textsc frac sqrt sum prod leq geq neq approx equiv in notin subseteq cup cap times cdot oplus otimes to gets leftarrow rightarrow Rightarrow iff mapsto forall exists infty ldots cdots label ref eqref cref Cref cite section subsection subsubsection paragraph begin end item footnote caption includegraphics input newcommand renewcommand DeclareMathOperator usepackage documentclass title author maketitle bibliography bibliographystyle left right big Big bigl bigr langle rangle lVert rVert lceil rceil lfloor rfloor overline widehat widetilde text quad qquad negl secpar adv pk sk kgen enc dec sample bin colon wedge vee neg bot top log exp min max poly".split(" ");

export interface Sources {
  labels(): { name: string; detail: string }[];
  cites(): { key: string; detail: string }[];
  macros(): string[];
  envs(): string[];
}

function texComplete(src: Sources) {
  return (ctx: CompletionContext): CompletionResult | null => {
    const before = ctx.state.sliceDoc(Math.max(0, ctx.pos - 80), ctx.pos);
    let m = /\\(?:[cC]ref|ref|eqref|autoref|vref|pageref)\{([^}]*)$/.exec(before);
    if (m) {
      const from = ctx.pos - (m[1].split(",").pop() ?? "").length;
      return { from, options: src.labels().map((l) => ({ label: l.name, detail: l.detail, type: "variable" })), validFor: /^[^},]*$/ };
    }
    m = /\\(?:cite[a-z]*|parencite|textcite|autocite)(?:\[[^\]]*\])*\{([^}]*)$/.exec(before);
    if (m) {
      const from = ctx.pos - (m[1].split(",").pop() ?? "").trimStart().length;
      return { from, options: src.cites().map((c) => ({ label: c.key, detail: c.detail, type: "text" })), validFor: /^[^},]*$/ };
    }
    m = /\\(?:begin|end)\{([^}]*)$/.exec(before);
    if (m) {
      const envs = ["theorem", "lemma", "definition", "corollary", "proposition", "claim", "proof", "construction", "remark", "equation", "align", "align*", "itemize", "enumerate", "figure", "table", "tabular", "abstract", "pseudocode", ...src.envs()];
      return { from: ctx.pos - m[1].length, options: [...new Set(envs)].map((e) => ({ label: e, type: "type" })), validFor: /^[\w*]*$/ };
    }
    const w = ctx.matchBefore(/\\[a-zA-Z@]*/);
    if (!w || (w.from === w.to && !ctx.explicit)) return null;
    const names = [...new Set([...src.macros(), ...COMMANDS])];
    return {
      from: w.from,
      options: [...SNIPPETS, ...names.map((n) => ({ label: "\\" + n, type: "function" }))],
      validFor: /^\\[a-zA-Z@]*$/,
    };
  };
}

// Fold sections and environments.
const texFold = foldService.of((state, from) => {
  const line = state.doc.lineAt(from);
  const env = /\\begin\{([^}]+)\}/.exec(line.text);
  if (env) {
    let depth = 0;
    for (let n = line.number; n <= Math.min(state.doc.lines, line.number + 3000); n++) {
      const t = state.doc.line(n).text;
      depth += (t.match(new RegExp(`\\\\begin\\{${env[1].replace(/[*]/g, "\\*")}\\}`, "g")) || []).length;
      depth -= (t.match(new RegExp(`\\\\end\\{${env[1].replace(/[*]/g, "\\*")}\\}`, "g")) || []).length;
      if (depth <= 0 && n > line.number) return { from: line.to, to: state.doc.line(n - 1).to };
    }
    return null;
  }
  const sec = /^\\(section|subsection|subsubsection)\b/.exec(line.text);
  if (sec) {
    const rank = { section: 1, subsection: 2, subsubsection: 3 }[sec[1]]!;
    let last = line.number;
    for (let n = line.number + 1; n <= state.doc.lines; n++) {
      const t = state.doc.line(n).text;
      const m = /^\\(section|subsection|subsubsection)\b/.exec(t);
      if ((m && { section: 1, subsection: 2, subsubsection: 3 }[m[1]]! <= rank) || /\\end\{document\}|\\bibliography\b/.test(t)) break;
      last = n;
    }
    return last > line.number ? { from: line.to, to: state.doc.line(last).to } : null;
  }
  return null;
});

// -------------------------------------------------------------------- editor

export interface Mark {
  line: number;
  end?: number;
  severity: "error" | "warning" | "info";
  message: string;
}

export interface EditorOptions {
  doc: string;
  ext: string;
  sources?: Sources;
  onChange?: (text: string) => void;
  onCursor?: (line: number) => void;
  keys?: { key: string; run: () => boolean }[];
}

export class Editor {
  view: EditorView;
  private vim = new Compartment();

  constructor(parent: HTMLElement, private o: EditorOptions) {
    const lang = languages[o.ext];
    const isTex = lang === latex;
    const extensions: Extension[] = [
      this.vim.of([]),
      lineNumbers(),
      highlightActiveLineGutter(),
      history(),
      foldGutter({ openText: "⌄", closedText: "›" }),
      drawSelection(),
      indentOnInput(),
      bracketMatching(),
      closeBrackets(),
      highlightActiveLine(),
      highlightSelectionMatches(),
      search({ top: true }),
      lintGutter(),
      EditorView.lineWrapping,
      EditorState.tabSize.of(2),
      syntaxHighlighting(highlight),
      theme,
      keymap.of([...(o.keys ?? []), ...closeBracketsKeymap, ...defaultKeymap, ...searchKeymap, ...historyKeymap, ...completionKeymap, indentWithTab]),
      EditorView.updateListener.of((u) => {
        if (u.docChanged) o.onChange?.(u.state.doc.toString());
        if (u.selectionSet || u.docChanged) o.onCursor?.(u.state.doc.lineAt(u.state.selection.main.head).number);
      }),
    ];
    if (lang) extensions.push(StreamLanguage.define(lang));
    if (isTex) {
      const src: Sources = o.sources ?? { labels: () => [], cites: () => [], macros: () => [], envs: () => [] };
      extensions.push(autocompletion({ override: [texComplete(src)], icons: false }), texFold);
    } else extensions.push(autocompletion({ icons: false }));
    this.view = new EditorView({ parent, state: EditorState.create({ doc: o.doc, extensions }) });
  }

  get text(): string {
    return this.view.state.doc.toString();
  }

  /** Replaces the whole text (a reload from disk), keeping the cursor line. */
  setText(text: string): void {
    const head = Math.min(this.view.state.selection.main.head, text.length);
    this.view.dispatch({ changes: { from: 0, to: this.view.state.doc.length, insert: text }, selection: { anchor: head } });
  }

  get line(): number {
    return this.view.state.doc.lineAt(this.view.state.selection.main.head).number;
  }

  goto(line: number, focus = true): void {
    const doc = this.view.state.doc;
    const l = doc.line(Math.max(1, Math.min(doc.lines, line)));
    this.view.dispatch({ selection: { anchor: l.from }, effects: EditorView.scrollIntoView(l.from, { y: "center" }) });
    if (focus) this.view.focus();
  }

  setMarks(marks: Mark[]): void {
    const doc = this.view.state.doc;
    const ds: Diagnostic[] = marks
      .filter((m) => m.line >= 1 && m.line <= doc.lines)
      .map((m) => {
        const l = doc.line(m.line);
        const first = l.text.search(/\S/);
        return { from: l.from + Math.max(0, first), to: Math.max(l.to, l.from + 1), severity: m.severity, message: m.message };
      });
    this.view.dispatch(setDiagnostics(this.view.state, ds));
  }

  insert(text: string): void {
    const r = this.view.state.selection.main;
    this.view.dispatch({ changes: { from: r.from, to: r.to, insert: text }, selection: { anchor: r.from + text.length } });
    this.view.focus();
  }

  async setVim(on: boolean): Promise<void> {
    if (!on) return this.view.dispatch({ effects: this.vim.reconfigure([]) });
    const { vim } = await import("@replit/codemirror-vim");
    this.view.dispatch({ effects: this.vim.reconfigure(vim()) });
  }

  destroy(): void {
    this.view.destroy();
  }
}

export function knownLanguage(ext: string): boolean {
  return ext in languages;
}
