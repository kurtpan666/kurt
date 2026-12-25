import AppKit
import KurtKit
import SwiftUI

/// One line of the search: a file, a command, a concept, a paper, a question.
struct OmniItem: Identifiable {
    let id = UUID()
    let group: String
    let label: String
    var detail: String = ""
    let symbol: String
    var tag: Verdict?
    let run: () -> Void
}

/// The one input: find a file, run a command, fetch a paper, look up a
/// concept or a paper of the library, or ask a question. After `cite `, it
/// looks for a paper to cite.
@MainActor
@Observable
final class OmniModel {
    var query = ""
    var items: [OmniItem] = []
    var selected = 0
    private var seq = 0
    private let commandsOnEmpty: Bool

    init(commandsOnEmpty: Bool) {
        self.commandsOnEmpty = commandsOnEmpty
    }

    func commands(_ w: Workspace) -> [OmniItem] {
        var list: [OmniItem] = [
            OmniItem(group: "Command", label: "Papers", detail: "\(w.papers.count.formatted()) in the library", symbol: "books.vertical") { w.showPapers() },
            OmniItem(group: "Command", label: "Cite a paper…", detail: w.citable.map { "in \(Paths.basename($0))" } ?? "", symbol: "quote.opening") { w.openPalette("cite ") },
            OmniItem(group: "Command", label: "Atlas", detail: "the map of concepts", symbol: "point.3.connected.trianglepath.dotted") { w.showAtlas() },
            OmniItem(group: "Command", label: "New paper", symbol: "plus") { Task { await w.createFile("paper.tex") } },
            OmniItem(group: "Command", label: "New file…", detail: "name.tex · .hop · .anb · .lean · .v · .smt2", symbol: "plus") { w.openPalette("new ") },
            OmniItem(group: "Command", label: "Open the example", symbol: "doc.text") { Task { await w.openExample() } },
            OmniItem(group: "Command", label: "Open a folder…", symbol: "folder") { Launcher.shared.chooseFolder() },
            OmniItem(group: "Command", label: "Look for new papers", detail: w.papers.standing.lowercased(), symbol: "arrow.triangle.2.circlepath") { Task { await w.papers.sync() } },
            OmniItem(group: "Command", label: "Home", symbol: "house") { w.home() },
        ]
        for c in w.document?.commands ?? [] {
            list.insert(OmniItem(group: "Command", label: c.label, symbol: c.symbol, run: c.run), at: 0)
        }
        return list
    }

    private func fileItem(_ f: FileEntry, _ w: Workspace, group: String = "File") -> OmniItem {
        OmniItem(group: group, label: f.name, detail: Paths.dirname(f.path), symbol: fileSymbol(f.path)) { w.open(f.path) }
    }

    private func paperItem(_ hit: PaperHit, group: String, _ run: @escaping () -> Void) -> OmniItem {
        let v = PaperText.standing(hit.paper).map { Verdict(cls: $0.cls, word: hit.paper["standing"].str) }
        return OmniItem(group: group, label: hit.paper["title"].str, detail: PaperText.byline(hit.paper), symbol: hit.file == nil ? "doc.richtext" : "doc.richtext.fill", tag: v, run: run)
    }

    /// A work of the document's own bibliography, under the key it has there.
    private func workItem(_ work: JSON, in path: String, _ w: Workspace) -> OmniItem {
        let key = work["key"].str
        let title = work["title"].string ?? work["text"].str
        let detail = [PaperText.authors(work, upTo: 2), work["year"].str, key].filter { !$0.isEmpty }.joined(separator: " · ")
        let v = PaperText.standing(work["paper"]).map { Verdict(cls: $0.cls, word: work["paper"]["standing"].str) }
        return OmniItem(group: "In the bibliography of \(Paths.basename(path))", label: title.isEmpty ? key : title, detail: detail, symbol: "text.book.closed", tag: v) {
            Task { await w.cite(key: key, in: path) }
        }
    }

