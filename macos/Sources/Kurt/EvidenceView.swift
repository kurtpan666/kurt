import KurtKit
import SwiftUI

/// What an answer rests on: the publications and hypotheses it cannot do
/// without, those another one can stand in for, and what was reported about
/// them since.
struct EvidenceView: View {
    let goal: JSON
    let hypotheses: JSON
    @Environment(Workspace.self) private var workspace
    @State private var found: JSON = .null

    var body: some View {
        let e = found["evidence"]
        VStack(alignment: .leading, spacing: 14) {
            if !e["results"].array.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    SectionTitle("What this rests on")
                    ForEach(Array(e["results"].array.enumerated()), id: \.offset) { _, x in result(x, found["works"][x["key"].str]) }
                }
            }
            if !e["hypotheses"].array.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    SectionTitle("Hypotheses")
                    ForEach(Array(e["hypotheses"].array.enumerated()), id: \.offset) { _, h in
                        line(h["text"].str, h["needed"].isTrue ? "needed" : "not needed", needed: h["needed"].isTrue).help(h["atom"].str)
                    }
                }
            }
            if !e["unproven"].array.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    SectionTitle("Taken without a proof")
                    ForEach(Array(e["unproven"].array.enumerated()), id: \.offset) { _, u in
                        line(u["text"].str, u["status"].str, needed: true)
                        if let note = u["note"].string { Text(note).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
                    }
                }
            }
        }
        .task {
            guard let engine = workspace.engine, !goal.isNull else { return }
            if let r = try? await engine.post("/api/ask/evidence", ["goal": goal, "hypotheses": hypotheses]) { found = r }
        }
    }

    private func result(_ x: JSON, _ work: JSON) -> some View {
        let instead = x["instead"].strings
        return VStack(alignment: .leading, spacing: 3) {
            line(x["used_for"].strings.joined(separator: "; "), x["essential"].isTrue ? "cannot do without" : "replaceable", needed: x["essential"].isTrue)
            FlowLayout(spacing: 6) {
                RefLink(key: x["key"].str)
                Text(x["citation"].str).font(.caption).foregroundStyle(.secondary)
                if let v = PaperText.standing(work) { Badge(text: v.word, cls: v.cls.rawValue) }
            }
            if !instead.isEmpty {
                HStack(spacing: 4) {
                    Text("Without it, by way of").font(.caption).foregroundStyle(.secondary)
                    ForEach(instead, id: \.self) { RefLink(key: $0) }
                }
            }
            ForEach(work["reported"].strings, id: \.self) { r in
                Text(r).font(.caption).foregroundStyle(Color.bad).fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func line(_ text: String, _ word: String, needed: Bool) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            scripted(text, size: 14, names: true).foregroundStyle(Color.ink).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 6)
            Text(word).font(.caption.weight(needed ? .semibold : .regular)).foregroundStyle(needed ? Color.ink2 : Color.muted)
        }
    }
}
