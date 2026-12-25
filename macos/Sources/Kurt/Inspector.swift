import AppKit
import KurtKit
import SwiftUI

/// The inspector: what Kurt has to say about what was chosen. Pages stack,
/// so that a concept opened from a card can be gone back from.
struct InspectorView: View {
    @Environment(Workspace.self) private var workspace

    var body: some View {
        VStack(spacing: 0) {
            if let page = workspace.inspector.last {
                HStack(spacing: 6) {
                    if workspace.inspector.count > 1 {
                        Button { workspace.inspectorBack() } label: { Image(systemName: "chevron.left") }
                            .buttonStyle(.borderless)
                            .help("Back")
                    }
                    Spacer()
                }
                .padding(.horizontal, 12)
                .frame(height: workspace.inspector.count > 1 ? 30 : 6)
                ScrollView {
                    InspectorPageView(page: page)
                        .id(page.id)
                        .padding(.horizontal, 18)
                        .padding(.bottom, 30)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            } else {
                ContentUnavailableView("Nothing chosen", systemImage: "sidebar.right", description: Text("Click a concept, a verdict or a passage to see what Kurt knows about it."))
            }
        }
        .background(Color.paper)
    }
}

struct InspectorPageView: View {
    let page: InspectorPage

    var body: some View {
        switch page {
        case .concept(let id): ConceptPage(id: id)
        case .reference(let key): ReferencePage(key: key)
        case .statement(let a, let id, let dir): StatementPage(analysis: a, id: id, dir: dir)
        case .overview(let a, let path, let dir): OverviewPage(analysis: a, path: path, dir: dir)
        case .snippet(let text): SnippetPage(text: text)
        case .paper(let id): PaperPage(id: id, aside: true)
        case .citation(let key, let text, let url): CitationPage(key: key, text: text, url: url)
        case .relation(let title, let r): RelationPage(title: title, result: r)
        case .openQuestions(let name, let list): OpenQuestionsPage(name: name, list: list)
        case .proofs(let title, let text, let proofs): ProofsPage(title: title, text: text, proofs: proofs)
        case .link(let l, let links): LinkPage(link: l, links: links)
        case .editLink(let l, let links, let fresh): LinkEditor(link: l, links: links, fresh: fresh)
        case .linksOverview(let links): LinksOverview(links: links)
        }
    }
}

struct PageTitle: View {
    let text: String
    var subtitle: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            scripted(text, size: 22, prose: true) { Fonts.serif($0, weight: .semibold) }.fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            if let subtitle, !subtitle.isEmpty { Text(subtitle).font(.callout).foregroundStyle(.secondary) }
        }
        .padding(.bottom, 4)
    }
}

/// A page whose content the engine answers.
struct AsyncPage<Content: View>: View {
    let load: () async throws -> JSON
    @ViewBuilder let content: (JSON) -> Content
    @State private var value: JSON?
    @State private var failure: String?

    var body: some View {
        Group {
            if let value {
                content(value)
            } else if let failure {
                Text(failure).foregroundStyle(.secondary)
            } else {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity).padding(30)
            }
        }
        .task {
            do { value = try await load() } catch { failure = error.localizedDescription }
        }
    }
}

// MARK: - Concepts and references

private let kindWords: [String: String] = [
    "primitive": "primitive", "assumption": "assumption", "model": "model", "notion": "security notion", "class": "complexity class",
    "world": "world", "problem": "problem", "construction": "construction", "technique": "technique", "question": "open question",
    "barrier": "barrier", "protocol": "protocol", "tool": "tool",
]

/// What stands in one relation to a concept, each a link to its own page.
struct AspectView: View {
    let aspect: JSON

    var body: some View {
        let items = aspect["items"].array
        VStack(alignment: .leading, spacing: 6) {
            SectionTitle(aspect["heading"].str)
            if !items.isEmpty {
                NamedChips(items: items, more: aspect["more"].int ?? 0, question: aspect["question"].string)
            }
            ForEach(Array(aspect["lines"].array.enumerated()), id: \.offset) { _, l in
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(l["text"].str).font(.callout).fixedSize(horizontal: false, vertical: true).help(l["note"].str)
                    ForEach(l["cite"].strings, id: \.self) { RefLink(key: $0) }
                }
            }
        }
    }
}

/// What a concept is like, in a word or two each.
private struct TraitRow: View {
    let traits: [JSON]

    var body: some View {
        FlowLayout(spacing: 6) {
            ForEach(Array(traits.enumerated()), id: \.offset) { _, t in
                Badge(text: t["text"].str, cls: t["cls"].str)
                    .help(([t["note"].str] + t["cite"].strings).filter { !$0.isEmpty }.joined(separator: " · "))
            }
        }
    }
}

