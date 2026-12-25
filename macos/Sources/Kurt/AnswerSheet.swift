import KurtKit
import SwiftUI

/// A question, answered by derivations the kernel has checked.
struct AnswerSheet: View {
    let question: String
    @Environment(Workspace.self) private var workspace
    @State private var result: JSON?
    @State private var failure: String?
    /// What Claude makes of a question that Kurt cannot read.
    @State private var read: Reading = .notAsked

    private enum Reading {
        case notAsked, underway
        case done(JSON)
        case failed(String)
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                scripted(question, size: 30, names: true) { Fonts.serif($0, weight: .medium) }
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                if let failure {
                    Text(failure).foregroundStyle(.secondary)
                } else if let r = result {
                    heading(r)
                    contradiction(r)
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
            result = r
            guard r["response"].isNull, r["scenario"].isNull, await ClaudeAccount.shared.readsQuestions() else { return }
            read = .underway
            do {
                read = .done(try await engine.post("/api/oracle", ["question": .string(question)]))
            } catch {
                read = .failed(ClaudeText.sentence(error.localizedDescription))
            }
        } catch {
            failure = error.localizedDescription
        }
    }

    /// How the question was read, and under what assumptions.
    @ViewBuilder
    private func heading(_ r: JSON) -> some View {
        let read = r["interpretation"]
        if read["intent"]["intent"].string != "unknown" {
            // Those of the question are in its reading; these come from the atlas.
            let asked = read["hypotheses"].strings
            let more = r["assumed"].array.filter { !asked.contains($0["atom"].str) }
            FlowLayout(spacing: 6) {
                Text(read["reading"].str).foregroundStyle(.secondary)
                if let query = r["query"].string {
                    Text(query)
                        .font(.system(.callout, design: .monospaced))
                        .textSelection(.enabled)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(RoundedRectangle(cornerRadius: 5).fill(Color.paper2))
                }
                ForEach(Array(more.enumerated()), id: \.offset) { _, h in
                    Text("assuming " + h["clause"].str)
                        .font(.caption)
                        .foregroundStyle(Color.hyp)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(Capsule().fill(Color(nsColor: Palette.hyp).opacity(0.12)))
                        .help(h["atom"].str)
                }
            }
        }
    }

    @ViewBuilder
    private func contradiction(_ r: JSON) -> some View {
        let found = r["response"]["contradictions"].array + r["scenario"]["contradictions"].array
        if let c = found.first {
            VStack(alignment: .leading, spacing: 8) {
                HStack { Badge(text: "contradiction", cls: "bad"); Text("The assumptions contradict the knowledge base.") }
                ProofView(proof: c)
            }
            .padding(14)
            .background(RoundedRectangle(cornerRadius: 10).fill(Color(nsColor: Palette.badSoft)))
        }
    }

    @ViewBuilder
    private func answer(_ r: JSON) -> some View {
        let response = r["response"]
        let intent = r["interpretation"]["intent"]
        if !r["scenario"].isNull {
            ScenarioView(scenario: r["scenario"], hypotheses: r["hypotheses"].strings, worldsOnly: intent["intent"].string == "worlds")
        } else if response.isNull {
            unread(named: r["named"].array, papers: r["papers"].array.map { PaperHit($0) })
        } else if intent["intent"].string == "explain" {
            ConceptPage(id: intent["of"].str)
        } else if !response["decision"].isNull {
            DecisionView(response: response, hypotheses: r["hypotheses"])
        } else {
            AnswerList(response: response, hypotheses: r["hypotheses"])
        }
    }

    /// What the knowledge base cannot answer may still be a question on
    /// which papers of the library help.
    private func unread(named: [JSON], papers: [PaperHit]) -> some View {
        VStack(alignment: .leading, spacing: 22) {
            VStack(alignment: .leading, spacing: 6) {
                Text(papers.isEmpty ? "Not understood" : "For the library")
                    .font(Fonts.serif(36, weight: .semibold))
                    .foregroundStyle(Color.muted)
                Text("The knowledge base reads questions such as “Does OWF imply PKE?”, “What breaks if LWE is easy?” or “What if P = NP?”, and queries such as implies_bb(owf, X).")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            reread
            if !papers.isEmpty {
                VStack(alignment: .leading, spacing: 2) {
                    NamedHeading("Papers that may help")
                    ForEach(papers) { PaperRow(hit: $0) }
                }
            }
            if !named.isEmpty {
                VStack(alignment: .leading, spacing: 8) {
                    NamedHeading("What Kurt knows of")
                    NamedChips(items: named)
                }
            }
        }
    }

    /// The questions that Claude takes this one for, if it may, with Kurt's
    /// own answers.
    @ViewBuilder
    private var reread: some View {
        switch read {
        case .notAsked:
            EmptyView()
        case .underway:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Claude puts it into Kurt’s terms…").foregroundStyle(.secondary)
            }
        case .failed(let why):
            Text("Claude could not read it either. \(why)").foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        case .done(let r):
            let asked = r["results"].array.filter { $0["status"].string != "invalid" }
            VStack(alignment: .leading, spacing: 8) {
                NamedHeading(asked.isEmpty ? "Claude finds no question for Kurt in it" : "As Claude reads it")
                ForEach(Array(asked.enumerated()), id: \.offset) { _, x in ProposalRow(result: x) }
                if !asked.isEmpty {
                    Text("Claude chose the questions. The answers are Kurt’s own, derived and checked as always.").font(.callout).foregroundStyle(.secondary)
                }
            }
        }
    }
}

