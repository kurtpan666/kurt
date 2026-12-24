import AppKit
import KurtKit
import SwiftUI

/// A paper of the library on its own: what it says, how it fared, what is
/// asked about it, and what is near it.
struct PaperPage: View {
    let id: String
    /// In the inspector, beside what is being read or written.
    var aside = false
    @Environment(Workspace.self) private var workspace
    @State private var detail: JSON?
    @State private var failure: String?

    var body: some View {
        Group {
            if let r = detail ?? workspace.papers.known(id) {
                VStack(alignment: .leading, spacing: aside ? 14 : 20) {
                    PaperHeader(paper: r["paper"], aside: aside)
                    PaperReports(paper: r["paper"])
                    PaperActions(id: id, answer: r)
                    abstract(r["paper"])
                    concerns(r["concerns"].array)
                    links(r["paper"])
                    knowledge(r)
                    PaperDiscussion(id: id, count: r["paper"]["comments"].int ?? 0, page: r["page"].string)
                    neighbours(r)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            } else if let failure {
                Text(failure).foregroundStyle(.secondary)
            } else {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity).padding(40)
            }
        }
        .task(id: workspace.papers.revision) {
            do {
                detail = try await workspace.papers.detail(id)
            } catch {
                failure = error.localizedDescription
            }
        }
    }

    @ViewBuilder
    private func abstract(_ p: JSON) -> some View {
        let text = p["abstract"].str
        if !text.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                ForEach(Array(text.components(separatedBy: "\n\n").enumerated()), id: \.offset) { _, paragraph in
                    scripted(paragraph, size: aside ? 14 : 15.5, prose: true)
                        .foregroundStyle(Color.ink)
                        .lineSpacing(3)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
            }
        }
    }

    @ViewBuilder
    private func concerns(_ list: [JSON]) -> some View {
        if !list.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                SectionTitle("Unanswered")
                ForEach(Array(list.enumerated()), id: \.offset) { _, c in ConcernRow(concern: c) }
            }
        }
    }

    /// Relations that do not say how the paper fared: what it improves,
    /// what implements it.
    @ViewBuilder
    private func links(_ p: JSON) -> some View {
        let told = p["standing"].isNull ? [] : PaperText.reports(p)
        let list = p["relations"].array.filter { !told.contains($0) }
        if !list.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                SectionTitle("Relations to other papers")
                ForEach(Array(list.enumerated()), id: \.offset) { _, r in RelationRow(relation: r) }
            }
        }
    }

    @ViewBuilder
    private func knowledge(_ r: JSON) -> some View {
        let facts = r["facts"].array
        let topics = r["topics"].array
        if !facts.isEmpty || !topics.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                SectionTitle(facts.isEmpty ? "Concepts" : "In the knowledge base")
                FactList(facts: facts)
                Chips(items: topics.map { ChipItem(id: $0["id"].str, label: $0["name"].str) }) { workspace.showConcept($0, push: true) }
            }
        }
    }

    @ViewBuilder
    private func neighbours(_ r: JSON) -> some View {
        let related = r["related"].array.map { PaperHit($0) }
        let tags = r["tags"].array
        VStack(alignment: .leading, spacing: 8) {
            if !related.isEmpty {
                SectionTitle("Related papers")
                ForEach(related.prefix(aside ? 4 : 8)) { PaperRow(hit: $0) }
            }
            if !tags.isEmpty {
                SectionTitle("Tags")
                Chips(items: tags.map { ChipItem(id: $0["name"].str, label: $0["name"].str, help: $0["label"].str) }) { tag in
                    workspace.showPapers(narrowed: PaperFilter(tag: tag))
                }
            }
        }
    }
}