struct ConceptPage: View {
    let id: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        AsyncPage(load: { try await workspace.engine!.get("/api/kb/concept/\(id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id)") }) { r in
            if r["retired"].isNull { page(r) } else { RetiredConcept(answer: r) }
        }
    }

    @ViewBuilder private func page(_ r: JSON) -> some View {
        let c = r["card"]["concept"]
        VStack(alignment: .leading, spacing: 12) {
            // How it was found, when that is worth saying: by a symbol it
            // went by, or by an entry elsewhere that is near it.
            if let note = r["note"].string {
                coded(note).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            PageTitle(text: c["name"].str, subtitle: (kindWords[c["kind"].str] ?? c["kind"].str) + (c["world"].string.map { " · \($0.capitalized)" } ?? ""))
            scripted(c["summary"].str, size: 15.5, prose: true).foregroundStyle(Color.ink).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            let others = otherNames(c)
            if !others.isEmpty { Text(others.joined(separator: " · ")).font(.callout).foregroundStyle(.secondary) }
            if !r["card"]["traits"].array.isEmpty { TraitRow(traits: r["card"]["traits"].array) }
            HStack(spacing: 10) {
                Button { workspace.showAtlas(focus: c["id"].str) } label: { Label("Show in Atlas", systemImage: "point.3.connected.trianglepath.dotted") }
                if ["primitive", "assumption"].contains(c["kind"].str) {
                    Button { Task { await openQuestions(c) } } label: { Label("What Is Not Known", systemImage: "questionmark.circle") }
                }
            }
            .controlSize(.small)
            ForEach(Array(r["card"]["aspects"].array.enumerated()), id: \.offset) { _, a in AspectView(aspect: a) }
            if !r["references"].array.isEmpty {
                SectionTitle("Sources")
                ForEach(Array(r["references"].array.prefix(6).enumerated()), id: \.offset) { _, x in
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        RefLink(key: x["reference"]["key"].str)
                        Text(x["citation"].str).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            let papers = Array(r["corpus"]["papers"].array.prefix(5))
            if !papers.isEmpty {
                SectionTitle("In the library")
                ForEach(papers.map { PaperHit(paper: $0) }) { PaperRow(hit: $0) }
                let total = r["corpus"]["total"].int ?? papers.count
                if total > papers.count {
                    Button("All \(total) papers") {
                        workspace.showPapers(narrowed: PaperFilter(topic: PaperFilter.Topic(id: c["id"].str, name: c["name"].str)))
                    }
                    .buttonStyle(.link)
                }
            }
            ElsewhereView(places: r["card"]["elsewhere"])
            ConceptIdentity(concept: c, link: r["card"]["uri"].string)
        }
    }

    private func openQuestions(_ c: JSON) async {
        guard let engine = workspace.engine else { return }
        if let r = try? await engine.post("/api/atlas/frontier", ["concepts": [c["id"]], "limit": 10]) {
            workspace.show(.openQuestions(name: c["name"].str, list: r["open"]), push: true)
        }
    }

    /// What else the concept is called, without its name in other capitals.
    private func otherNames(_ c: JSON) -> [String] {
        var seen: Set<String> = [c["name"].str.lowercased()]
        let new = { (name: String) in seen.insert(name.lowercased()).inserted }
        return c["acronyms"].strings.filter(new) + c["aliases"].strings.filter(new).prefix(3)
    }
}

/// A sentence of the engine, with what it sets in `backticks` (IDs,
/// symbols) in a fixed-width face.
private func coded(_ sentence: String) -> Text {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    return Text((try? AttributedString(markdown: sentence, options: options)) ?? AttributedString(sentence))
}

/// A concept's permanent ID, to cite it by and to link to it, and its
/// symbol in Kurt Logic.
struct ConceptIdentity: View {
    let concept: JSON
    let link: String?
    @Environment(Workspace.self) private var workspace

    var body: some View {
        if let uid = concept["uid"].string {
            SectionTitle("Citing this concept")
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    (Text("ID ").foregroundStyle(.secondary) + Text(uid).font(.system(.body, design: .monospaced)).fontWeight(.medium))
                        .textSelection(.enabled)
                    Button("Copy ID") { workspace.copy(uid, saying: "ID \(uid) copied") }
                    if let link { Button("Copy Link") { workspace.copy(link, saying: "Link to \(concept["name"].str) copied") } }
                }
                .buttonStyle(.link)
                (Text("Symbol in Kurt Logic: ") + Text(concept["id"].str).font(.system(.caption, design: .monospaced)))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                Text("Permanent: never changed, and never given to another concept.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .help(link ?? uid)
        }
    }
}

/// Where a concept is found in other systems: the same concept, and entries
/// near it, each with how it differs.
struct ElsewhereView: View {
    let places: JSON

    var body: some View {
        let same = places["same"].array, near = places["near"].array
        if !same.isEmpty || !near.isEmpty {
            SectionTitle("Elsewhere")
            if !same.isEmpty {
                FlowLayout(spacing: 4) {
                    Text("The same in").font(.callout).foregroundStyle(.secondary)
                    ForEach(Array(same.enumerated()), id: \.offset) { i, p in
                        place(p, last: i == same.count - 1)
                    }
                }
            }
            ForEach(Array(near.enumerated()), id: \.offset) { _, n in
                let list = n["places"].array
                VStack(alignment: .leading, spacing: 2) {
                    FlowLayout(spacing: 4) {
                        Text("Near, not the same:").font(.callout).foregroundStyle(.secondary)
                        ForEach(Array(list.enumerated()), id: \.offset) { i, p in place(p, last: i == list.count - 1) }
                    }
                    Text(n["note"].str).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    @ViewBuilder private func place(_ p: JSON, last: Bool) -> some View {
        if let u = Address.web(p["url"].string) {
            let id = p["id"].str
            let label = p["system"].str == "wikipedia" ? "Wikipedia \u{201C}\(id)\u{201D}" : "\(p["name"].str) \(id)"
            Link(label + (last ? "" : ","), destination: u).font(.callout).help(u.absoluteString)
        }
    }
}

/// What became of a concept whose ID was retired: it was the same as
/// another, merged into one, found to be false.
struct RetiredConcept: View {
    let answer: JSON

    var body: some View {
        let r = answer["retired"]
        VStack(alignment: .leading, spacing: 12) {
            PageTitle(text: r["name"].str, subtitle: "Retired ID \(r["id"].str)")
            coded(answer["said"].str).font(.callout).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            let after = answer["successors"].array
            if !after.isEmpty {
                SectionTitle(after.count == 1 ? "Now" : "Now one of")
                ForEach(Array(after.enumerated()), id: \.offset) { _, c in
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        ConceptLink(id: c["id"].str, name: c["name"].str)
                        if let uid = c["uid"].string { Text(uid).font(.system(.caption, design: .monospaced)).foregroundStyle(.secondary) }
                    }
                }
            }
        }
    }
}

struct ReferencePage: View {
    let key: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        AsyncPage(load: { try await workspace.engine!.get("/api/kb/ref/\(key.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? key)") }) { r in
            VStack(alignment: .leading, spacing: 12) {
                PageTitle(text: key)
                Text(r["citation"].str).font(Fonts.serif(15)).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                HStack(spacing: 12) {
                    ForEach(Array(r["links"].array.enumerated()), id: \.offset) { _, l in
                        if let u = Address.web(l["url"].string) { Link(l["label"].str, destination: u).font(.callout) }
                    }
                }
                if !r["facts"].array.isEmpty {
                    SectionTitle("Source of")
                    FactList(facts: r["facts"].array)
                }
                if !r["paper"].isNull {
                    SectionTitle("In the library")
                    PaperReports(paper: r["paper"])
                    PaperRow(hit: PaperHit(paper: r["paper"]))
                }
                Button("Copy \\cite{\(key)}") { workspace.copy("\\cite{\(key)}", saying: "\\cite{\(key)} copied") }
                    .buttonStyle(.link)
            }
        }
    }
}

struct CitationPage: View {
    let key: String
    let text: String
    let url: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            PageTitle(text: key)
            Text(text).font(Fonts.serif(15)).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            if let url, let u = Address.web(url) { Link(url, destination: u).font(.callout) }
        }
    }
}

// MARK: - Papers

private let statusWords: [String: (String, String)] = ["known": ("ok", "known"), "separated": ("bad", "ruled out"), "open": ("open", "open")]

/// How a statement's claim stands against the knowledge base.
struct ClaimView: View {
    let report: JSON

    var body: some View {
        let reading = report["reading"].array
        VStack(alignment: .leading, spacing: 10) {
            if !reading.isEmpty {
                FlowLayout(spacing: 4) {
                    Text("Read as:").font(.callout).foregroundStyle(.secondary)
                    ForEach(Array(reading.enumerated()), id: \.offset) { _, piece in
                        if piece["tag"].isTrue {
                            Badge(text: piece["text"].str)
                        } else if let id = piece["id"].string {
                            ConceptLink(id: id, name: piece["text"].string).font(.callout)
                        } else {
                            Text(piece["text"].str).font(.callout)
                        }
                    }
                }
            }
            let checks = report["checks"].array
            if checks.isEmpty {
                Text("No claim about known primitives was recognised in this statement.").font(.callout).foregroundStyle(.secondary)
            }
            ForEach(Array(checks.enumerated()), id: \.offset) { _, k in
                let s = statusWords[k["status"].str] ?? ("open", k["status"].str)
                VStack(alignment: .leading, spacing: 8) {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Badge(text: s.1, cls: s.0)
                        Text(k["note"].str).font(.callout).fixedSize(horizontal: false, vertical: true)
                    }
                    if !k["proof"].isNull { ProofView(proof: k["proof"]) }
                }
                .padding(12)
                .background(RoundedRectangle(cornerRadius: 9).fill(Color(nsColor: Palette.verdict(s.0).bg).opacity(0.5)))
            }
        }
    }
}

struct AdviceView: View {
    let items: [JSON]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, a in
                DisclosureGroup {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(a["text"].str).font(.callout).fixedSize(horizontal: false, vertical: true)
                        if !a["refs"].array.isEmpty {
                            HStack { ForEach(a["refs"].array.compactMap { $0["key"].string }, id: \.self) { RefLink(key: $0) } }
                        }
                        // Advice that names several things has a derivation for each.
                        let proofs = (a["proof"].isNull ? [] : [a["proof"]]) + a["more"].array
                        ForEach(Array(proofs.enumerated()), id: \.offset) { _, p in ProofView(proof: p, compact: true) }
                    }
                    .padding(.vertical, 6)
                } label: {
                    HStack(spacing: 8) {
                        Circle().fill(severityColor(a["severity"].str)).frame(width: 7, height: 7)
                        Text(a["title"].str).font(.callout.weight(.medium))
                    }
                }
            }
        }
    }

    private func severityColor(_ s: String) -> Color {
        switch s.lowercased() {
        case "error", "critical", "high": return .bad
        case "warning", "medium": return .warn
        default: return .kurtAccent
        }
    }
}