    /// The works that match `words`, to be cited where the cursor is: those
    /// the document has in its bibliography, then those of the library.
    private func cite(_ words: String, _ w: Workspace) {
        guard let engine = w.engine else { return }
        let mine = seq
        let path = w.citable
        let source = path.flatMap { Paths.ext($0) == "tex" ? $0 : nil }
        let group = path.map { "Cite in \(Paths.basename($0))" } ?? "Copy the BibTeX entry"
        let filter = PaperFilter(text: words, order: words.isEmpty ? .added : nil)
        Task {
            var own: [JSON] = []
            if let source {
                var ask: [String: JSON] = ["path": .string(source), "q": .string(words), "limit": 6]
                if w.route == .file(source), let text = (w.document as? DocumentModel)?.editor?.text { ask["text"] = .string(text) }
                own = (try? await engine.post("/api/tex/works", .object(ask)))?["works"].array ?? []
            }
            guard let r = try? await engine.get("/api/corpus/search", filter.parameters(limit: 14)), mine == seq else { return }
            let there = Set(own.compactMap { $0["paper"]["id"].string })
            let hits = r["hits"].array.map { PaperHit($0) }.filter { !there.contains($0.id) }
            items = own.map { workItem($0, in: source ?? "", w) } + hits.map { hit in
                paperItem(hit, group: group) { Task { await w.cite(hit.id, in: path) } }
            }
            selected = 0
        }
    }

    func update(_ w: Workspace) {
        let q = query.trimmingCharacters(in: .whitespaces)
        seq += 1
        let mine = seq
        if let words = Citing.search(query) {
            cite(words, w)
            return
        }
        var items: [OmniItem] = []
        if q.isEmpty {
            let recent = w.recent.compactMap { p in w.files.first { $0.path == p } }
            items += recent.prefix(6).map { fileItem($0, w, group: "Recent") }
            if commandsOnEmpty { items += commands(w) }
            self.items = items
            selected = 0
            return
        }
        if let name = Paths.newFileName(q, existing: w.paths) {
            items.append(OmniItem(group: "Command", label: "Create \(name)", symbol: "plus") { Task { await w.createFile(name) } })
        }
        if Paths.isPaperReference(q) {
            items.append(OmniItem(group: "Fetch", label: q, detail: "download into papers/", symbol: "arrow.down.doc") { Task { await w.fetchPaper(q) } })
        }
        let ranked = w.files.filter { !$0.dir }.map { ($0, fuzzyScore(q, $0.path)) }.filter { $0.1 > 0 }.sorted { $0.1 > $1.1 }.prefix(6)
        items += ranked.map { fileItem($0.0, w) }
        let cmds = commands(w).map { ($0, fuzzyScore(q, $0.label)) }.filter { $0.1 > 4 }.sorted { $0.1 > $1.1 }.prefix(3)
        items += cmds.map(\.0)
        let question = OmniItem(group: "Ask", label: q, detail: "↵", symbol: "questionmark.bubble") { w.ask(q) }
        let asksFirst = Paths.looksLikeQuestion(q)
        self.items = asksFirst ? [question] + items : items + [question]
        selected = 0
        guard q.count >= 2, let engine = w.engine else { return }
        let found = items
        Task {
            guard let r = try? await engine.get("/api/search", ["q": q]), mine == seq else { return }
            var concepts = r["concepts"].array.map { c in
                OmniItem(group: "Concept", label: c["name"].str, detail: c["uid"].string.map { "\(c["kind"].str) · \($0)" } ?? c["kind"].str, symbol: "circle.hexagongrid") {
                    switch w.route {
                    case .desk: w.showAtlas(focus: c["id"].str)
                    case .atlas: w.atlasFocus = c["id"].str
                    default: w.showConcept(c["id"].str)
                    }
                }
            }
            // What is wrong with an ID that was typed, or what became of it.
            if let note = r["note"].string {
                let symbol = concepts.isEmpty ? "exclamationmark.circle" : "info.circle"
                concepts.insert(OmniItem(group: "Concept", label: note.replacingOccurrences(of: "`", with: ""), symbol: symbol) {}, at: 0)
            }
            let papers = r["papers"].array.map { PaperHit($0) }.map { hit in
                paperItem(hit, group: "Paper") { w.showPaper(hit.id) }
            }
            self.items = (asksFirst ? [question] : []) + found + concepts + papers + (asksFirst ? [] : [question])
        }
    }

