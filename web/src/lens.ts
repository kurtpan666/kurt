// The lens: a panel that appears beside the work when Kurt has something
// to say about what is under the cursor, and is otherwise absent.

import { api, h, icon, mount, t, toast } from "./ui";

export interface Nav {
  atlas(focus?: string, footprint?: string[]): void;
  open(path: string, line?: number): void;
  ask(question: string): void;
  newFile(path: string, content: string): void;
}

export let nav: Nav;
export function setNav(n: Nav): void {
  nav = n;
}

export class Lens {
  el: HTMLElement;
  private body: HTMLElement;
  private titleEl: HTMLElement;
  private stack: { title: string; node: HTMLElement }[] = [];
  private backBtn: HTMLElement;
  onToggle: ((open: boolean) => void) | null = null;

  constructor() {
    this.titleEl = h("span.lens-title");
    this.backBtn = h("button.icon-btn", { title: "Back", onclick: () => this.back() }, icon("back", 15));
    this.body = h("div.lens-body");
    this.el = h("aside.lens", h("header.lens-head", this.backBtn, this.titleEl, h("button.icon-btn", { title: "Esc", onclick: () => this.close() }, icon("cross", 15))), this.body);
  }

  get open(): boolean {
    return this.el.classList.contains("open");
  }

  /** Shows `node`; with `push`, the previous content can be returned to. */
  show(title: string, node: HTMLElement, push = false): void {
    if (!push) this.stack = [];
    this.stack.push({ title, node });
    this.paint();
    if (!this.open) {
      this.el.classList.add("open");
      this.onToggle?.(true);
    }
  }

  private paint(): void {
    const top = this.stack[this.stack.length - 1];
    this.titleEl.textContent = top.title;
    this.backBtn.style.visibility = this.stack.length > 1 ? "visible" : "hidden";
    mount(this.body, top.node);
    this.body.scrollTop = 0;
  }

  back(): void {
    if (this.stack.length > 1) {
      this.stack.pop();
      this.paint();
    }
  }

  close(): void {
    if (!this.open) return;
    this.el.classList.remove("open");
    this.stack = [];
    this.onToggle?.(false);
  }
}

export let lens: Lens;
export function setLens(l: Lens): void {
  lens = l;
}

// ------------------------------------------------------------------ pieces

const KIND_WORD: Record<string, string> = {
  primitive: "primitive", assumption: "assumption", model: "model", notion: "security notion", class: "complexity class",
  world: "world", problem: "problem", construction: "construction", technique: "technique", question: "open question",
  barrier: "barrier", protocol: "protocol", tool: "tool",
};

export function conceptLink(id: string, name?: string): HTMLElement {
  return h("a.concept-link", { onclick: () => showConcept(id, true) }, name ?? id);
}

function loading(): HTMLElement {
  return h("div.loading", h("span"), h("span"), h("span"));
}

/** A kernel-checked derivation, line by line, with its independent checks. */
export function proofView(p: any, compact = false): HTMLElement {
  const steps = (p.steps as any[]).map((s, i) => {
    const by =
      s.by === "axiom" ? h("span.by", (s.cite || []).map((c: string) => refLink(c)), !s.cite?.length && "fact")
      : s.by === "hypothesis" ? h("span.by.hyp", "assumed")
      : s.by === "rule" ? h("span.by", (s.from as number[]).map((f) => f + 1).join(", "), " ⊢")
      : h("span.by", "built in");
    return h(`li.step.${s.by}`, { title: s.atom }, h("span.n", i + 1), h("span.txt", s.text), by);
  });
  const digest = p.kernel?.digest ? String(p.kernel.digest).replace("sha256:", "").slice(0, 10) : "";
  const seal = p.verified
    ? h("div.seal", { title: `${t("kernel-checked")} · ${p.kernel?.digest ?? ""}` }, h("span.seal-mark", "⊢"), h("span", t("kernel-checked")), digest && h("code", digest), p.conditional && h("span.cond", "under the assumptions"))
    : h("div.seal.bad", h("span.seal-mark", "✗"), `not verified: ${p.error ?? ""}`);
  const out = h("div.recheck");
  const run = async (target: string, btn: HTMLElement) => {
    btn.classList.add("busy");
    try {
      const r = await api.post("/api/proof/run", { certificate: p.certificate, target });
      const ok = r.verdict === "verified";
      mount(out, h(`div.verdict.${ok ? "ok" : "bad"}`, icon(ok ? "check" : "cross", 14), `${r.tool} ${ok ? "accepted the proof" : `: ${r.verdict}`} · ${r.duration_ms} ms`));
    } catch (e: any) {
      if (e.status === 503) {
        const x = await api.post("/api/proof/export", { certificate: p.certificate, target });
        mount(out, h("div.verdict", `${x.tool} is not installed. `, h("a", { onclick: () => nav.newFile(x.file_name, x.text) }, `Save ${x.file_name}`), " to check it elsewhere."));
      } else toast(e.message, "error");
    }
    btn.classList.remove("busy");
  };
  const targets = compact
    ? null
    : h("div.targets", h("span.muted", t("Re-check with")), ...["coq", "lean", "isabelle"].map((x) => {
        const b: HTMLElement = h("button.link", { onclick: () => run(x, b) }, x === "coq" ? "Coq" : x === "lean" ? "Lean" : "Isabelle");
        return b;
      }));
  const alt = (p.alternatives as any[] | undefined)?.length
    ? h("details.alt", h("summary", `${p.alternatives.length} other derivation${p.alternatives.length > 1 ? "s" : ""}`), ...p.alternatives.map((a: any) => proofView(a, true)))
    : null;
  return h("div.proof-view", h("ol.steps", steps), seal, targets, out, alt);
}