/// A sequence of games read from a proof, with the check of its bounds.
struct SketchView: View {
    let sketch: JSON
    let dir: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let c = sketch["check"]
        VStack(alignment: .leading, spacing: 10) {
            Text(sketch["games"].strings.joined(separator: "  →  ")).font(.system(.callout, design: .monospaced))
            if c.isNull {
                Text("\(sketch["hops_read"].int ?? 0) of \(sketch["hops"].int ?? 0) hops could be read from the proof; the rest are left to fill in.")
                    .font(.callout).foregroundStyle(.secondary)
            } else {
                let holds = c["claim_holds"].bool
                Label {
                    Text("The hops add up to ") + Text(c["derived"].str).font(.system(.callout, design: .monospaced))
                        + Text(holds == true ? ", which the claimed bound covers." : holds == false ? ", which the claimed bound \(c["claim"].str) does not cover." : ".")
                } icon: {
                    Image(systemName: holds == false ? "xmark.circle.fill" : "checkmark.circle.fill")
                }
                .font(.callout)
                .foregroundStyle(holds == false ? Color.bad : Color.ok)
            }
            Text(sketch["draft"].str)
                .font(.system(size: 11.5, design: .monospaced))
                .padding(10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(RoundedRectangle(cornerRadius: 6).fill(Color.paper2))
                .textSelection(.enabled)
            let name = sketch["element"].str.replacingOccurrences(of: "[^A-Za-z0-9]+", with: "_", options: .regularExpression) + ".hop"
            Button { workspace.newFile(Paths.join(dir, name), sketch["draft"].str) } label: { Label("Open as \(name)", systemImage: "plus") }
                .controlSize(.small)
        }
    }
}

