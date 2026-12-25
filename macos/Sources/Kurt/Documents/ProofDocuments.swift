import AppKit
import KurtKit
import SwiftUI

/// A source beside what Kurt makes of it, re-read as you type.
@MainActor
@Observable
final class CheckedSourceModel: DocumentModel {
    enum Kind { case games, protocol_ }
    let kind: Kind
    var result: JSON?
    var stale = false
    var tools: [JSON] = []
    var runs: [String: JSON] = [:]
    var running: Set<String> = []
    @ObservationIgnored private let soon = Debouncer(milliseconds: 220)
    /// How often the source was read: of two answers, the later one counts.
    @ObservationIgnored private var readings = 0

    init(path: String, workspace: Workspace, kind: Kind) {
        self.kind = kind
        super.init(path: path, workspace: workspace)
    }

    override var commands: [DocCommand] {
        [DocCommand(label: "Check", symbol: "checkmark.seal", isMain: true) { [weak self] in Task { await self?.check() } }]
    }

    func load() async throws {
        _ = try await loadEditor { [weak self] _ in
            self?.soon.call { await self?.check() }
        }
    }

    func study() async {
        await check()
        tools = await workspace.tools()
    }

    func installed(_ id: String) -> Bool {
        tools.contains { $0["tool"]["id"].string == id && $0["status"]["available"].isTrue }
    }

    func check() async {
        guard let engine = workspace.engine, let editor else { return }
        let route = kind == .games ? "/api/games/check" : "/api/protocols/compile"
        readings += 1
        let mine = readings
        do {
            let r = try await engine.post(route, ["source": .string(editor.text)])
            guard mine == readings else { return }
            result = r
            stale = false
            editor.setMarks([])
        } catch {
            guard mine == readings else { return }
            stale = true
            if let e = error as? EngineError, let line = e.body["line"].int {
                editor.setMarks([Mark(line: line, severity: "error", message: e.body["message"].string ?? e.message)])
            }
        }
    }

    /// Runs a tool on a file Kurt made (an SMT-LIB check, a model).
    func run(_ tool: String, file: String, content: String) async {
        guard let engine = workspace.engine else { return }
        running.insert(file)
        defer { running.remove(file) }
        do {
            runs[file] = try await engine.post("/api/tools/run", ["tool": .string(tool), "files": [["name": .string(file), "content": .string(content)]], "main": .string(file), "timeout_secs": 300])
        } catch {
            workspace.fail(error)
        }
    }
}

struct HopDocumentView: View {
    let path: String
    var body: some View { CheckedSourceView(path: path, kind: .games) }
}

struct AnbDocumentView: View {
    let path: String
    var body: some View { CheckedSourceView(path: path, kind: .protocol_) }
}

struct CheckedSourceView: View {
    let path: String
    let kind: CheckedSourceModel.Kind
    @Environment(Workspace.self) private var workspace
    @State private var model: CheckedSourceModel?
    @State private var failure: String?

    var body: some View {
        Group {
            if let model, let editor = model.editor {
                HSplitView {
                    SourceEditor(controller: editor)
                        .frame(minWidth: 320, idealWidth: 520)
                    ScrollView {
                        Group {
                            if kind == .games {
                                GamesPane(model: model)
                            } else {
                                ProtocolPane(model: model)
                            }
                        }
                        .padding(26)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(minWidth: 340, idealWidth: 560)
                    .background(Color.paper2)
                    .opacity(model.stale ? 0.55 : model.result == nil ? 0 : 1)
                    .animation(.easeOut(duration: 0.2), value: model.stale)
                }
            } else if let failure {
                LoadFailure(message: failure)
            } else {
                Loading()
            }
        }
        .task {
            let m = CheckedSourceModel(path: path, workspace: workspace, kind: kind)
            do {
                try await m.load()
                guard m.attach() else { return }
                model = m
                await m.study()
            } catch {
                failure = error.localizedDescription
            }
        }
        .onDisappear { model?.detach() }
    }
}

// MARK: - Games

private let negligibility: [String: (String, String)] = [
    "negligible": ("ok", "negligible"),
    "conditional": ("open", "negligible under sub-exponential hardness"),
    "not_negligible": ("bad", "not negligible"),
]

struct GamesPane: View {
    let model: CheckedSourceModel
    @Environment(Workspace.self) private var workspace

