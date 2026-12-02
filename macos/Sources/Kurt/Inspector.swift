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
        case .overview(let a, let dir): OverviewPage(analysis: a, dir: dir)
        case .snippet(let text): SnippetPage(text: text)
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
            Text(text).font(Fonts.serif(22, weight: .semibold)).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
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

private struct FactGroup {
    let predicate: String
    let label: String
}

private let factGroups: [FactGroup] = [(String, String)](arrayLiteral:
    ("implies_bb", "Yields (black-box)"), ("implies", "Yields"), ("joint_implies", "Joint constructions"), ("bb_separated", "Black-box separations"),
    ("equivalent", "Equivalent to"), ("achieves", "Instances"), ("based_on", "Relies on"), ("relies_on", "Ultimately relies on"),
    ("uses", "Built from"), ("proved_in", "Proven in"), ("subset", "Inclusions"), ("not_subset", "Separations"), ("equal", "Equal to"),
    ("notion_implies", "Implies"), ("notion_separated", "Does not imply"), ("barrier", "Barriers"), ("concerns", "Open questions"),
    ("pq_alternative", "Post-quantum alternatives"), ("formalized", "Formalised in"), ("member", "Members"), ("complete", "Complete problems")
).map { FactGroup(predicate: $0.0, label: $0.1) }

struct ConceptPage: View {
    let id: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        AsyncPage(load: { try await workspace.engine!.get("/api/kb/concept/\(id.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? id)") }) { r in
            let c = r["card"]["concept"]
            VStack(alignment: .leading, spacing: 12) {
                PageTitle(text: c["name"].str, subtitle: (kindWords[c["kind"].str] ?? c["kind"].str) + (c["world"].string.map { " · \($0)" } ?? ""))
                Text(c["summary"].str).font(Fonts.serif(15.5)).foregroundStyle(Color.ink).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                let aliases = c["acronyms"].strings + c["aliases"].strings.prefix(3)
                if !aliases.isEmpty { Text(aliases.joined(separator: " · ")).font(.callout).foregroundStyle(.secondary) }
                HStack(spacing: 10) {
                    Button { workspace.showAtlas(focus: c["id"].str) } label: { Label("Show in Atlas", systemImage: "point.3.connected.trianglepath.dotted") }
                    if ["primitive", "assumption"].contains(c["kind"].str) {
                        Button { Task { await openQuestions(c) } } label: { Label("Open Questions", systemImage: "questionmark.circle") }
                    }
                }
                .controlSize(.small)
                let facts = r["card"]["facts"]
                ForEach(factGroups.filter { !facts[$0.predicate].array.isEmpty }, id: \.predicate) { group in
                    let list = facts[group.predicate].array
                    let direct = list.filter { $0["direct"].isTrue }
                    let shown = Array((direct.isEmpty ? list : direct).prefix(9))
                    VStack(alignment: .leading, spacing: 5) {
                        SectionTitle(group.label)
                        ForEach(Array(shown.enumerated()), id: \.offset) { _, f in
                            HStack(alignment: .firstTextBaseline, spacing: 6) {
                                Text("·").foregroundStyle(.tertiary)
                                Text(f["text"].str).font(.callout).fixedSize(horizontal: false, vertical: true).help(f["note"].str)
                                ForEach(f["cite"].strings, id: \.self) { RefLink(key: $0) }
                            }
                        }
                        if list.count > shown.count {
                            Text("and \(list.count - shown.count) derived").font(.caption).foregroundStyle(.tertiary)
                        }
                    }
                }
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
                    SectionTitle("In the corpus")
                    ForEach(Array(papers.enumerated()), id: \.offset) { _, p in PaperRow(paper: p) }
                }
            }
        }
    }

    private func openQuestions(_ c: JSON) async {
        guard let engine = workspace.engine else { return }
        if let r = try? await engine.post("/api/atlas/frontier", ["concepts": [c["id"]], "limit": 10]) {
            workspace.show(.openQuestions(name: c["name"].str, list: r["open"]), push: true)
        }
    }
}