private struct PaperHeader: View {
    let paper: JSON
    let aside: Bool
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let authors = Array(paper["authors"].strings.prefix(30))
        VStack(alignment: .leading, spacing: 8) {
            scripted(paper["title"].str, size: aside ? 20 : 28, prose: true) { Fonts.serif($0, weight: .semibold) }
                .foregroundStyle(Color.ink)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            FlowLayout(spacing: 4) {
                ForEach(Array(authors.enumerated()), id: \.offset) { i, name in
                    Button(name + (i < authors.count - 1 ? "," : "")) { workspace.showPapers(narrowed: PaperFilter(author: name)) }
                        .buttonStyle(.plain)
                        .foregroundStyle(Color.kurtAccent)
                        .help("Papers by \(name)")
                }
            }
            Text(published.joined(separator: " · ")).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
        }
    }

    private var published: [String] {
        let number = paper["eprint"].string.map { "ePrint \($0)" } ?? paper["arxiv"].string.map { "arXiv \($0)" } ?? ""
        let votes = paper["votes"].int ?? 0
        let comments = paper["comments"].int ?? 0
        let place = PaperText.place(paper)
        let date = paper["date"].str
        let parts = [
            place, number, date.count == 4 && place.contains(date) ? "" : When.day(date),
            votes > 0 ? "\(votes) vote\(votes == 1 ? "" : "s")" : "",
            comments > 0 ? "\(comments) comment\(comments == 1 ? "" : "s")" : "",
        ]
        return unique(parts.filter { !$0.isEmpty })
    }
}

/// How a paper fared: broken, repaired or superseded, and by what.
struct PaperReports: View {
    let paper: JSON

    var body: some View {
        if let v = PaperText.standing(paper) {
            VStack(alignment: .leading, spacing: 9) {
                Badge(text: v.word, cls: v.cls.rawValue)
                ForEach(Array(PaperText.reports(paper).enumerated()), id: \.offset) { _, r in RelationRow(relation: r) }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 10).fill(Color(nsColor: Palette.verdict(v.cls.rawValue).bg).opacity(0.7)))
        }
    }
}

private struct PaperActions: View {
    let id: String
    let answer: JSON
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let p = answer["paper"]
        let file = answer["file"].string
        FlowLayout(spacing: 8) {
            Button { Task { await workspace.openPDF(of: p, file: file) } } label: {
                if workspace.fetching.contains(id) {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.mini)
                        Text("Downloading…")
                    }
                } else if file != nil {
                    Label("Open PDF", systemImage: "doc.richtext")
                } else if p["pdf_url"].str.isEmpty {
                    Label("Open Its Page", systemImage: "arrow.up.right.square")
                } else {
                    Label("Download PDF", systemImage: "arrow.down.doc")
                }
            }
            .buttonStyle(.borderedProminent)
            .tint(Color.kurtAccent)
            .disabled(workspace.fetching.contains(id))
            if let path = workspace.citable {
                Button { Task { await workspace.cite(id, in: path) } } label: {
                    Label("Cite in \(Paths.basename(path))", systemImage: "quote.opening")
                }
                .help("Adds the entry to the bibliography and the citation where the cursor is")
            }
            Button { Task { await workspace.copyBibTeX(id) } } label: { Label("Copy BibTeX", systemImage: "doc.on.doc") }
            if let page = answer["page"].string.flatMap({ URL(string: $0) }) {
                Button { NSWorkspace.shared.open(page) } label: { Label("SNARK Express", systemImage: "bubble.left.and.bubble.right") }
                    .help("The paper on SNARK Express, to vote and discuss")
            }
            if let u = URL(string: p["url"].str) {
                Button { NSWorkspace.shared.open(u) } label: { Label(u.host() ?? "Page", systemImage: "safari") }
                    .help(u.absoluteString)
            }
        }
    }
}