    var body: some View {
        VStack(alignment: .leading, spacing: 28) {
            ForEach(Array((model.result?["reports"].array ?? []).enumerated()), id: \.offset) { _, r in
                report(r)
            }
            if model.result?["reports"].array.isEmpty ?? true {
                Text(model.stale ? "Fix the marked line to see the proof." : "Write a proof by a sequence of games: `proof name { game G0 … hop G0 -> G1 by … }`.")
                    .foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder
    private func report(_ r: JSON) -> some View {
        let games = Dictionary(r["games"].array.map { ($0["id"].str, $0) }, uniquingKeysWith: { a, _ in a })
        let chain = r["chain"].strings
        VStack(alignment: .leading, spacing: 16) {
            Text(r["title"].string ?? r["name"].str).font(Fonts.serif(22, weight: .medium))
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Array(chain.enumerated()), id: \.offset) { i, g in
                    if i > 0 {
                        let step = r["steps"].array.first { $0["from"].string == chain[i - 1] && $0["to"].string == g }
                        HStack(spacing: 10) {
                            Rectangle().fill(Color.rule).frame(width: 1.5, height: 34).padding(.leading, 21)
                            Text(step?["justification"].str ?? "").font(.callout).foregroundStyle(.secondary)
                            Spacer(minLength: 8)
                            Text(step?["bound"].string == "0" ? "=" : "≤ \(step?["bound"].string ?? "?")")
                                .font(.system(.callout, design: .monospaced))
                                .foregroundStyle(Color.kurtAccent)
                        }
                        .help(step?["comment"].str ?? "")
                    }
                    HStack(spacing: 12) {
                        Text(g)
                            .font(.system(size: 13, weight: .semibold, design: .monospaced))
                            .frame(width: 44, height: 26)
                            .background(RoundedRectangle(cornerRadius: 6).fill(Color.panel))
                            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Color.rule))
                        Text(games[g]?["description"].str ?? "").font(.callout)
                    }
                }
            }
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Text("advantage ≤").foregroundStyle(.secondary)
                Text(r["derived"].str).font(.system(size: 17, weight: .medium, design: .monospaced)).textSelection(.enabled)
            }
            HStack(spacing: 8) {
                let n = negligibility[r["negligibility"].str] ?? ("open", r["negligibility"].str)
                Badge(text: n.1, cls: n.0)
                if !r["claim"].isNull {
                    Badge(text: r["claim"]["holds"].isTrue ? "the claim holds" : "the claim does not follow", cls: r["claim"]["holds"].isTrue ? "ok" : "bad")
                    if !r["claim"]["holds"].isTrue, let residual = r["claim"]["residual"].string {
                        Text("missing: \(residual)").font(.callout).foregroundStyle(.secondary)
                    }
                }
            }
            ForEach(r["warnings"].strings, id: \.self) { w in
                Label(w, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(Color.warn)
            }
            findings(r)
            HStack(spacing: 14) {
                Button("EasyCrypt skeleton") { workspace.newFile(Paths.join(model.dir, "\(r["name"].str).ec"), r["easycrypt"].str) }
                if let smt = r["smtlib"].string {
                    Button("SMT-LIB") { workspace.newFile(Paths.join(model.dir, "\(r["name"].str).smt2"), smt) }
                    if model.installed("z3") {
                        let file = "\(r["name"].str)-bound.smt2"
                        Button(model.running.contains(file) ? "Checking…" : "Check with Z3") { Task { await model.run("z3", file: file, content: smt) } }
                            .disabled(model.running.contains(file))
                    }
                }
            }
            .buttonStyle(.link)
            if let x = model.runs["\(r["name"].str)-bound.smt2"] {
                let unsat = x["stdout"].str.range(of: "^unsat", options: [.regularExpression, .anchored]) != nil || x["stdout"].str.hasPrefix("unsat")
                Label(unsat ? "Z3 confirms the claimed bound covers the derived one." : "Z3 answered \(x["stdout"].str.split(separator: "\n").first.map(String.init) ?? "nothing").",
                      systemImage: unsat ? "checkmark.circle.fill" : "xmark.circle.fill")
                    .foregroundStyle(unsat ? Color.ok : Color.bad)
            }
        }
        .padding(20)
        .background(RoundedRectangle(cornerRadius: 12).fill(Color.panel))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Color.rule))
    }

    /// What the proof leaves: security, open obligations, and how far the
    /// check itself can be relied on.
    @ViewBuilder
    private func findings(_ r: JSON) -> some View {
        if !r["concrete"].isNull { concrete(r["concrete"]) }
        if !r["margins"].isNull { MarginsView(margins: r["margins"]) }
        if !r["steps"].array.isEmpty { ProofObligations(steps: r["steps"].array) { line in model.goto(line: line) } }
        if !r["planted"].array.isEmpty { PlantedErrors(planted: r["planted"].array) { line in model.goto(line: line) } }
    }

    private func concrete(_ c: JSON) -> some View {
        HStack(alignment: .top, spacing: 18) {
            VStack(spacing: 2) {
                Text(String(format: "%.1f", c["security_bits"].double ?? 0)).font(.system(size: 34, weight: .semibold, design: .rounded))
                Text("bits").font(.caption).foregroundStyle(.secondary)
            }
            VStack(alignment: .leading, spacing: 6) {
                Text("bits of security").font(.headline)
                Text(c["assignments"].array.map { "\($0[0].str) = \($0[1].str)" }.joined(separator: ", ")).font(.caption).foregroundStyle(.secondary)
                ForEach(Array(c["terms"].array.prefix(4).enumerated()), id: \.offset) { _, t in
                    let lg = t[1].double ?? 0
                    HStack(spacing: 8) {
                        GeometryReader { g in
                            RoundedRectangle(cornerRadius: 2).fill(Color.kurtAccent.opacity(0.5))
                                .frame(width: g.size.width * max(0.03, min(1, -lg / 256)))
                        }
                        .frame(width: 140, height: 6)
                        Text("\(t[0].str)  2^\(String(format: "%.1f", lg))").font(.system(size: 11, design: .monospaced))
                    }
                }
            }
        }
    }
}