/// A question that Claude proposes in the place of one that Kurt cannot
/// read, and Kurt's answer.
private struct ProposalRow: View {
    let result: JSON
    @State private var open = false

    private var response: JSON { result["response"] }

    private var verdict: (word: String, cls: String) {
        switch response["decision"].string {
        case "yes": return ("yes", "ok")
        case "no": return ("no", "bad")
        case "no_black_box": return ("not black-box", "bad")
        case "unrecorded": return ("not stated", "none")
        case .some: return ("not known", "open")
        case nil:
            let n = response["answers"].array.count
            return (n == 1 ? "1 answer" : "\(n)\(response["truncated"].isTrue ? "+" : "") answers", n > 0 ? "ok" : "open")
        }
    }

    var body: some View {
        DisclosureGroup(isExpanded: $open) {
            Group {
                if response["decision"].isNull {
                    AnswerList(response: response, hypotheses: result["proposal"]["hypotheses"])
                } else {
                    DecisionView(response: response, hypotheses: result["proposal"]["hypotheses"])
                }
            }
            .padding(.vertical, 12)
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(result["proposal"]["rationale"].str).font(Fonts.serif(16)).foregroundStyle(Color.ink).fixedSize(horizontal: false, vertical: true)
                    Badge(text: verdict.word, cls: verdict.cls)
                }
                Text(([result["proposal"]["query"].str] + result["proposal"]["hypotheses"].strings.map { "assuming \($0)" }).joined(separator: ", "))
                    .font(.system(.caption, design: .monospaced))
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
            .contentShape(Rectangle())
            .onTapGesture { open.toggle() }
        }
        .padding(.vertical, 4)
    }
}

/// Yes, no or not known: what was derived, and what is known around a
/// question that has no derivation.
struct DecisionView: View {
    let response: JSON
    let hypotheses: JSON
    @Environment(Workspace.self) private var workspace
    @State private var settles: [JSON] = []

    private struct Word {
        let text: String
        let note: String
        let color: Color
        var size: CGFloat = 48
    }

    private var around: JSON { response["around"] }

    /// The derivations of the statement, or else of its opposite.
    private var proofs: [JSON] {
        let yes = response["answers"][0]["proofs"].array
        return yes.isEmpty ? around["against"].array : yes
    }

    private static func isAssumed(_ proof: JSON) -> Bool {
        proof["steps"].array.count == 1 && proof["conditional"].isTrue
    }