/// How one paper stands to another, with the way to it.
struct RelationRow: View {
    let relation: JSON
    @Environment(Workspace.self) private var workspace

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(PaperText.relation(relation)).font(.callout).foregroundStyle(.secondary)
                Button(action: open) {
                    scripted(relation["other_title"].str, size: 13, prose: true) { .system(size: $0) }
                        .multilineTextAlignment(.leading)
                        .foregroundStyle(Color.kurtAccent)
                }
                .buttonStyle(.plain)
            }
            if let note = relation["note"].string, !note.isEmpty {
                Text(note).font(.callout).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            }
            HStack(spacing: 8) {
                let told = [relation["by"].string.map { "noted by \($0)" }, relation["at"].string.map { When.day($0) }].compactMap { $0 }
                if !told.isEmpty { Text(told.joined(separator: ", ")).foregroundStyle(.secondary) }
                if let u = relation["evidence"].string.flatMap({ URL(string: $0) }), u.scheme?.hasPrefix("http") == true {
                    Link("evidence", destination: u)
                }
            }
            .font(.caption)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func open() {
        if let id = relation["other_id"].string {
            workspace.showPaper(id)
        } else if let u = URL(string: relation["other_url"].str) {
            NSWorkspace.shared.open(u)
        }
    }
}

/// A question or a doubt about a paper that nobody has answered.
struct ConcernRow: View {
    let concern: JSON
    /// Named when the question stands among those about other papers.
    var paper: JSON?
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let doubt = concern["kind"].string == "correctness"
        HStack(alignment: .firstTextBaseline, spacing: 9) {
            Image(systemName: doubt ? "exclamationmark.triangle" : "questionmark.circle")
                .foregroundStyle(Color.warn)
                .help(doubt ? "A doubt about correctness" : "A question")
            VStack(alignment: .leading, spacing: 3) {
                scripted(concern["text"].str, size: 13, prose: true) { .system(size: $0) }
                    .lineLimit(paper == nil ? nil : 4)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                HStack(spacing: 6) {
                    if let paper {
                        Button { workspace.showPaper(paper["id"].str) } label: { Text(paper["title"].str).lineLimit(1) }
                            .buttonStyle(.link)
                    }
                    Text(told).foregroundStyle(.secondary).lineLimit(1).layoutPriority(1)
                }
                .font(.caption)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var told: String {
        [concern["anchor"].string, concern["by"].string, concern["at"].string.map { When.ago($0) }]
            .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// Statements of the knowledge base that rest on a publication.
struct FactList: View {
    let facts: [JSON]
    @State private var all = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(facts.prefix(all ? facts.count : 8).enumerated()), id: \.offset) { _, f in
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text("·").foregroundStyle(.tertiary)
                    Text(f["display"].str).font(.callout).fixedSize(horizontal: false, vertical: true).help(f["statement"].str)
                }
            }
            if facts.count > 8 && !all {
                Button("and \(facts.count - 8) more") { all = true }.buttonStyle(.link).font(.caption)
            }
        }
    }
}

/// What readers say of a paper on SNARK Express. It is read when the page
/// opens; when Kurt is not to ask the site by itself, a button does it.
private struct PaperDiscussion: View {
    let id: String
    let count: Int
    let page: String?
    @Environment(Workspace.self) private var workspace
    @AppStorage("syncPapers") private var syncPapers = true
    @State private var thread: JSON?
    @State private var reading = false
    @State private var failure: String?

    var body: some View {
        if count > 0 {
            VStack(alignment: .leading, spacing: 10) {
                SectionTitle("Discussion")
                if let thread {
                    if thread["error"].string != nil {
                        Text("SNARK Express cannot be reached; this is what it said \(When.ago(thread["read_at"].str)).")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    ForEach(Array(thread["comments"].array.enumerated()), id: \.offset) { _, c in CommentView(comment: c) }
                    if let u = page.flatMap({ URL(string: $0) }) { Link("Answer on SNARK Express", destination: u).font(.callout) }
                } else if reading {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.mini)
                        Text(count == 1 ? "Reading the comment…" : "Reading the \(count) comments…").foregroundStyle(.secondary)
                    }
                } else {
                    if let failure { Text(failure).font(.callout).foregroundStyle(.secondary) }
                    Button(failure != nil ? "Try Again" : count == 1 ? "Read the Comment" : "Read the \(count) Comments") { Task { await read() } }
                }
            }
            .task(id: id) {
                thread = nil
                failure = nil
                guard syncPapers else { return }
                // Leafing through the list asks the site for nothing.
                try? await Task.sleep(nanoseconds: 400_000_000)
                if !Task.isCancelled { await read() }
            }
        }
    }

    private func read() async {
        guard let engine = workspace.engine else { return }
        reading = true
        defer { reading = false }
        do {
            let r = try await engine.get("/api/corpus/comments", ["id": id])
            if !Task.isCancelled { thread = r }
        } catch {
            if !Task.isCancelled { failure = error.localizedDescription }
        }
    }
}

