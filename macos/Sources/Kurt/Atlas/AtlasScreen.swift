import AppKit
import KurtKit
import SwiftUI

extension Workspace {
    /// The hypothesis-independent atlas, loaded once per window.
    func atlasBase() async -> JSON? {
        if let cached = atlasCache { return cached }
        guard let engine else { return nil }
        let r = try? await engine.post("/api/atlas", [:])
        atlasCache = r?["base"]
        return atlasCache
    }
}

/// The atlas with its controls: assumptions to add, the worlds that remain,
/// a legend.
struct AtlasScreen: View {
    @Environment(Workspace.self) private var workspace
    @State private var canvas = AtlasCanvas(backdrop: false)
    @State private var assume = ""
    @State private var worlds: JSON = []
    @State private var contradictions: [JSON] = []
    @State private var loaded = false

    var body: some View {
        ZStack(alignment: .top) {
            AtlasRepresentable(canvas: canvas)
                .background(Color.paper)
            VStack(spacing: 10) {
                hypothesesBar
                worldsRow
                Spacer()
                legend
            }
            .padding(14)
        }
        .task { await load() }
        .onChange(of: workspace.atlasFocus) { focus() }
        .onChange(of: workspace.atlasFootprint) { footprint() }
        .onChange(of: workspace.atlasPath) { showPath(workspace.atlasPath) }
        .onChange(of: workspace.inspectorShown) { canvas.rightInset = 0 }
    }

    private func load() async {
        guard let base = await workspace.atlasBase(), let engine = workspace.engine else { return }
        canvas.setGraph(AtlasGraph(base: base))
        canvas.onSelect = { i in
            guard i >= 0 else { return }
            workspace.showConcept(canvas.graph.nodes[i].id)
        }
        canvas.onRelate = { a, b in Task { await relate(a, b) } }
        loaded = true
        if !workspace.hypotheses.isEmpty {
            if let s = try? await engine.post("/api/atlas/state", ["hypotheses": .from(workspace.hypotheses)]) {
                apply(s, animate: false)
            } else {
                workspace.hypotheses = []
            }
        }
        footprint()
        focus()
    }

    private func focus() {
        guard loaded, let id = workspace.atlasFocus else { return }
        workspace.atlasFocus = nil
        if canvas.focusOn(id) != nil { workspace.showConcept(id) } else { workspace.showConcept(id) }
    }

    private func footprint() {
        guard loaded else { return }
        guard let ids = workspace.atlasFootprint else {
            canvas.footprint = nil
            return
        }
        let set = Set(ids.compactMap { canvas.graph.index[$0] })
        canvas.footprint = set.isEmpty ? nil : set
        if !set.isEmpty { canvas.fit(Array(set)) }
    }

    private func showPath(_ via: JSON) {
        var p = Set<String>()
        for e in via.array {
            let x = e[0].str, y = e[1].str
            p.insert("\(x)>\(y)")
            p.insert("\(y)>\(x)")
        }
        canvas.path = p
    }

    private func apply(_ state: JSON, animate: Bool) {
        canvas.apply(state: state, hypotheses: workspace.hypotheses, animate: animate)
        worlds = state["worlds"]
        contradictions = state["contradictions"].array
    }

    private func refresh() async {
        guard let engine = workspace.engine else { return }
        do {
            let s = try await engine.post("/api/atlas/state", ["hypotheses": .from(workspace.hypotheses)])
            apply(s, animate: true)
        } catch {
            workspace.fail(error)
            if !workspace.hypotheses.isEmpty { workspace.hypotheses.removeLast() }
        }
    }

    /// What is known between two concepts, drawn on the map.
    private func relate(_ a: Int, _ b: Int) async {
        guard let engine = workspace.engine else { return }
        let A = canvas.graph.nodes[a], B = canvas.graph.nodes[b]
        do {
            let r = try await engine.post("/api/atlas/relation", ["from": .string(A.id), "to": .string(B.id), "hypotheses": .from(workspace.hypotheses)])
            showPath(r["known"][0]["via"])
            workspace.show(.relation(title: "\(A.name) · \(B.name)", result: r))
            canvas.fitPath([a, b])
        } catch {
            workspace.fail(error)
        }
    }