function refLink(key: string): HTMLElement {
  return h("a.cite-key", { onclick: () => showRef(key) }, key);
}

export async function showRef(key: string): Promise<void> {
  const body = h("div", loading());
  lens.show(key, body, lens.open);
  try {
    const r = await api.get(`/api/kb/ref/${encodeURIComponent(key)}`);
    mount(
      body,
      h("p.serif", r.citation),
      h("div.links", (r.links as any[]).map((l) => h("a", { href: l.url, target: "_blank", rel: "noreferrer" }, l.label, icon("ext", 12)))),
      (r.facts as any[]).length > 0 && h("h5", "Source of"),
      h("ul.facts", (r.facts as any[]).slice(0, 14).map((f) => h("li", f.text ?? f.atom))),
      h("button.link", { onclick: () => navigator.clipboard?.writeText(`\\cite{${key}}`).then(() => toast(`\\cite{${key}} copied`)) }, `Copy \\cite{${key}}`),
    );
  } catch (e: any) {
    mount(body, h("p.muted", e.message));
  }
}

const GROUPS: [string, string][] = [
  ["implies_bb", "Yields (black-box)"], ["implies", "Yields"], ["joint_implies", "Joint constructions"], ["bb_separated", "Black-box separations"],
  ["equivalent", "Equivalent to"], ["achieves", "Instances"], ["based_on", "Relies on"], ["relies_on", "Ultimately relies on"],
  ["uses", "Built from"], ["proved_in", "Proven in"], ["subset", "Inclusions"], ["not_subset", "Separations"], ["equal", "Equal to"],
  ["notion_implies", "Implies"], ["notion_separated", "Does not imply"], ["barrier", "Barriers"], ["concerns", "Open questions"],
  ["pq_alternative", "Post-quantum alternatives"], ["formalized", "Formalised in"], ["member", "Members"], ["complete", "Complete problems"],
];

/** Everything Kurt knows about a concept. */
export async function showConcept(id: string, push = false): Promise<void> {
  const body = h("div.concept", loading());
  lens.show("…", body, push && lens.open);
  try {
    const r = await api.get(`/api/kb/concept/${encodeURIComponent(id)}`);
    const c = r.card.concept;
    lens.show(c.name, body, false);
    lensRetitle(c.name);
    const facts = r.card.facts as Record<string, any[]>;
    const sections = GROUPS.filter(([p]) => facts[p]?.length).map(([p, label]) => {
      const list = facts[p];
      const direct = list.filter((f) => f.direct);
      const shown = (direct.length ? direct : list).slice(0, 9);
      return h("section", h("h5", label), h("ul.facts", shown.map((f) => h("li", { title: f.note ?? "" }, f.text, (f.cite as string[]).map((k) => refLink(k))))), list.length > shown.length && h("div.more", `and ${list.length - shown.length} derived`));
    });
    const papers = (r.corpus?.papers as any[] | undefined)?.slice(0, 5) ?? [];
    mount(
      body,
      h("div.kind", KIND_WORD[c.kind] ?? c.kind, c.world && ` · ${c.world}`),
      h("p.serif.summary", c.summary),
      c.aliases?.length > 0 && h("p.aliases", [...(c.acronyms ?? []), ...c.aliases.slice(0, 3)].join(" · ")),
      h("div.actions", h("button.pill", { onclick: () => nav.atlas(c.id) }, icon("atlas", 14), t("Show in atlas"))),
      ...sections,
      (r.references as any[]).length > 0 && h("section", h("h5", t("Sources")), h("ul.refs", (r.references as any[]).slice(0, 6).map((x) => h("li", refLink(x.reference.key), " ", x.citation)))),
      papers.length > 0 && h("section", h("h5", "In the corpus"), h("ul.refs", papers.map((p) => h("li", paperLink(p))))),
    );
  } catch (e: any) {
    mount(body, h("p.muted", e.message));
  }
}

function lensRetitle(title: string): void {
  const el = lens.el.querySelector(".lens-title");
  if (el) el.textContent = title;
}