private struct CommentView: View {
    let comment: JSON

    /// The words, with the lists in them as such.
    private var said: String {
        if comment["deleted"].isTrue { return "This comment was deleted." }
        let lines = comment["text"].str.components(separatedBy: "\n")
        return lines.map { $0.hasPrefix("- ") || $0.hasPrefix("* ") ? "•  " + $0.dropFirst(2) : $0 }.joined(separator: "\n")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Text(comment["by"].str).fontWeight(.semibold)
                Text(When.ago(comment["at"].str)).foregroundStyle(.secondary)
                if let kind = comment["kind"].string { Badge(text: kind, cls: ["question", "correctness"].contains(kind) ? "open" : "none") }
                if let anchor = comment["anchor"].string { Text(anchor).foregroundStyle(.secondary) }
            }
            .font(.caption)
            scripted(said, size: 13.5, prose: true) { .system(size: $0) }
                .foregroundStyle(comment["deleted"].isTrue ? .secondary : .primary)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            let replies = comment["replies"].array
            if !replies.isEmpty {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(Array(replies.enumerated()), id: \.offset) { _, r in CommentView(comment: r) }
                }
                .padding(.leading, 12)
                .overlay(alignment: .leading) { Rectangle().fill(Color.rule).frame(width: 2) }
                .padding(.top, 4)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

// MARK: - A paper in a list

/// A paper in a line or two: its title, who wrote it and where, and what is
/// worth knowing before it is opened.
struct PaperLine: View {
    let hit: PaperHit
    /// Show where the words of the search occur.
    var snippet = false

    var body: some View {
        let p = hit.paper
        VStack(alignment: .leading, spacing: 3) {
            scripted(p["title"].str, size: 13, prose: true) { .system(size: $0, weight: .medium) }
                .lineLimit(2)
                .multilineTextAlignment(.leading)
            HStack(spacing: 7) {
                // Authors give way before the place does, unless that is long.
                let place = PaperText.place(p)
                HStack(spacing: 0) {
                    Text(PaperText.authors(p, upTo: 2)).truncationMode(.tail)
                    if !place.isEmpty { Text(" · " + place).truncationMode(.tail).layoutPriority(place.count > 28 ? 0 : 1) }
                }
                .lineLimit(1)
                Spacer(minLength: 4)
                if let v = PaperText.standing(p) { Badge(text: p["standing"].str, cls: v.cls.rawValue).help(v.word) }
                if let n = p["votes"].int, n > 0 { mark("arrow.up", n, "votes on SNARK Express") }
                if let n = p["comments"].int, n > 0 { mark("bubble", n, "comments on SNARK Express") }
                if hit.file != nil { Image(systemName: "arrow.down.circle.fill").help("In this folder") }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
            if snippet && !hit.snippet.isEmpty {
                scripted(hit.snippet, size: 11.5, prose: true) { .system(size: $0) }
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
    }

    private func mark(_ symbol: String, _ n: Int, _ what: String) -> some View {
        HStack(spacing: 2) {
            Image(systemName: symbol).font(.system(size: 9, weight: .semibold))
            Text("\(n)").monospacedDigit()
        }
        .help("\(n) \(what)")
    }
}

/// A paper to go to, among other things on a page.
struct PaperRow: View {
    let hit: PaperHit
    @Environment(Workspace.self) private var workspace
    @State private var hover = false

    var body: some View {
        Button { workspace.showPaper(hit.id) } label: {
            PaperLine(hit: hit)
                .padding(.horizontal, 8)
                .background(RoundedRectangle(cornerRadius: 7).fill(hover ? Color.paper2 : .clear))
        }
        .buttonStyle(.plain)
        .padding(.horizontal, -8)
        .onHover { hover = $0 }
    }
}