/// One statement of a paper, closely read: how it stands in the paper and
/// against the knowledge base, its proof step by step, and what it rests on.
struct StatementPage: View {
    let analysis: JSON
    let id: String
    let dir: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        if let e = element(id) {
            let guide = analysis["reading"]["statements"][id]
            VStack(alignment: .leading, spacing: 14) {
                head(e, guide)
                check(e, guide)
                proof(e, guide)
                supports(e, guide)
            }
        } else {
            Text("This statement is no longer in the paper.").foregroundStyle(.secondary)
        }
    }

    @ViewBuilder
    private func head(_ e: JSON, _ guide: JSON) -> some View {
        let statement = e["statement"].str
        PageTitle(text: e["heading"].str)
        scripted(statement.count > 520 ? String(statement.prefix(520)) + "…" : statement, size: 15)
            .foregroundStyle(Color.ink)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
            .padding(.leading, 12)
            .overlay(alignment: .leading) { Rectangle().fill(Color.rule).frame(width: 2) }
        if !guide["standing"].str.isEmpty {
            VStack(alignment: .leading, spacing: 5) {
                FootingMark(name: guide["footing"].str)
                Text(guide["standing"].str).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    /// What to look at, and what the knowledge base says of the claim.
    @ViewBuilder
    private func check(_ e: JSON, _ guide: JSON) -> some View {
        let notes = guide["notes"].array
        if !notes.isEmpty {
            SectionTitle("Look closely")
            ReadingNotes(notes: notes) { n in
                if let q = n["quote"].string { workspace.document?.reveal(q, in: e, of: analysis) } else { workspace.document?.locate(e, in: analysis) }
            }
        }
        if let report = analysis["claims"].array.first(where: { $0["claim"]["element"].string == id }) {
            SectionTitle("Against what is known")
            ClaimView(report: report)
        }
    }

    @ViewBuilder
    private func proof(_ e: JSON, _ guide: JSON) -> some View {
        let steps = guide["steps"].array
        let places = guide["hypotheses"].array
        if !steps.isEmpty {
            SectionTitle("The proof, step by step")
            ProofSteps(steps: steps, heading: heading, cited: analysis["cited"], reveal: { s in
                workspace.document?.reveal(s["text"].str, in: e, of: analysis)
            }, jump: jump)
        }
        if !places.isEmpty {
            SectionTitle("Where the hypotheses enter")
            HypothesisPlaces(places: places, heading: heading) { i in
                workspace.document?.reveal(steps[min(i, steps.count - 1)]["text"].str, in: e, of: analysis)
            }
        }
        if let sketch = analysis["game_sketches"].array.first(where: { $0["element"].string == id }) {
            SectionTitle("Games")
            SketchView(sketch: sketch, dir: dir)
        }
    }

    @ViewBuilder
    private func supports(_ e: JSON, _ guide: JSON) -> some View {
        if !guide["rests_on"].array.isEmpty {
            SectionTitle("Rests on")
            RestsOn(supports: guide["rests_on"].array, jump: jump)
        }
        if !guide["imports"].array.isEmpty {
            SectionTitle("Takes from the literature")
            ImportedWorks(keys: guide["imports"].strings, analysis: analysis)
        }
        if !guide["used_by"].array.isEmpty {
            SectionTitle("Used by")
            Chips(items: guide["used_by"].strings.map { ChipItem(id: $0, label: heading($0)) }) { x in jump(x) }
        }
        let concepts = unique(e["concepts"].strings + e["proof_concepts"].strings)
        if !concepts.isEmpty {
            SectionTitle("Concepts")
            Chips(items: concepts.prefix(14).map { ChipItem(id: $0, label: name($0)) }) { workspace.showConcept($0, push: true) }
        }
    }

    private func element(_ x: String) -> JSON? { analysis["elements"].array.first { $0["id"].string == x } }
    private func heading(_ x: String) -> String { (element(x)?["heading"].string ?? x).components(separatedBy: " (")[0] }
    private func name(_ x: String) -> String { analysis["concepts"].array.first { $0["id"].string == x }?["name"].string ?? x }

    private func jump(_ x: String) {
        if let e = element(x) { workspace.document?.locate(e, in: analysis) }
        workspace.show(.statement(analysis: analysis, id: x, dir: dir), push: true)
    }
}

/// The whole paper at a glance: what it proves and how that stands, what to
/// look at closely, the works it leans on, advice, concepts, directions.
struct OverviewPage: View {
    let analysis: JSON
    let path: String
    let dir: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            // The library knows its papers better than a reader of their type.
            let known = analysis["record"]["authors"].strings
            let authors = known.isEmpty ? analysis["authors"].strings : known
            PageTitle(text: analysis["title"].string.flatMap { $0.isEmpty ? nil : $0 } ?? "Paper", subtitle: authors.joined(separator: ", "))
            record
            results
            explanation
            notes
            remarks
            concepts
            ForEach(analysis["warnings"].strings, id: \.self) { w in
                Label(w, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(Color.warn)
            }
        }
    }

    /// What the library has on this very paper.
    @ViewBuilder
    private var record: some View {
        let p = analysis["record"]
        if !p.isNull {
            PaperReports(paper: p)
            Button { workspace.show(.paper(p["id"].str), push: true) } label: {
                Label("\(PaperText.place(p)) · in the library", systemImage: "books.vertical")
            }
            .buttonStyle(.link)
            .font(.callout)
        }
    }

    /// The main results, then every other statement with a verdict.
    @ViewBuilder
    private var results: some View {
        let reading = analysis["reading"]
        let main = reading["main"].strings
        let all = analysis["elements"].array
        let first = main.prefix(8).compactMap { id in all.first { $0["id"].string == id } }
        let flagged = all.filter { !main.prefix(8).contains($0["id"].str) && Verdict.of(analysis, $0["id"].str).cls != .none }
        if !first.isEmpty {
            SectionTitle(first.count == 1 ? "Main result" : "Main results")
            ForEach(Array(first.enumerated()), id: \.offset) { _, e in row(e, detail: true) }
            let summary = Footing.summary(reading["footing"])
            if !summary.isEmpty {
                Text("Of the statements, \(summary).").font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        }
        if !flagged.isEmpty {
            SectionTitle(first.isEmpty ? "Statements" : "Other statements")
            ForEach(Array(flagged.enumerated()), id: \.offset) { _, e in row(e, detail: false) }
        }
    }

    /// Kurt shows how a proof is built, Claude can say why it works.
    @ViewBuilder
    private var explanation: some View {
        if analysis["elements"].array.contains(where: { !$0["proof"].isNull }) {
            Button { workspace.explainProof(of: path) } label: { Label("Have Claude Explain the Main Proof…", systemImage: "sparkles") }
                .controlSize(.small)
                .help("Kurt says first what is sent for that, and what it costs")
        }
    }

    private func row(_ e: JSON, detail: Bool) -> some View {
        let id = e["id"].str
        let v = Verdict.of(analysis, id)
        return Button { open(id) } label: {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 7) {
                    Text(e["heading"].str).font(.callout.weight(detail ? .semibold : .regular)).lineLimit(1)
                    if v.cls != .none { Badge(text: v.word, cls: v.cls.rawValue) }
                    if let f = Footing(rawValue: analysis["reading"]["statements"][id]["footing"].str), f.verdict.cls == .open {
                        Badge(text: f.verdict.word, cls: f.verdict.cls.rawValue)
                    }
                    Spacer(minLength: 0)
                }
                if detail {
                    scripted(String(e["statement"].str.prefix(320)), size: 13)
                        .foregroundStyle(.secondary)
                        .lineLimit(3)
                        .multilineTextAlignment(.leading)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    private var notes: some View {
        let notes = analysis["reading"]["notes"].array
        let imports = analysis["reading"]["imports"].array.map { $0["key"].str }
        if !notes.isEmpty {
            SectionTitle("Look closely")
            ReadingNotes(notes: notes, heading: heading) { n in open(n["element"].str) }
        }
        if !imports.isEmpty {
            SectionTitle("Takes from the literature")
            ImportedWorks(keys: imports, analysis: analysis)
        }
    }

    @ViewBuilder
    private var remarks: some View {
        if !analysis["advice"].array.isEmpty {
            SectionTitle("Advice")
            AdviceView(items: analysis["advice"].array)
        }
        if !analysis["directions"].array.isEmpty {
            SectionTitle("Directions")
            ForEach(Array(analysis["directions"].array.prefix(6).enumerated()), id: \.offset) { _, d in
                DisclosureGroup(d["title"].str) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(d["text"].str).font(.callout).fixedSize(horizontal: false, vertical: true)
                        Chips(items: d["concepts"].array.prefix(5).map { ChipItem(id: $0["id"].str, label: $0["name"].str) }) { workspace.showConcept($0, push: true) }
                    }
                    .padding(.vertical, 4)
                }
                .font(.callout)
            }
        }
    }

    @ViewBuilder
    private var concepts: some View {
        let concepts = Array(analysis["concepts"].array.prefix(26))
        if !concepts.isEmpty {
            SectionTitle("Concepts")
            Chips(items: concepts.map { ChipItem(id: $0["id"].str, label: $0["name"].str, help: "\($0["kind"].str) · \($0["count"].int ?? 0)×") }) { workspace.showConcept($0, push: true) }
            Button { workspace.showAtlas(footprint: analysis["concepts"].array.map { $0["id"].str }) } label: {
                Label("Footprint in the Atlas", systemImage: "point.3.connected.trianglepath.dotted")
            }
            .controlSize(.small)
        }
    }

    private func heading(_ x: String) -> String {
        (analysis["elements"].array.first { $0["id"].string == x }?["heading"].string ?? x).components(separatedBy: " (")[0]
    }

    private func open(_ id: String) {
        if let e = analysis["elements"].array.first(where: { $0["id"].string == id }) { workspace.document?.locate(e, in: analysis) }
        workspace.show(.statement(analysis: analysis, id: id, dir: dir), push: true)
    }
}

/// What Kurt reads in a passage selected in a paper.
struct SnippetPage: View {
    let text: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        AsyncPage(load: { try await workspace.engine!.post("/api/snippet", ["text": .string(text)]) }) { r in
            let a = r["analysis"]
            let concepts = r["concepts"].array
            VStack(alignment: .leading, spacing: 14) {
                PageTitle(text: "The passage")
                Text(text.count > 420 ? String(text.prefix(420)) + "…" : text)
                    .font(Fonts.serif(14.5))
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 12)
                    .overlay(alignment: .leading) { Rectangle().fill(Color.rule).frame(width: 2) }
                if !concepts.isEmpty {
                    Chips(items: concepts.map { ChipItem(id: $0["id"].str, label: $0["name"].str) }) { workspace.showConcept($0, push: true) }
                }
                if !a["check"]["checks"].array.isEmpty { ClaimView(report: a["check"]) }
                if !a["advice"].array.isEmpty {
                    SectionTitle("Advice")
                    AdviceView(items: a["advice"].array)
                }
                // A passage that only names something asks nothing.
                if !["unknown", "explain"].contains(r["interpretation"]["intent"]["intent"].str) {
                    Button { workspace.ask(text) } label: { Label("Ask This as a Question", systemImage: "questionmark.bubble") }
                        .controlSize(.small)
                }
                if concepts.isEmpty && a["check"]["checks"].array.isEmpty {
                    Text("Nothing in the knowledge base matches this passage.").foregroundStyle(.secondary)
                }
            }
        }
    }
}

