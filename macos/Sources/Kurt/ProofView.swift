import AppKit
import KurtKit
import SwiftUI

/// A kernel-checked derivation, line by line, with its seal and the
/// independent re-checks in Coq, Lean and Isabelle.
struct ProofView: View {
    let proof: JSON
    var compact = false
    @Environment(Workspace.self) private var workspace
    @State private var running: String?
    @State private var outcome: (ok: Bool, text: String)?
    @State private var missing: (tool: String, file: String, text: String)?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 5) {
                ForEach(Array(proof["steps"].array.enumerated()), id: \.offset) { i, s in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("\(i + 1)")
                            .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                            .foregroundStyle(.tertiary)
                            .frame(width: 18, alignment: .trailing)
                        Text(s["text"].str)
                            .font(Fonts.serif(14))
                            .foregroundStyle(s["by"].string == "hypothesis" ? Color.hyp : Color.ink)
                            .fixedSize(horizontal: false, vertical: true)
                            .help(s["atom"].str)
                        Spacer(minLength: 6)
                        justification(s)
                    }
                }
            }
            seal
            if !compact {
                HStack(spacing: 10) {
                    Text("Re-check with").font(.caption).foregroundStyle(.secondary)
                    ForEach(["coq", "lean", "isabelle"], id: \.self) { t in
                        Button(running == t ? "…" : t == "coq" ? "Coq" : t == "lean" ? "Lean" : "Isabelle") { Task { await recheck(t) } }
                            .buttonStyle(.link)
                            .font(.caption)
                            .disabled(running != nil)
                    }
                }
                if let outcome {
                    Label(outcome.text, systemImage: outcome.ok ? "checkmark.circle.fill" : "xmark.circle.fill")
                        .font(.caption)
                        .foregroundStyle(outcome.ok ? Color.ok : Color.bad)
                }
                if let missing {
                    HStack(spacing: 4) {
                        Text("\(missing.tool) is not installed.").font(.caption).foregroundStyle(.secondary)
                        Button("Save \(missing.file)") { workspace.newFile(missing.file, missing.text) }.buttonStyle(.link).font(.caption)
                        Text("to check it elsewhere.").font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            let alternatives = proof["alternatives"].array
            if !alternatives.isEmpty {
                DisclosureGroup("\(alternatives.count) other derivation\(alternatives.count > 1 ? "s" : "")") {
                    VStack(alignment: .leading, spacing: 14) {
                        ForEach(Array(alternatives.enumerated()), id: \.offset) { _, a in ProofView(proof: a, compact: true) }
                    }
                    .padding(.top, 6)
                }
                .font(.callout)
            }
        }
    }

    @ViewBuilder
    private func justification(_ s: JSON) -> some View {
        switch s["by"].str {
        case "axiom":
            let cites = s["cite"].strings
            if cites.isEmpty {
                Text("fact").font(.caption).foregroundStyle(.tertiary)
            } else {
                HStack(spacing: 4) {
                    ForEach(cites, id: \.self) { c in RefLink(key: c) }
                }
            }
        case "hypothesis":
            Text("assumed").font(.caption).foregroundStyle(Color.hyp)
        case "rule":
            Text(s["from"].array.compactMap(\.int).map { String($0 + 1) }.joined(separator: ", ") + " ⊢")
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(.secondary)
        default:
            Text("built in").font(.caption).foregroundStyle(.tertiary)
        }
    }

    @ViewBuilder
    private var seal: some View {
        if proof["verified"].isTrue {
            let digest = proof["kernel"]["digest"].str.replacingOccurrences(of: "sha256:", with: "").prefix(10)
            HStack(spacing: 7) {
                Text("⊢").font(.system(size: 13, weight: .bold, design: .serif))
                Text("kernel-checked").font(.caption.weight(.semibold))
                if !digest.isEmpty { Text(digest).font(.system(size: 10.5, design: .monospaced)).foregroundStyle(.secondary) }
                if proof["conditional"].isTrue { Text("under the assumptions").font(.caption).foregroundStyle(Color.hyp) }
            }
            .foregroundStyle(Color.ok)
            .padding(.horizontal, 9)
            .padding(.vertical, 4)
            .background(Capsule().fill(Color(nsColor: Palette.okSoft)))
            .help("The trusted kernel re-checked this derivation · \(proof["kernel"]["digest"].str)")
        } else {
            Label("not verified: \(proof["error"].str)", systemImage: "xmark.seal").font(.caption).foregroundStyle(Color.bad)
        }
    }

    private func recheck(_ target: String) async {
        guard let engine = workspace.engine else { return }
        running = target
        defer { running = nil }
        outcome = nil
        missing = nil
        do {
            let r = try await engine.post("/api/proof/run", ["certificate": proof["certificate"], "target": .string(target)])
            let ok = r["verdict"].string == "verified"
            outcome = (ok, "\(r["tool"].str) \(ok ? "accepted the proof" : ": \(r["verdict"].str)") · \(r["duration_ms"].int ?? 0) ms")
        } catch let e as EngineError where e.status == 503 {
            if let x = try? await engine.post("/api/proof/export", ["certificate": proof["certificate"], "target": .string(target)]) {
                missing = (x["tool"].str, x["file_name"].str, x["text"].str)
            }
        } catch {
            workspace.fail(error)
        }
    }
}