// MARK: - Protocols

struct ProtocolPane: View {
    let model: CheckedSourceModel
    @Environment(Workspace.self) private var workspace

    var body: some View {
        if let r = model.result {
            let roles = r["roles"].array.map { $0["name"].string ?? $0.str }
            VStack(alignment: .leading, spacing: 22) {
                MessageChart(roles: roles, messages: r["messages"].array) { line in model.goto(line: line) }
                if !r["goals"].array.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("GOALS").font(.system(size: 10.5, weight: .semibold)).tracking(0.6).foregroundStyle(.tertiary)
                        ForEach(r["goals"].strings, id: \.self) { g in
                            Label(g, systemImage: "target").font(.callout)
                        }
                    }
                }
                VStack(alignment: .leading, spacing: 10) {
                    Text("MODELS").font(.system(size: 10.5, weight: .semibold)).tracking(0.6).foregroundStyle(.tertiary)
                    ForEach(models(r), id: \.file) { m in
                        HStack(spacing: 14) {
                            Text(m.label).font(.headline).frame(width: 84, alignment: .leading)
                            if model.installed(m.id) {
                                Button(model.running.contains(m.file) ? "Running…" : "Run \(m.label)") { Task { await model.run(m.id, file: m.file, content: m.text) } }
                                    .disabled(model.running.contains(m.file))
                            } else {
                                Text("not installed").foregroundStyle(.secondary).font(.callout)
                            }
                            Button("Open \(m.file)") { workspace.newFile(Paths.join(model.dir, m.file), m.text) }
                        }
                        .buttonStyle(.link)
                        if let x = model.runs[m.file] {
                            let v = x["verdict"].str
                            VStack(alignment: .leading, spacing: 4) {
                                Badge(text: "\(m.label): \(v)", cls: v == "verified" ? "ok" : v == "falsified" ? "bad" : "open")
                                ForEach(Array(x["items"].array.enumerated()), id: \.offset) { _, i in
                                    HStack(spacing: 6) {
                                        Text(i["status"].str).font(.caption.weight(.semibold)).foregroundStyle(i["status"].str == "verified" ? Color.ok : Color.bad)
                                        Text(i["name"].str).font(.caption)
                                    }
                                }
                            }
                            .padding(.leading, 98)
                        }
                    }
                }
            }
        } else {
            Text(model.stale ? "Fix the marked line to see the protocol." : "Describe a protocol in Alice-and-Bob notation: `A -> B: aenc(<Na, A>, pk(B))`.")
                .foregroundStyle(.secondary)
        }
    }

    private struct Model {
        let id: String
        let label: String
        let file: String
        let text: String
    }

    private func models(_ r: JSON) -> [Model] {
        let name = r["models"]["name"].string ?? "protocol"
        var list = [
            Model(id: "proverif", label: "ProVerif", file: "\(name).pv", text: r["models"]["proverif"].str),
            Model(id: "tamarin", label: "Tamarin", file: "\(name).spthy", text: r["models"]["tamarin"].str),
        ]
        if let vp = r["models"]["verifpal"].string { list.append(Model(id: "verifpal", label: "Verifpal", file: "\(name).vp", text: vp)) }
        return list
    }
}