// MARK: - The atlas

struct RelationPage: View {
    let title: String
    let result: JSON
    @Environment(Workspace.self) private var workspace

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            PageTitle(text: title)
            ForEach(Array(result["known"].array.enumerated()), id: \.offset) { _, k in
                VStack(alignment: .leading, spacing: 8) {
                    scripted(k["text"].str, size: 15, names: true) { Fonts.serif($0, weight: .medium) }.fixedSize(horizontal: false, vertical: true)
                    ProofView(proof: k["proof"])
                }
                .padding(12)
                .background(RoundedRectangle(cornerRadius: 9).fill(Color.paper2))
                .onHover { if $0 { workspace.atlasPath = k["via"] } }
            }
            ForEach(Array(result["open"].array.enumerated()), id: \.offset) { _, o in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Badge(text: "open", cls: "open")
                    Text(o["text"].str).font(.callout).fixedSize(horizontal: false, vertical: true)
                }
            }
            if result["known"].array.isEmpty && result["open"].array.isEmpty {
                Text("The knowledge base relates these two concepts in no way.").foregroundStyle(.secondary)
            }
        }
    }
}

struct OpenQuestionsPage: View {
    let name: String
    let list: JSON
    @Environment(Workspace.self) private var workspace

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            PageTitle(text: "What is not known", subtitle: name)
            Text("Kurt has neither a construction nor a black-box separation for these. They are leads: the literature may know more.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            ForEach(Array(list.array.enumerated()), id: \.offset) { _, q in
                VStack(alignment: .leading, spacing: 2) {
                    Button { workspace.ask(q["question"].str) } label: {
                        Text(q["question"].str).font(.callout.weight(.medium)).multilineTextAlignment(.leading)
                    }
                    .buttonStyle(.link)
                    if let converse = q["converse"].string {
                        Text(converse).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            if list.array.isEmpty { Text("Nothing undecided is recorded.").foregroundStyle(.secondary) }
        }
    }
}

struct ProofsPage: View {
    let title: String
    let text: String
    let proofs: [JSON]

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            PageTitle(text: title)
            if !text.isEmpty { Text(text).font(Fonts.serif(15)).fixedSize(horizontal: false, vertical: true) }
            ForEach(Array(proofs.enumerated()), id: \.offset) { _, p in ProofView(proof: p) }
        }
    }
}

