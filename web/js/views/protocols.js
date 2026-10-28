// Protocols: Alice-and-Bob descriptions compiled to ProVerif, Tamarin and
// Verifpal, with the message sequence chart and each role's script.

import { api, h, s, mount, loading, errorBox, badge, codeBlock, editor, store, empty, tabs } from "../ui.js";
import { runButton } from "./games.js";

function tstr(t) {
  if (typeof t === "string") return t;
  const [k, v] = Object.entries(t)[0];
  switch (k) {
    case "Name":
    case "Const":
    case "Agent":
      return v;
    case "Tuple":
      return `<${v.map(tstr).join(", ")}>`;
    case "App":
      return `${v[0]}(${v[1].map(tstr).join(", ")})`;
    case "Exp":
      return [tstr(v[0]), ...v[1].map(tstr)].join("^");
    default:
      return JSON.stringify(t);
  }
}

function lstr(l) {
  if (typeof l === "string") return l;
  const [k, v] = Object.entries(l)[0];
  switch (k) {
    case "Var":
    case "Const":
      return v;
    case "Agent":
      return `id(${v})`;
    case "Tuple":
      return `<${v.map(lstr).join(", ")}>`;
    case "App":
      return `${v[0]}(${v[1].map(lstr).join(", ")})`;
    case "Exp":
      return `${lstr(v[0])}^${lstr(v[1])}`;
    default:
      return JSON.stringify(l);
  }
}

function stepStr(st) {
  if (typeof st === "string") return st;
  const [k, v] = Object.entries(st)[0];
  switch (k) {
    case "New":
      return [h("span", { class: "k" }, "new "), v];
    case "Send":
      return [h("span", { class: "k" }, `send to ${v.to}: `), lstr(v.msg)];
    case "Recv":
      return [h("span", { class: "k" }, `receive from ${v.from} as `), v.var];
    case "Split":
      return [`(${v.vars.join(", ")}) := `, h("span", { class: "k" }, "split "), v.src];
    case "Check":
      return [h("span", { class: "k" }, "check "), `${lstr(v.lhs)} = ${lstr(v.rhs)}`];
    case "SymDec":
      return [`${v.dst} := `, h("span", { class: "k" }, "sdec"), `(${v.src}, ${lstr(v.key)})`];
    case "AsymDec":
      return [`${v.dst} := `, h("span", { class: "k" }, "adec"), `(${v.src}, ${lstr(v.key)})`];
    case "Verify":
      return [`${v.dst} := `, h("span", { class: "k" }, "verify"), `(${v.sig}, ${lstr(v.pk)})`];
    case "MacCheck":
      return [h("span", { class: "k" }, "check "), `${v.mac} = mac(${lstr(v.key)}, ${lstr(v.msg)})`];
    case "Begin":
      return [h("span", { class: "k" }, "event running"), `(${v.from} → ${v.to}, ${lstr(v.term)})`];
    case "End":
      return [h("span", { class: "k" }, "event commit"), `(${v.from} → ${v.to}, ${lstr(v.term)})`];
    case "Secret":
      return [h("span", { class: "k" }, "claim secret "), lstr(v.term)];
    default:
      return JSON.stringify(st);
  }
}

function msc(roles, messages) {
  const colW = 220;
  const top = 46;
  const rowH = 46;
  const width = Math.max(roles.length * colW, 300);
  const height = top + messages.length * rowH + 30;
  const x = (r) => colW / 2 + roles.indexOf(r) * colW;
  const svg = s(
    "svg",
    { class: "msc", viewBox: `0 0 ${width} ${height}`, width: "100%", style: `max-width:${width}px` },
    s("defs", null, s("marker", { id: "msc-arrow", viewBox: "0 0 10 10", refX: "9", refY: "5", markerWidth: "7", markerHeight: "7", orient: "auto" }, s("path", { d: "M0,0 L10,5 L0,10 z", fill: "var(--ink-2)" }))),
    roles.map((r) => [
      s("line", { class: "life", x1: x(r), y1: top - 8, x2: x(r), y2: height - 8 }),
      s("g", { class: "role" }, s("rect", { x: x(r) - 40, y: 8, width: 80, height: 26, rx: 5 }), s("text", { x: x(r), y: 26, "text-anchor": "middle" }, r)),
    ]),
    messages.map((m, i) => {
      const y = top + 22 + i * rowH;
      const x1 = x(m.from);
      const x2 = x(m.to);
      const label = m.term.length > 46 ? m.term.slice(0, 45) + "…" : m.term;
      return s(
        "g",
        null,
        s("line", { class: "msg", x1: x1 + (x2 > x1 ? 3 : -3), y1: y, x2: x2 + (x2 > x1 ? -3 : 3), y2: y, "marker-end": "url(#msc-arrow)" }),
        s("text", { class: "term", x: (x1 + x2) / 2, y: y - 7, "text-anchor": "middle" }, s("title", null, m.term), label),
        s("text", { x: Math.min(x1, x2) - 6, y: y + 4, "text-anchor": "end", fill: "var(--muted)" }, String(i + 1)),
      );
    }),
  );
  return svg;
}