struct PaperRow: View {
    let paper: JSON
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let authors = paper["authors"].strings
        let broken = paper["relations"].array.contains { ($0["kind"].string ?? "").range(of: "break|broken", options: [.regularExpression, .caseInsensitive]) != nil }
        Button { Task { await workspace.fetchCorpusPaper(paper) } } label: {
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    Text(paper["title"].str).font(.callout).foregroundStyle(Color.kurtAccent).multilineTextAlignment(.leading)
                    if broken { Badge(text: "reported broken", cls: "bad") }
                }
                Text(authors.prefix(2).joined(separator: ", ") + (authors.count > 2 ? " et al." : "") + (paper["year"].string.map { " \($0)" } ?? ""))
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
        .buttonStyle(.plain)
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
                        if let u = URL(string: l["url"].str) { Link(l["label"].str, destination: u).font(.callout) }
                    }
                }
                if !r["facts"].array.isEmpty {
                    SectionTitle("Source of")
                    ForEach(Array(r["facts"].array.prefix(14).enumerated()), id: \.offset) { _, f in
                        Text("· " + (f["text"].string ?? f["atom"].str)).font(.callout).fixedSize(horizontal: false, vertical: true)
                    }
                }
                Button("Copy \\cite{\(key)}") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString("\\cite{\(key)}", forType: .string)
                    workspace.toast("\\cite{\(key)} copied")
                }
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
            if let url, let u = URL(string: url) { Link(url, destination: u).font(.callout) }
        }
    }
}

// MARK: - Papers

private let statusWords: [String: (String, String)] = ["known": ("ok", "known"), "separated": ("bad", "ruled out"), "open": ("open", "open")]

/// How a statement's claim stands against the knowledge base.
struct ClaimView: View {
    let report: JSON

