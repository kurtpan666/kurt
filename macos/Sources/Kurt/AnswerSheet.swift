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
            ForEach(r["hypotheses"].strings, id: \.self) { h in
                Text(h).font(.system(.caption, design: .monospaced)).foregroundStyle(Color.hyp)
                    .padding(.horizontal, 7).padding(.vertical, 2)
                    .background(Capsule().fill(Color(nsColor: Palette.hyp).opacity(0.12)))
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
        } else {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(answers.enumerated()), id: \.offset) { _, a in
                    DisclosureGroup {
                        ProofView(proof: a["proofs"][0]).padding(.vertical, 8)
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