// MARK: - Links to formal sources

struct LinksOverview: View {
    let links: PdfLinks
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let sorted = links.items.sorted { ($0.subject.page, $0.subject.rect.count > 1 ? $0.subject.rect[1] : 0) < ($1.subject.page, $1.subject.rect.count > 1 ? $1.subject.rect[1] : 0) }
        VStack(alignment: .leading, spacing: 12) {
            PageTitle(text: "Links to formal sources")
            if links.items.isEmpty {
                Text("Select a sentence, an equation or a proof step in the paper and choose Link to tie it to its formal counterpart.")
                    .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            } else {
                Text("\(links.formalized) of \(links.items.count) passages are formalized.").font(.callout)
                ProgressView(value: Double(links.formalized), total: Double(max(1, links.items.count))).tint(Color.ok)
                if let view = links.view {
                    Button(view.regionsHidden ? "Show Links" : "Read Without Links") {
                        view.setRegionsHidden(!view.regionsHidden, links.items)
                        workspace.show(.linksOverview(links))
                    }
                    .controlSize(.small)
                }
                ForEach(sorted) { l in
                    Button {
                        links.reveal(l)
                        workspace.show(.link(l, links: links), push: true)
                    } label: {
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Badge(text: "p. \(l.subject.page)", cls: l.verdictClass.rawValue)
                            Text(l.subject.text.count > 64 ? String(l.subject.text.prefix(62)) + "…" : l.subject.text).font(.callout).multilineTextAlignment(.leading)
                            Spacer(minLength: 0)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }
}

struct LinkPage: View {
    let link: PaperLink
    let links: PdfLinks
    @Environment(Workspace.self) private var workspace

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            PageTitle(text: link.kind == "proof_step" ? "Proof step" : link.kind.capitalized)
            Text(link.subject.text).font(Fonts.serif(14.5)).fixedSize(horizontal: false, vertical: true)
                .padding(.leading, 12)
                .overlay(alignment: .leading) { Rectangle().fill(Color.rule).frame(width: 2) }
            HStack(spacing: 8) {
                Badge(text: link.statusWord, cls: link.verdictClass.rawValue)
                Badge(text: link.relation)
            }
            if let note = link.note { Text(note).font(.callout).foregroundStyle(.secondary) }
            ForEach(Array(link.object.enumerated()), id: \.offset) { _, o in
                TargetView(target: o)
            }
            HStack {
                Button("Edit") { workspace.show(.editLink(link, links: links, fresh: false), push: true) }
                Button("Remove", role: .destructive) {
                    links.remove(link)
                    workspace.inspectorShown = false
                }
            }
            .controlSize(.small)
        }
    }
}

/// The formal counterpart of a passage: the lines of the file on disk
/// (the truth), or the stored snippet when the file is not in the folder.
struct TargetView: View {
    let target: PaperLink.Target
    @Environment(Workspace.self) private var workspace
    @State private var text: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            SectionTitle(target.declaration ?? target.type)
            if let t = text ?? target.snippet, !t.isEmpty {
                Text(t)
                    .font(.system(size: 11.5, design: .monospaced))
                    .padding(10)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 6).fill(Color.paper2))
                    .textSelection(.enabled)
            }
            if let path = target.path {
                let lines = target.lines.map { ":\($0.lowerBound)\($0.upperBound > $0.lowerBound ? "–\($0.upperBound)" : "")" } ?? ""
                Button("\(path)\(lines)") { workspace.open(path, line: target.lines?.lowerBound) }.buttonStyle(.link).font(.callout)
            }
            if let u = Address.web(target.href) { Link("Source", destination: u).font(.callout) }
        }
        .task {
            guard let path = target.path, let lines = target.lines, let engine = workspace.engine else { return }
            if let there = try? await engine.text(path) {
                let all = there.text.components(separatedBy: "\n")
                let lo = max(1, lines.lowerBound)
                let hi = min(all.count, lines.upperBound)
                if lo <= hi { text = all[(lo - 1)..<hi].joined(separator: "\n") }
            } else if target.snippet == nil {
                text = "\(path) is not in the folder."
            }
        }
    }
}

