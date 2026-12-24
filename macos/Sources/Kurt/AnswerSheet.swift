import KurtKit
import SwiftUI

/// A question, answered by derivations the kernel has checked.
struct AnswerSheet: View {
    let question: String
    @Environment(Workspace.self) private var workspace
    @State private var result: JSON?
    @State private var oracle: JSON?
    @State private var failure: String?
    @State private var noQuery = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                Text(question)
                    .font(Fonts.serif(30, weight: .medium))
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                if let failure {
                    Text(failure).foregroundStyle(.secondary)
                } else if noQuery {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Kurt could not turn this into a query.").font(.headline)
                        Text("Try naming the objects: “Does OWF imply PKE?”, “What follows from LWE?”, or a query such as `implies_bb(owf, X)`.")
                            .foregroundStyle(.secondary)
                    }
                } else if let oracle {
                    oracleView(oracle)
                } else if let r = result {
                    answer(r)
                } else {
                    ProgressView().controlSize(.small)
                }
            }
            .padding(.horizontal, 48)
            .padding(.vertical, 40)
            .frame(maxWidth: 820, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .background(Color.paper)
        .task { await load() }
    }

    private func load() async {
        guard let engine = workspace.engine else { return }
        do {
            let r = try await engine.post("/api/ask", ["question": .string(question), "hypotheses": .from(workspace.hypotheses)])
            if r["response"].isNull {
                if !workspace.status["oracle"].isNull {
                    oracle = try await engine.post("/api/oracle", ["question": .string(question)])
                } else {
                    noQuery = true
                }
                return
            }
            result = r
        } catch {
            failure = error.localizedDescription
        }
    }

    @ViewBuilder
    private func answer(_ r: JSON) -> some View {
        let resp = r["response"]
        let answers = resp["answers"].array
        let vars = answers.first?["bindings"].keys ?? []
        FlowLayout(spacing: 6) {
            Text(r["interpretation"]["reading"].str).foregroundStyle(.secondary)
            Text(r["query"].str)
                .font(.system(.callout, design: .monospaced))
                .padding(.horizontal, 7)
                .padding(.vertical, 2)
                .background(RoundedRectangle(cornerRadius: 5).fill(Color.paper2))
            // Those of the question are in its reading; these come from the atlas.
            let asked = r["interpretation"]["hypotheses"].strings
            ForEach(Array(r["assumed"].array.filter { !asked.contains($0["atom"].str) }.enumerated()), id: \.offset) { _, h in
                Text("assuming " + h["text"].str).font(.caption).foregroundStyle(Color.hyp)
                    .padding(.horizontal, 7).padding(.vertical, 2)
                    .background(Capsule().fill(Color(nsColor: Palette.hyp).opacity(0.12)))
                    .help(h["atom"].str)
            }
        }
        if let c = resp["contradictions"].array.first {
            VStack(alignment: .leading, spacing: 8) {
                HStack { Badge(text: "contradiction", cls: "bad"); Text("The assumptions contradict the knowledge base.") }
                ProofView(proof: c)
            }
            .padding(14)
            .background(RoundedRectangle(cornerRadius: 10).fill(Color(nsColor: Palette.badSoft)))
        }
        if answers.isEmpty {
            Text("No derivation").font(Fonts.serif(40, weight: .semibold)).foregroundStyle(Color.bad)
            if !resp["why_not"].isNull { WhyNot(value: resp["why_not"]) }
        } else if vars.isEmpty {
            HStack(alignment: .firstTextBaseline, spacing: 14) {
                Text("Yes").font(Fonts.serif(48, weight: .semibold)).foregroundStyle(Color.ok)
                Text("derived and checked by the kernel").foregroundStyle(.secondary)
            }
            ProofView(proof: answers[0]["proofs"][0])
                .padding(18)
                .background(RoundedRectangle(cornerRadius: 12).fill(Color.panel))
                .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Color.rule))
            EvidenceView(goal: answers[0]["proofs"][0]["goal"], hypotheses: r["hypotheses"])
        } else {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(answers.enumerated()), id: \.offset) { _, a in
                    DisclosureGroup {
                        VStack(alignment: .leading, spacing: 14) {
                            ProofView(proof: a["proofs"][0])
                            EvidenceView(goal: a["proofs"][0]["goal"], hypotheses: r["hypotheses"])
                        }
                        .padding(.vertical, 8)
                    } label: {
                        HStack(spacing: 10) {
                            ForEach(vars, id: \.self) { v in
                                Text(a["bindings"][v]["label"].str).font(Fonts.serif(17, weight: .medium))
                            }
                            Text("⊢").foregroundStyle(Color.ok).font(.system(size: 13, weight: .bold, design: .serif))
                        }
                    }
                    .padding(.vertical, 4)
                    Divider()
                }
            }
            if resp["truncated"].isTrue { Text("More answers exist.").foregroundStyle(.secondary) }
        }
    }

    @ViewBuilder
    private func oracleView(_ r: JSON) -> some View {
        Text("No pattern matched; \(r["model"].str) proposed queries. Only what the kernel checked is shown as true.")
            .foregroundStyle(.secondary)
        ForEach(Array(r["results"].array.enumerated()), id: \.offset) { _, x in
            DisclosureGroup {
                if !x["response"]["answers"][0]["proofs"][0].isNull {
                    ProofView(proof: x["response"]["answers"][0]["proofs"][0]).padding(.vertical, 8)
                }
            } label: {
                HStack {
                    Text(x["proposal"]["query"].str).font(.system(.callout, design: .monospaced))
                    Badge(text: x["status"].str.replacingOccurrences(of: "_", with: " "), cls: x["status"].str == "verified" ? "ok" : "open")
                }
            }
        }
    }
}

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
            Text(text).font(Fonts.serif(14)).foregroundStyle(Color.ink).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 6)
            Text(word).font(.caption.weight(needed ? .semibold : .regular)).foregroundStyle(needed ? Color.ink2 : Color.muted)
        }
    }
}

/// Why the knowledge base derives nothing: what is missing, as an indented list.
struct WhyNot: View {
    let value: JSON

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            SectionTitle("Why not")
            Text(lines().joined(separator: "\n"))
                .font(.system(size: 12, design: .monospaced))
                .foregroundStyle(Color.ink2)
                .textSelection(.enabled)
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 8).fill(Color.paper2))
        }
    }

    private func lines() -> [String] {
        var out: [String] = []
        func walk(_ x: JSON, _ depth: Int) {
            guard depth <= 3 else { return }
            if let t = x["text"].string ?? x["reason"].string { out.append(String(repeating: "  ", count: depth) + t) }
            for k in ["missing", "candidates", "premises", "children"] {
                for y in x[k].array.prefix(6) {
                    if let s = y.string { out.append(String(repeating: "  ", count: depth + 1) + s) } else { walk(y, depth + 1) }
                }
            }
        }
        walk(value, 0)
        return out.isEmpty ? [value.text(pretty: true)] : out
    }
}