    func move(_ d: Int) {
        guard !items.isEmpty else { return }
        selected = (selected + d + items.count) % items.count
    }

    func run(_ index: Int? = nil) {
        let i = index ?? selected
        guard items.indices.contains(i) else { return }
        items[i].run()
    }
}

struct OmniField: View {
    @Environment(Workspace.self) private var workspace
    @Bindable var model: OmniModel
    let placeholder: String
    var large = false
    var onRun: () -> Void = {}
    @FocusState private var focused: Bool
    @State private var fresh = true

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: large ? 18 : 15, weight: .medium))
                    .foregroundStyle(.secondary)
                TextField(placeholder, text: $model.query)
                    .textFieldStyle(.plain)
                    .font(.system(size: large ? 19 : 16))
                    .focused($focused)
                    .onSubmit {
                        model.run()
                        onRun()
                    }
                    .onKeyPress(.downArrow) { model.move(1); return .handled }
                    .onKeyPress(.upArrow) { model.move(-1); return .handled }
                    .onKeyPress(.escape) { onRun(); return .handled }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, large ? 15 : 12)
            if !model.items.isEmpty {
                Divider()
                OmniList(model: model, onRun: onRun)
            }
        }
        .onChange(of: model.query) { model.update(workspace) }
        .onAppear {
            model.update(workspace)
            DispatchQueue.main.async { focused = true }
        }
        .onChange(of: focused) {
            // A field selects its text when it gets the focus. What it was
            // opened with is there to be continued, not to be typed over.
            guard focused, fresh else { return }
            fresh = false
            guard !model.query.isEmpty else { return }
            DispatchQueue.main.async { NSApp.sendAction(#selector(NSResponder.moveToEndOfDocument(_:)), to: nil, from: nil) }
        }
        .onChange(of: workspace.files) { model.update(workspace) }
    }
}

struct OmniList: View {
    @Bindable var model: OmniModel
    var onRun: () -> Void

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 1) {
                    ForEach(Array(model.items.enumerated()), id: \.element.id) { i, item in
                        if i == 0 || model.items[i - 1].group != item.group {
                            Text(item.group.uppercased())
                                .font(.system(size: 10.5, weight: .semibold))
                                .tracking(0.6)
                                .foregroundStyle(.tertiary)
                                .padding(.horizontal, 14)
                                .padding(.top, i == 0 ? 6 : 10)
                                .padding(.bottom, 3)
                        }
                        row(item, selected: i == model.selected)
                            .id(item.id)
                            .onTapGesture {
                                model.run(i)
                                onRun()
                            }
                            .onHover { if $0 { model.selected = i } }
                    }
                }
                .padding(6)
            }
            .frame(height: listHeight)
            .onChange(of: model.selected) {
                if model.items.indices.contains(model.selected) { proxy.scrollTo(model.items[model.selected].id) }
            }
        }
    }

    /// As tall as the rows, up to a limit: a short list does not leave a hole.
    private var listHeight: CGFloat {
        var groups = 0
        for (i, item) in model.items.enumerated() where i == 0 || model.items[i - 1].group != item.group { groups += 1 }
        return min(380, CGFloat(model.items.count) * 31 + CGFloat(groups) * 26 + 12)
    }

    private func row(_ item: OmniItem, selected: Bool) -> some View {
        HStack(spacing: 10) {
            Image(systemName: item.symbol)
                .frame(width: 18)
                .foregroundStyle(selected ? Color.kurtAccent : .secondary)
            Text(item.label).lineLimit(1).truncationMode(.tail)
            if let tag = item.tag { Badge(text: tag.word, cls: tag.cls.rawValue) }
            Spacer(minLength: 8)
            Text(item.detail).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(RoundedRectangle(cornerRadius: 7).fill(selected ? Color.accentSoft : .clear))
        .contentShape(Rectangle())
    }
}

/// ⌘K: the same input over whatever is open.
struct CommandPalette: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var model = OmniModel(commandsOnEmpty: true)
    let prefill: String

    var body: some View {
        OmniField(model: model, placeholder: "Search or ask…", onRun: { dismiss() })
            .frame(width: 680)
            .onAppear { if !prefill.isEmpty { model.query = prefill } }
    }
}