struct LinkEditor: View {
    let link: PaperLink
    let links: PdfLinks
    let fresh: Bool
    @Environment(Workspace.self) private var workspace
    @State private var target = ""
    @State private var lines = ""
    @State private var declaration = ""
    @State private var status = "formalized"
    @State private var relation = "exactMatch"
    @State private var kind = "proof_step"
    @State private var note = ""

    var body: some View {
        let sources = workspace.files.filter { !$0.dir && (Paths.kind($0.path) == .formal || ["hop", "anb"].contains(Paths.ext($0.path))) }.map(\.path)
        VStack(alignment: .leading, spacing: 12) {
            PageTitle(text: fresh ? "New link" : "Edit link")
            Text(link.subject.text.count > 300 ? String(link.subject.text.prefix(300)) + "…" : link.subject.text)
                .font(Fonts.serif(14)).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            Form {
                HStack {
                    TextField("Formal source", text: $target, prompt: Text("proofs/Naor.lean or https://…"))
                    if !sources.isEmpty {
                        Menu {
                            ForEach(sources, id: \.self) { s in Button(s) { target = s } }
                        } label: { Image(systemName: "folder") }
                        .menuStyle(.borderlessButton)
                        .fixedSize()
                    }
                }
                TextField("Lines", text: $lines, prompt: Text("12-18"))
                TextField("Declaration", text: $declaration, prompt: Text("naor_hiding"))
                Picker("Status", selection: $status) {
                    ForEach(["formalized", "partial", "stated", "missing"], id: \.self) { Text(PaperLink.statusWords[$0] ?? $0).tag($0) }
                }
                Picker("Match", selection: $relation) {
                    Text("exact").tag("exactMatch")
                    Text("close").tag("closeMatch")
                    Text("broad").tag("broadMatch")
                }
                Picker("Kind", selection: $kind) {
                    ForEach(["proof_step", "theorem", "lemma", "proposition", "corollary", "definition", "claim", "equation"], id: \.self) { Text($0.replacingOccurrences(of: "_", with: " ")).tag($0) }
                }
                TextField("Note", text: $note, prompt: Text("How the formal statement differs, what is left…"), axis: .vertical)
                    .lineLimit(2...4)
            }
            .formStyle(.grouped)
            .padding(.horizontal, -18)
            HStack {
                Button("Save") { Task { await save() } }
                    .keyboardShortcut(.defaultAction)
                Button("Cancel") { workspace.inspectorBack() }
            }
        }
        .onAppear {
            let o = link.object.first
            target = o?.path ?? o?.href ?? ""
            lines = o?.lines.map { "\($0.lowerBound)-\($0.upperBound)" } ?? ""
            declaration = o?.declaration ?? ""
            status = link.status
            relation = link.relation
            kind = link.kind
            note = link.note ?? ""
        }
    }