    var body: some View {
        let c = report["claim"]
        VStack(alignment: .leading, spacing: 10) {
            FlowLayout(spacing: 4) {
                Text("Read as:").font(.callout).foregroundStyle(.secondary)
                ForEach(Array(c["assumptions"].strings.enumerated()), id: \.offset) { i, a in
                    if i > 0 { Text("+").font(.callout) }
                    ConceptLink(id: a).font(.callout)
                }
                if !c["assumptions"].array.isEmpty { Text("⇒").font(.callout) }
                ForEach(Array(c["achieves"].strings.enumerated()), id: \.offset) { i, a in
                    if i > 0 { Text(",").font(.callout) }
                    ConceptLink(id: a).font(.callout)
                }
                if c["black_box"].isTrue { Badge(text: "black-box") }
                ForEach(c["models"].strings, id: \.self) { Badge(text: $0) }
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
                        if !a["proof"].isNull { ProofView(proof: a["proof"], compact: true) }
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

struct StatementPage: View {
    let analysis: JSON
    let id: String
    let dir: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let elements = analysis["elements"].array
        if let e = elements.first(where: { $0["id"].string == id }) {
            let report = analysis["claims"].array.first { $0["claim"]["element"].string == id }
            let sketch = analysis["game_sketches"].array.first { $0["element"].string == id }
            let edges = analysis["graph"]["edges"].array
            let uses = edges.filter { $0["to"].string == id }.map { $0["from"].str }
            let usedBy = edges.filter { $0["from"].string == id }.map { $0["to"].str }
            let heading = { (x: String) in elements.first { $0["id"].string == x }?["heading"].string ?? x }
            VStack(alignment: .leading, spacing: 14) {
                PageTitle(text: e["heading"].str)
                let statement = e["statement"].str
                scripted(statement.count > 520 ? String(statement.prefix(520)) + "…" : statement, size: 15)
                    .foregroundStyle(Color.ink)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .padding(.leading, 12)
                    .overlay(alignment: .leading) { Rectangle().fill(Color.rule).frame(width: 2) }
                if let report { ClaimView(report: report) }
                if let sketch {
                    SectionTitle("Games")
                    SketchView(sketch: sketch, dir: dir)
                }
                if e["proof"].isNull && ["theorem", "lemma", "corollary", "proposition", "claim"].contains(e["kind"].str) {
                    Label("No proof of this statement was found in the paper.", systemImage: "info.circle").font(.callout).foregroundStyle(.secondary)
                }
                if !uses.isEmpty {
                    SectionTitle("Relies on")
                    Chips(items: uses.map { ChipItem(id: $0, label: heading($0)) }) { x in jump(x) }
                }
                if !usedBy.isEmpty {
                    SectionTitle("Used by")
                    Chips(items: usedBy.map { ChipItem(id: $0, label: heading($0)) }) { x in jump(x) }
                }
                let concepts = unique(e["concepts"].strings + e["proof_concepts"].strings)
                if !concepts.isEmpty {
                    SectionTitle("Concepts")
                    Chips(items: concepts.prefix(14).map { ChipItem(id: $0, label: $0) }) { workspace.showConcept($0, push: true) }
                }
            }
        } else {
            Text("This statement is no longer in the paper.").foregroundStyle(.secondary)
        }
    }

    private func jump(_ x: String) {
        if let tex = workspace.document as? TexModel {
            let e = analysis["elements"].array.first { $0["id"].string == x }
            if let file = e?["anchor"]["file"].int, let line = e?["anchor"]["line"].int {
                let f = analysis["files"][file].str
                if f == tex.path { tex.goto(line: line) } else { workspace.open(f, line: line) }
            }
        } else if let pdf = workspace.document as? PdfModel {
            pdf.gotoElement(x)
        }
        workspace.show(.statement(analysis: analysis, id: x, dir: dir))
    }
}

/// The whole paper at a glance: verdicts, advice, concepts, directions.
struct OverviewPage: View {
    let analysis: JSON
    let dir: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let flagged = analysis["elements"].array.map { ($0, Verdict.of(analysis, $0["id"].str)) }.filter { $0.1.cls != .none }
        VStack(alignment: .leading, spacing: 14) {
            PageTitle(text: analysis["title"].string.flatMap { $0.isEmpty ? nil : $0 } ?? "Paper", subtitle: analysis["authors"].strings.joined(separator: ", "))
            if !flagged.isEmpty {
                SectionTitle("Statements")
                ForEach(Array(flagged.enumerated()), id: \.offset) { _, x in
                    Button {
                        let id = x.0["id"].str
                        if let pdf = workspace.document as? PdfModel { pdf.gotoElement(id) }
                        if let tex = workspace.document as? TexModel, let line = x.0["anchor"]["line"].int, analysis["files"][x.0["anchor"]["file"].int ?? -1].string == tex.path { tex.goto(line: line) }
                        workspace.show(.statement(analysis: analysis, id: id, dir: dir), push: true)
                    } label: {
                        HStack(spacing: 8) {
                            Badge(text: x.1.word, cls: x.1.cls.rawValue)
                            Text(x.0["heading"].str).font(.callout)
                            Spacer()
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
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
                            Chips(items: d["concepts"].strings.prefix(5).map { ChipItem(id: $0, label: $0) }) { workspace.showConcept($0, push: true) }
                        }
                        .padding(.vertical, 4)
                    }
                    .font(.callout)
                }
            }
            let concepts = Array(analysis["concepts"].array.prefix(26))
            if !concepts.isEmpty {
                SectionTitle("Concepts")
                Chips(items: concepts.map { ChipItem(id: $0["id"].str, label: $0["name"].str, help: "\($0["kind"].str) · \($0["count"].int ?? 0)×") }) { workspace.showConcept($0, push: true) }
                Button { workspace.showAtlas(footprint: analysis["concepts"].array.map { $0["id"].str }) } label: {
                    Label("Footprint in the Atlas", systemImage: "point.3.connected.trianglepath.dotted")
                }
                .controlSize(.small)
            }
            ForEach(analysis["warnings"].strings, id: \.self) { w in
                Label(w, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(Color.warn)
            }
        }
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
                if r["interpretation"]["query"].string != nil {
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
                    Text(k["text"].str).font(Fonts.serif(15, weight: .medium)).fixedSize(horizontal: false, vertical: true)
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
            PageTitle(text: "Open questions", subtitle: name)
            Text("What the knowledge base cannot decide about \(name). These are leads: the literature may know more.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            ForEach(Array(list.array.enumerated()), id: \.offset) { _, q in
                Button { workspace.showAtlas(focus: q["to"].str) } label: {
                    Text("· " + q["text"].str).font(.callout).multilineTextAlignment(.leading)
                }
                .buttonStyle(.plain)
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
            if let href = target.href, let u = URL(string: href) { Link("Source", destination: u).font(.callout) }
        }
        .task {
            guard let path = target.path, let lines = target.lines, let engine = workspace.engine else { return }
            if let (data, _) = try? await engine.read(path) {
                let all = String(decoding: data, as: UTF8.self).components(separatedBy: "\n")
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
        if let path = o.path, let r = o.lines, let engine = workspace.engine, let (data, _) = try? await engine.read(path) {
            let all = String(decoding: data, as: UTF8.self).components(separatedBy: "\n")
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