export function paperLink(p: any): HTMLElement {
  const broken = (p.relations as any[] | undefined)?.some((r) => /break|broken/i.test(r.kind ?? ""));
  return h(
    "a.paper-link",
    {
      onclick: async () => {
        if (!p.pdf_url) return p.url && window.open(p.url, "_blank");
        toast(`Fetching ${p.title}…`);
        try {
          const r = await api.post("/api/fs/fetch", { corpus_id: p.id });
          nav.open(r.path);
        } catch (e: any) {
          toast(e.message, "error", p.url ? { label: "Open the page", run: () => window.open(p.url, "_blank") } : undefined);
        }
      },
    },
    p.title,
    h("span.muted", ` ${(p.authors ?? []).slice(0, 2).join(", ")}${p.authors?.length > 2 ? " et al." : ""}${p.year ? ` ${p.year}` : ""}`),
    broken && h("span.tag.bad", "reported broken"),
  );
}

const STATUS: Record<string, [string, string]> = { known: ["ok", "known"], separated: ["bad", "ruled out"], open: ["open", "open"] };

/** How a statement's claim stands against the knowledge base. */
export function claimView(report: any): HTMLElement {
  const c = report.claim;
  const reading = h(
    "p.reading",
    "Read as: ",
    c.assumptions.length ? [c.assumptions.map((a: string, i: number) => [i > 0 && " + ", conceptLink(a)]), " ⇒ "] : "",
    c.achieves.map((a: string, i: number) => [i > 0 && ", ", conceptLink(a)]),
    c.black_box === true && h("span.tag", "black-box"),
    c.models.map((m: string) => h("span.tag", m)),
  );
  const checks = (report.checks as any[]).map((k) => {
    const [cls, word] = STATUS[k.status] ?? ["open", k.status];
    return h(`div.check.${cls}`, h("div.check-head", h(`span.badge.${cls}`, t(word)), h("span", k.note)), k.proof && proofView(k.proof));
  });
  return h("div.claim", reading, checks.length ? checks : h("p.muted", "No claim about known primitives was recognised in this statement."));
}

export function adviceView(items: any[]): HTMLElement {
  return h(
    "div.advice",
    items.map((a) =>
      h(
        `details.advice-item.${String(a.severity).toLowerCase()}`,
        h("summary", h("span.dot"), a.title),
        h("p", a.text),
        (a.refs as any[]).length > 0 && h("p.small", (a.refs as any[]).map((r) => refLink(r.key))),
        proofView(a.proof, true),
      ),
    ),
  );
}

/** A sequence of games read from a proof, with the check of its bounds. */
export function sketchView(s: any, dir: string): HTMLElement {
  const c = s.check;
  const verdict = c
    ? h(
        `div.verdict.${c.claim_holds === false ? "bad" : "ok"}`,
        icon(c.claim_holds === false ? "cross" : "check", 14),
        h("span", "The hops add up to ", h("code", c.derived), c.claim_holds === true ? ", which the claimed bound covers." : c.claim_holds === false ? `, which the claimed bound ${c.claim} does not cover.` : "."),
      )
    : h("div.verdict", `${s.hops_read} of ${s.hops} hops could be read from the proof; the rest are left to fill in.`);
  const name = `${String(s.element).replace(/[^a-z0-9]+/gi, "_")}.hop`;
  return h(
    "div.sketch",
    h("div.chain", (s.games as string[]).map((g, i) => [i > 0 && h("span.arrow", "→"), h("span.game", g)])),
    verdict,
    h("pre.draft", s.draft),
    h("button.pill", { onclick: () => nav.newFile(dir ? `${dir}/${name}` : name, s.draft) }, icon("plus", 14), `Open as ${name}`),
  );
}

/** What Kurt reads in a passage selected in a paper. */
export async function showSnippet(text: string): Promise<void> {
  const body = h("div", loading());
  lens.show(text.length > 46 ? text.slice(0, 44) + "…" : text, body);
  try {
    const r = await api.post("/api/snippet", { text });
    const a = r.analysis;
    const concepts = r.concepts as any[];
    mount(
      body,
      h("blockquote.serif", text.length > 420 ? text.slice(0, 420) + "…" : text),
      concepts.length > 0 && h("div.chips", concepts.map((c) => h("button.chip", { onclick: () => showConcept(c.id, true) }, c.name))),
      a.check.checks.length > 0 && claimView(a.check),
      a.advice.length > 0 && h("section", h("h5", t("Advice")), adviceView(a.advice)),
      r.interpretation?.query && h("button.pill", { onclick: () => nav.ask(text) }, icon("ask", 14), "Ask this as a question"),
      !concepts.length && !a.check.checks.length && h("p.muted", "Nothing in the knowledge base matches this passage."),
    );
  } catch (e: any) {
    mount(body, h("p.muted", e.message));
  }
}