    private func save() async {
        var l = link
        let t = target.trimmingCharacters(in: .whitespaces)
        var o = PaperLink.Target(type: Paths.formal[Paths.ext(t)] ?? (Paths.ext(t).isEmpty ? "source" : Paths.ext(t)))
        o.declaration = declaration.trimmingCharacters(in: .whitespaces).isEmpty ? nil : declaration.trimmingCharacters(in: .whitespaces)
        if t.hasPrefix("http://") || t.hasPrefix("https://") { o.href = t } else if !t.isEmpty { o.path = t }
        let nums = lines.split(whereSeparator: { !$0.isNumber }).compactMap { Int($0) }
        if let first = nums.first { o.lines = first...max(first, nums.count > 1 ? nums[1] : first) }
        if let path = o.path, let r = o.lines, let engine = workspace.engine, let there = try? await engine.text(path) {
            let all = there.text.components(separatedBy: "\n")
            let lo = max(1, r.lowerBound)
            let hi = min(all.count, r.upperBound)
            if lo <= hi { o.snippet = all[(lo - 1)..<hi].joined(separator: "\n") }
        }
        l.status = status
        l.relation = relation
        l.kind = kind
        l.note = note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? nil : note
        l.object = (t.isEmpty && o.declaration == nil) ? [] : [o]
        links.update(l)
        workspace.show(.link(l, links: links))
    }
}

/// The items in their first order, without repeats.
func unique(_ items: [String]) -> [String] {
    var seen = Set<String>()
    return items.filter { seen.insert($0).inserted }
}