/// Who sends what to whom, in order, as a message sequence chart.
struct MessageChart: View {
    let roles: [String]
    let messages: [JSON]
    let goto: (Int) -> Void
    private let column: CGFloat = 170
    private let top: CGFloat = 46
    private let step: CGFloat = 50

    var body: some View {
        let width = CGFloat(max(1, roles.count)) * column + 40
        let height = top + CGFloat(messages.count) * step + 24
        ZStack(alignment: .topLeading) {
            Canvas { ctx, _ in
                for r in roles {
                    let x = xOf(r)
                    var life = Path()
                    life.move(to: CGPoint(x: x, y: 34))
                    life.addLine(to: CGPoint(x: x, y: height - 8))
                    ctx.stroke(life, with: .color(Color.rule), style: StrokeStyle(lineWidth: 1.5, dash: [3, 4]))
                }
                for (i, m) in messages.enumerated() {
                    let y = top + CGFloat(i) * step + 22
                    let x1 = xOf(m["from"].str)
                    let x2 = xOf(m["to"].str)
                    var line = Path()
                    line.move(to: CGPoint(x: x1, y: y))
                    line.addLine(to: CGPoint(x: x2, y: y))
                    ctx.stroke(line, with: .color(Color.ink2), lineWidth: 1.3)
                    let d: CGFloat = x2 > x1 ? -1 : 1
                    var head = Path()
                    head.move(to: CGPoint(x: x2, y: y))
                    head.addLine(to: CGPoint(x: x2 + d * 9, y: y - 4.5))
                    head.addLine(to: CGPoint(x: x2 + d * 9, y: y + 4.5))
                    head.closeSubpath()
                    ctx.fill(head, with: .color(Color.ink2))
                }
            }
            ForEach(Array(roles.enumerated()), id: \.offset) { _, r in
                Text(r).font(.system(size: 13, weight: .semibold))
                    .padding(.horizontal, 10).padding(.vertical, 4)
                    .background(Capsule().fill(Color.panel))
                    .overlay(Capsule().strokeBorder(Color.rule))
                    .position(x: xOf(r), y: 16)
            }
            ForEach(Array(messages.enumerated()), id: \.offset) { i, m in
                let term = m["term"].str
                Button { if let l = m["line"].int { goto(l) } } label: {
                    Text(term.count > 46 ? String(term.prefix(44)) + "…" : term)
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(Color.ink)
                }
                .buttonStyle(.plain)
                .help(term)
                .position(x: (xOf(m["from"].str) + xOf(m["to"].str)) / 2, y: top + CGFloat(i) * step + 10)
            }
        }
        .frame(width: width, height: height, alignment: .topLeading)
    }

    private func xOf(_ r: String) -> CGFloat {
        20 + column / 2 + CGFloat(max(0, roles.firstIndex(of: r) ?? 0)) * column
    }
}