export async function render(main) {
  const ed = editor(store.get("protocolSource", ""), { rows: 24, onInput: (v) => store.set("protocolSource", v) });
  const out = h("div", null, empty("Write or load a protocol, then compile it."));
  const examples = h("select", { "aria-label": "Examples" }, h("option", { value: "" }, "Examples"));
  let list = [];

  const compile = async () => {
    mount(out, loading("Compiling"));
    try {
      const r = await api.post("/api/protocols/compile", { source: ed.get() });
      mount(out, resultView(r));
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
        h("h1", null, "Protocols"),
        h(
          "p",
          { class: "lede" },
          "Describe a protocol in Alice-and-Bob notation. Kurt works out what each role can compute and check, and writes ProVerif, Tamarin and Verifpal models in which the attacker controls the network and may also play any role as a dishonest agent; secrecy and authentication are claimed only in sessions between honest agents.",
        ),
      ),
    ),
    h(
      "div",
      { class: "grid2" },
      h(
        "div",
        null,
        h("div", { class: "row", style: { marginBottom: "8px" } }, examples, h("button", { class: "primary", type: "button", onclick: compile }, "Compile"), h("span", { class: "muted small" }, "Ctrl+Enter")),
        ed,
        h(
          "details",
          { style: { marginTop: "10px" } },
          h("summary", { class: "small" }, "The language"),
          h(
            "div",
            { class: "small" },
            h("p", null, h("code", null, "roles A, B"), " declares the roles; a role name used inside a message is that agent's identity. ", h("code", null, "A knows skA, pk(skB)"), " gives initial knowledge; ", h("code", null, "public c"), " declares public constants."),
            h("p", null, "Messages: ", h("code", null, "A -> B : aenc(<na, A>, pk(skB))"), ". Names that first appear in a message are fresh values of the sender. Built-ins: ", h("code", null, "senc, aenc, sign, pk, mac, h"), " and Diffie-Hellman exponentiation ", h("code", null, "g^x"), "."),
            h("p", null, "Goals: ", h("code", null, "secret nb of A, B"), " and ", h("code", null, "authenticate A -> B on na"), " (injective agreement)."),
          ),
        ),
      ),
      out,
    ),
  );
  ed.textarea.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) compile();
  });
  try {
    list = await api.get("/api/protocols/examples");
    for (const x of list) examples.append(h("option", { value: x.name }, x.name.replace(/\.anb$/, "").replace(/_/g, " ")));
  } catch (e) {}
  examples.addEventListener("change", () => {
    const x = list.find((y) => y.name === examples.value);
    if (x) {
      ed.set(x.source);
      store.set("protocolSource", x.source);
      compile();
    }
    examples.value = "";
  });
  if (!ed.get().trim() && list.length) {
    ed.set(list[0].source);
    store.set("protocolSource", list[0].source);
  }
  if (ed.get().trim()) compile();
}

function resultView(r) {
  const m = r.models;
  const name = m.name;
  const roleTab = () =>
    h(
      "div",
      { class: "stack" },
      m.roles.map((role) =>
        h(
          "div",
          { class: "card" },
          h("h4", null, `Role ${role.role}`),
          h("div", { class: "small muted" }, "knows ", role.params.map(([n, t]) => `${n} = ${tstr(t)}`).join(", ") || "nothing initially"),
          h("ol", { class: "steps-list", style: { marginTop: "6px" } }, role.steps.map((st) => h("li", null, stepStr(st)))),
        ),
      ),
    );
  const model = (text, file, tool) => () => h("div", null, codeBlock(text, { name: file, actions: [runButton(tool, file, text)] }));
  const defs = [
    { id: "roles", label: "Roles", render: roleTab },
    { id: "proverif", label: "ProVerif", render: model(m.proverif, `${name}.pv`, "proverif") },
    { id: "tamarin", label: "Tamarin", render: model(m.tamarin, `${name}.spthy`, "tamarin") },
  ];
  if (m.verifpal) defs.push({ id: "verifpal", label: "Verifpal", render: model(m.verifpal, `${name}.vp`, "verifpal") });
  return h(
    "div",
    { class: "stack" },
    h("div", { class: "card" }, h("h3", null, name), msc(r.roles, r.messages), r.goals.length ? h("div", { class: "chips", style: { marginTop: "8px" } }, r.goals.map((g) => badge(g, "accent"))) : null),
    m.verifpal_error ? h("div", { class: "notice warn small" }, `Verifpal: ${m.verifpal_error}`) : null,
    tabs(defs, "roles"),
  );
}