/// A reference of the knowledge base, opened in the inspector.
struct RefLink: View {
    let key: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        Button(key) { workspace.show(.reference(key), push: true) }
            .buttonStyle(.link)
            .font(.system(size: 11, design: .monospaced))
    }
}

/// A concept, opened in the inspector.
struct ConceptLink: View {
    let id: String
    var name: String?
    @Environment(Workspace.self) private var workspace

    var body: some View {
        Button(name ?? id) { workspace.showConcept(id, push: true) }
            .buttonStyle(.link)
    }
}

struct ChipItem: Identifiable {
    let id: String
    let label: String
    var help = ""
}

struct Chips: View {
    let items: [ChipItem]
    var action: (String) -> Void

    var body: some View {
        FlowLayout(spacing: 6) {
            ForEach(items) { item in
                Button(item.label) { action(item.id) }
                    .buttonStyle(.plain)
                    .font(.callout)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 3)
                    .background(Capsule().fill(Color.paper2))
                    .overlay(Capsule().strokeBorder(Color.rule))
                    .help(item.help)
            }
        }
    }
}

/// Lays its children out in rows, wrapping like words.
struct FlowLayout: Layout {
    var spacing: CGFloat = 6

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 400
        var x: CGFloat = 0
        var y: CGFloat = 0
        var row: CGFloat = 0
        var widest: CGFloat = 0
        for v in subviews {
            let s = measure(v, width)
            if x > 0 && x + s.width > width {
                y += row + spacing
                x = 0
                row = 0
            }
            x += s.width + spacing
            widest = max(widest, x - spacing)
            row = max(row, s.height)
        }
        return CGSize(width: min(width, widest), height: y + row)
    }

    /// A child's natural size, or, when wider than the row, its size wrapped to it.
    private func measure(_ v: LayoutSubview, _ width: CGFloat) -> CGSize {
        let s = v.sizeThatFits(.unspecified)
        return s.width <= width ? s : v.sizeThatFits(ProposedViewSize(width: width, height: nil))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var row: CGFloat = 0
        for v in subviews {
            let s = measure(v, bounds.width)
            if x > bounds.minX && x + s.width > bounds.maxX {
                y += row + spacing
                x = bounds.minX
                row = 0
            }
            v.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(s))
            x += s.width + spacing
            row = max(row, s.height)
        }
    }
}

struct SectionTitle: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text.uppercased())
            .font(.system(size: 10.5, weight: .semibold))
            .tracking(0.6)
            .foregroundStyle(.secondary)
            .padding(.top, 6)
    }
}