    private var word: Word {
        switch response["decision"].str {
        case "yes":
            return Word(text: "Yes", note: "derived and checked by the kernel", color: .ok)
        case "no":
            let given = proofs.allSatisfy { Self.isAssumed($0) }
            return Word(text: "No", note: given ? "the assumptions say otherwise" : "the opposite is derived and checked by the kernel", color: .bad)
        case "no_black_box":
            return Word(text: "Not by a black-box construction", note: "other techniques are not ruled out", color: .bad, size: 32)
        case "unrecorded":
            return Word(text: "Not stated", note: "the knowledge base does not say so, and there is nothing to derive it from", color: .muted, size: 36)
        default:
            return Word(text: "Not known", note: "Kurt can derive neither this nor its opposite from the results it knows", color: .warn, size: 36)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            VStack(alignment: .leading, spacing: 4) {
                Text(word.text).font(Fonts.serif(word.size, weight: .semibold)).foregroundStyle(word.color).fixedSize(horizontal: false, vertical: true)
                Text(word.note).foregroundStyle(.secondary)
            }
            ForEach(Array(proofs.enumerated()), id: \.offset) { _, p in
                ProofView(proof: p)
                    .padding(18)
                    .background(RoundedRectangle(cornerRadius: 12).fill(Color.panel))
                    .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Color.rule))
                if !Self.isAssumed(p) { EvidenceView(goal: p["goal"], hypotheses: hypotheses) }
            }
            together
            openQuestions
            whatWouldSettleIt
            ForEach(Array(around["sides"].array.enumerated()), id: \.offset) { _, s in
                VStack(alignment: .leading, spacing: 8) {
                    NamedHeading(s["heading"].str)
                    NamedChips(items: s["items"].array, more: s["more"].int ?? 0)
                }
            }
        }
        .task { await settle() }
    }

    @ViewBuilder
    private var together: some View {
        let list = around["together"].array
        if !list.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                NamedHeading("It is known with something more")
                ForEach(Array(list.enumerated()), id: \.offset) { _, t in
                    FlowLayout(spacing: 8) {
                        scripted(t["text"].str, size: 15, names: true).foregroundStyle(Color.ink)
                        ForEach(t["cite"].strings, id: \.self) { RefLink(key: $0) }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var openQuestions: some View {
        ForEach(Array(around["open"].array.enumerated()), id: \.offset) { _, q in
            VStack(alignment: .leading, spacing: 8) {
                NamedHeading("An open question")
                scripted(q["name"].str, size: 20, names: true) { Fonts.serif($0, weight: .medium) }.foregroundStyle(Color.ink)
                scripted(q["summary"].str, size: 15, prose: true)
                    .foregroundStyle(Color.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                if !q["barriers"].array.isEmpty {
                    NamedHeading("In the way of an answer")
                    NamedChips(items: q["barriers"].array)
                }
            }
        }
    }

    @ViewBuilder
    private var whatWouldSettleIt: some View {
        if !settles.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                NamedHeading("What would settle it")
                ForEach(Array(settles.enumerated()), id: \.offset) { _, s in
                    let yes = s["decision"].string == "yes"
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Badge(text: yes ? "yes" : "no", cls: yes ? "ok" : "bad")
                        scripted("if " + s["text"].str, size: 15, names: true)
                            .foregroundStyle(Color.ink)
                            .fixedSize(horizontal: false, vertical: true)
                            .help(s["atom"].str)
                        ForEach(s["cite"].strings, id: \.self) { RefLink(key: $0) }
                    }
                }
            }
        }
    }

    /// The assumptions that would decide an open question; the engine tries
    /// one after the other, so they come after the answer.
    private func settle() async {
        guard response["decision"].string == "open", let engine = workspace.engine else { return }
        if let r = try? await engine.post("/api/ask/settle", ["goal": around["goal"], "hypotheses": hypotheses]) {
            settles = r["settles"].array
        }
    }
}

/// Every answer to a question that asks for a list, each with its derivation.
struct AnswerList: View {
    let response: JSON
    let hypotheses: JSON

    var body: some View {
        let answers = response["answers"].array
        if answers.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Text("Nothing known").font(Fonts.serif(36, weight: .semibold)).foregroundStyle(Color.warn)
                Text("The knowledge base has no answer to this.").foregroundStyle(.secondary)
            }
        } else {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(answers.enumerated()), id: \.offset) { _, a in
                    row(a)
                    Divider()
                }
                if response["truncated"].isTrue { Text("More answers exist.").foregroundStyle(.secondary) }
            }
        }
    }

    private func row(_ a: JSON) -> some View {
        // That the answer is an assumption, when assumptions were asked for,
        // needs no proof.
        let proofs = a["proofs"].array.filter { !$0["goal"].str.hasPrefix("kind(") }
        let name = a["bindings"].keys.map { a["bindings"][$0]["label"].str }.joined(separator: ", ")
        let cites = unique(proofs.flatMap { $0["citations"].strings })
        return DisclosureGroup {
            VStack(alignment: .leading, spacing: 14) {
                ForEach(Array(proofs.enumerated()), id: \.offset) { _, p in
                    ProofView(proof: p)
                    EvidenceView(goal: p["goal"], hypotheses: hypotheses)
                }
            }
            .padding(.vertical, 8)
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                scripted(name, size: 17, names: true) { Fonts.serif($0, weight: .medium) }
                Text("⊢").foregroundStyle(Color.ok).font(.system(size: 13, weight: .bold, design: .serif))
                Spacer(minLength: 12)
                ForEach(Array(cites.prefix(4)), id: \.self) { RefLink(key: $0) }
                if cites.count > 4 { Text("+\(cites.count - 4)").font(.caption).foregroundStyle(.secondary) }
            }
        }
        .padding(.vertical, 4)
    }
}

/// What assumptions change: the classes that become one, what then exists
/// and what does not, and which of Impagliazzo's worlds remain.
struct ScenarioView: View {
    let scenario: JSON
    let hypotheses: [String]
    let worldsOnly: Bool
    @Environment(Workspace.self) private var workspace

    private static let shown = 24

    var body: some View {
        let worlds = scenario["worlds"].array
        VStack(alignment: .leading, spacing: 24) {
            if worldsOnly {
                if !decided {
                    Text("Nothing here rules any of them out: which one is ours is open.").foregroundStyle(.secondary)
                }
                worldList(worlds)
            } else {
                changes
                if decided {
                    VStack(alignment: .leading, spacing: 14) {
                        NamedHeading("Impagliazzo’s worlds")
                        worldList(worlds)
                    }
                }
            }
            if !hypotheses.isEmpty {
                Button {
                    workspace.hypotheses = hypotheses
                    workspace.showAtlas()
                } label: {
                    Label("Show on the Map", systemImage: "point.3.connected.trianglepath.dotted")
                }
            }
        }
    }