    private var hypothesesBar: some View {
        HStack(spacing: 8) {
            if !workspace.hypotheses.isEmpty {
                Text("Assuming").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            }
            ForEach(Array(workspace.hypotheses.enumerated()), id: \.offset) { i, h in
                HStack(spacing: 4) {
                    Text(h).font(.system(size: 12, design: .monospaced))
                    Button {
                        workspace.hypotheses.remove(at: i)
                        Task { await refresh() }
                    } label: { Image(systemName: "xmark").font(.system(size: 9, weight: .bold)) }
                        .buttonStyle(.plain)
                }
                .foregroundStyle(Color.hyp)
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(Capsule().fill(Color(nsColor: Palette.hyp).opacity(0.13)))
            }
            TextField(workspace.hypotheses.isEmpty ? "Assume…  holds(io), subset(np, p)" : "and…", text: $assume)
                .textFieldStyle(.plain)
                .font(.system(size: 12.5, design: .monospaced))
                .frame(width: 250)
                .onSubmit {
                    let parts = splitHypotheses(assume)
                    guard !parts.isEmpty else { return }
                    workspace.hypotheses += parts
                    assume = ""
                    Task { await refresh() }
                }
            if workspace.atlasFootprint != nil {
                HStack(spacing: 4) {
                    Text("Paper footprint").font(.caption)
                    Button { workspace.atlasFootprint = nil } label: { Image(systemName: "xmark").font(.system(size: 9, weight: .bold)) }.buttonStyle(.plain)
                }
                .padding(.horizontal, 9).padding(.vertical, 4)
                .background(Capsule().fill(Color.accentSoft))
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
        .background(.regularMaterial, in: Capsule())
        .overlay(Capsule().strokeBorder(Color.primary.opacity(0.08)))
    }

    @ViewBuilder
    private var worldsRow: some View {
        if !workspace.hypotheses.isEmpty {
            HStack(spacing: 6) {
                ForEach(Array(worlds.array.enumerated()), id: \.offset) { _, w in
                    let out = !w["excluded"].isNull
                    let inWorld = !w["at_least"].isNull
                    Button {
                        let proof = out ? w["excluded"] : w["at_least"]
                        guard !proof.isNull else { return }
                        workspace.show(.proofs(title: w["name"].str, text: w["summary"].str + (out ? "\n\nExcluded by the assumptions." : "\n\nAt least this world."), proofs: [proof]))
                    } label: {
                        Text(w["name"].str)
                            .font(.system(size: 12, weight: .medium))
                            .strikethrough(out)
                            .foregroundStyle(out ? Color.secondary : inWorld ? Color.ok : Color.primary)
                            .padding(.horizontal, 10).padding(.vertical, 4)
                            .background(Capsule().fill(inWorld ? Color(nsColor: Palette.okSoft) : Color.paper2.opacity(0.9)))
                    }
                    .buttonStyle(.plain)
                    .help(w["summary"].str)
                }
                if !contradictions.isEmpty {
                    Button {
                        workspace.show(.proofs(title: "Contradiction", text: "The assumptions contradict the knowledge base.", proofs: Array(contradictions.prefix(3))))
                    } label: { Badge(text: "contradiction", cls: "bad") }
                        .buttonStyle(.plain)
                }
            }
        }
    }

    private var legend: some View {
        HStack(spacing: 16) {
            legendItem(Color.ink, dash: false, "yields")
            legendItem(Color.bad, dash: true, "separated")
            legendItem(Color.muted, dash: false, "relates")
            Text("Click a concept · shift-click another to relate them · pinch or scroll to move")
                .font(.caption).foregroundStyle(.secondary)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 7)
        .background(.regularMaterial, in: Capsule())
    }

    private func legendItem(_ c: Color, dash: Bool, _ label: String) -> some View {
        HStack(spacing: 6) {
            Path { p in
                p.move(to: CGPoint(x: 0, y: 4))
                p.addLine(to: CGPoint(x: 20, y: 4))
            }
            .stroke(c, style: StrokeStyle(lineWidth: 1.5, dash: dash ? [3, 3] : []))
            .frame(width: 20, height: 8)
            Text(label).font(.caption)
        }
    }

    /// `holds(io), subset(np, p); holds(lwe)` into its parts, commas inside
    /// parentheses kept.
    private func splitHypotheses(_ s: String) -> [String] {
        var out: [String] = []
        var depth = 0
        var cur = ""
        for c in s {
            if c == "(" { depth += 1 }
            if c == ")" { depth -= 1 }
            if (c == "," && depth == 0) || c == ";" {
                out.append(cur)
                cur = ""
            } else {
                cur.append(c)
            }
        }
        out.append(cur)
        return out.map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
    }
}

struct AtlasRepresentable: NSViewRepresentable {
    let canvas: AtlasCanvas
    func makeNSView(context: Context) -> AtlasCanvas { canvas }
    func updateNSView(_ nsView: AtlasCanvas, context: Context) {}
}

/// The atlas, faint and enlarged, behind the desk.
struct AtlasBackdrop: View {
    @Environment(Workspace.self) private var workspace
    @State private var canvas = AtlasCanvas(backdrop: true)

    var body: some View {
        AtlasRepresentable(canvas: canvas)
            .task {
                if let base = await workspace.atlasBase() { canvas.setGraph(AtlasGraph(base: base)) }
            }
    }
}