    /// Whether anything is known of the worlds.
    private var decided: Bool {
        scenario["worlds"].array.contains { !$0["excluded"].isNull || !$0["at_least"].isNull }
    }

    @ViewBuilder
    private var changes: some View {
        let equal = scenario["equal"].array
        let apart = scenario["apart"].array
        let stand = scenario["stand"].array
        let secure = scenario["secure"].array
        let fall = scenario["fall"].array
        let lose = scenario["lose"].array
        let nothing = [equal, apart, stand, secure, fall, lose].allSatisfy { $0.isEmpty }
        if nothing && !decided {
            Text("Nothing that Kurt can derive.").foregroundStyle(.secondary)
        }
        if !equal.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                NamedHeading("One and the same class")
                ForEach(Array(equal.enumerated()), id: \.offset) { _, set in
                    scripted(set.array.map { $0["name"].str }.joined(separator: " = "), size: 19, names: true) { Fonts.serif($0, weight: .medium) }
                        .foregroundStyle(Color.ink)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
            }
        }
        if !apart.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                NamedHeading("Different classes")
                scripted(apart.map { $0["name"].str }.joined(separator: ",  "), size: 19, names: true) { Fonts.serif($0, weight: .medium) }
                    .foregroundStyle(Color.ink)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
        }
        if !stand.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                NamedHeading("Then these exist or hold")
                NamedChips(items: Array(stand.prefix(Self.shown)), more: max(0, stand.count - Self.shown))
            }
        }
        if !secure.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                NamedHeading("Then these are proven secure")
                NamedChips(items: Array(secure.prefix(Self.shown)), more: max(0, secure.count - Self.shown))
            }
        }
        if !fall.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                NamedHeading("Then these do not exist or hold")
                NamedChips(items: Array(fall.prefix(Self.shown)), more: max(0, fall.count - Self.shown))
            }
        }
        if !lose.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                NamedHeading("Then these lose their proof of security")
                NamedChips(items: Array(lose.prefix(Self.shown)), more: max(0, lose.count - Self.shown))
            }
        }
    }

    private func worldList(_ worlds: [JSON]) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            ForEach(Array(worlds.enumerated()), id: \.offset) { _, w in world(w) }
        }
    }

    private func world(_ w: JSON) -> some View {
        let out = !w["excluded"].isNull
        let least = !w["at_least"].isNull
        let proof = out ? w["excluded"] : w["at_least"]
        return VStack(alignment: .leading, spacing: 5) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Text(w["name"].str)
                    .font(Fonts.serif(20, weight: .medium))
                    .strikethrough(out)
                    .foregroundStyle(out ? Color.muted : Color.ink)
                Badge(text: out ? "excluded" : least ? "at least this" : "possible", cls: out ? "bad" : least ? "ok" : "none")
            }
            Text(w["summary"].str).foregroundStyle(out ? Color.muted : Color.ink2).fixedSize(horizontal: false, vertical: true)
            if !proof.isNull {
                DisclosureGroup("Why") {
                    ProofView(proof: proof, compact: true).padding(.vertical, 8)
                }
                .font(.callout)
                .foregroundStyle(.secondary)
            }
        }
    }
}

/// A heading that may name concepts, and so keeps its letters as they are.
struct NamedHeading: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).font(.callout.weight(.semibold)).foregroundStyle(.secondary).padding(.top, 4)
    }
}

/// Concepts, each with the publications that connect it to what was asked.
struct NamedChips: View {
    let items: [JSON]
    var more = 0
    /// The question that has them all for an answer.
    var question: String?
    @Environment(Workspace.self) private var workspace

    var body: some View {
        FlowLayout(spacing: 6) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, n in
                HStack(spacing: 6) {
                    Button(n["name"].str) { workspace.showConcept(n["id"].str, push: true) }
                        .buttonStyle(.plain)
                        .font(.callout)
                        .help(n["note"].str)
                    ForEach(n["cite"].strings, id: \.self) { RefLink(key: $0) }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 3)
                .background(Capsule().fill(Color.paper2))
                .overlay(Capsule().strokeBorder(Color.rule))
            }
            if more > 0 {
                if let question {
                    Button("and \(more) more") { workspace.ask(question) }
                        .buttonStyle(.link).font(.callout).padding(.vertical, 3).help(question)
                } else {
                    Text("and \(more) more").font(.callout).foregroundStyle(.secondary).padding(.vertical, 3)
                }
            }
        }
    }
}
