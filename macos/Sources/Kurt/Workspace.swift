import AppKit
import KurtKit
import Observation
import SwiftUI

/// What the window shows.
enum Route: Equatable {
    case desk
    case file(String)
    case atlas
    case ask(String)
    /// The library, and the paper open in it.
    case papers(String?)

    var isPapers: Bool {
        if case .papers = self { return true }
        return false
    }
}

struct FileEntry: Identifiable, Hashable {
    let path: String
    let dir: Bool
    let size: Int
    let modified: Double
    var id: String { path }
    var name: String { Paths.basename(path) }
}

/// Where to go in a document, once it is open.
enum Goal {
    case line(Int)
    /// A statement, a section or a page of a paper.
    case place(PaperPlace)
    /// To its page, with the paper it speaks of beside it.
    case beside(String)
}

/// What the inspector shows. Pages stack: a concept opened from a card can
/// be gone back from.
enum InspectorPage: Identifiable {
    case concept(String)
    case reference(String)
    case statement(analysis: JSON, id: String, dir: String)
    case overview(analysis: JSON, path: String, dir: String)
    case snippet(String)
    /// A paper of the library.
    case paper(String)
    case citation(key: String, text: String, url: String?)
    case relation(title: String, result: JSON)
    case openQuestions(name: String, list: JSON)
    case proofs(title: String, text: String, proofs: [JSON])
    case link(PaperLink, links: PdfLinks)
    case editLink(PaperLink, links: PdfLinks, fresh: Bool)
    case linksOverview(PdfLinks)

    var id: String {
        switch self {
        case .concept(let c): return "concept:\(c)"
        case .reference(let r): return "ref:\(r)"
        case .statement(_, let id, _): return "stmt:\(id)"
        case .overview: return "overview"
        case .snippet(let s): return "snippet:\(s.hashValue)"
        case .paper(let p): return "paper:\(p)"
        case .citation(let k, _, _): return "cite:\(k)"
        case .relation(let t, _): return "rel:\(t)"
        case .openQuestions(let n, _): return "open:\(n)"
        case .proofs(let t, _, _): return "proofs:\(t)"
        case .link(let l, _): return "link:\(l.id)"
        case .editLink(let l, _, _): return "edit:\(l.id)"
        case .linksOverview: return "links"
        }
    }
}

struct Toast: Identifiable, Equatable {
    enum Kind { case info, error }

    struct Choice: Identifiable {
        let label: String
        let run: () -> Void
        var id: String { label }
    }

    let id = UUID()
    let message: String
    let kind: Kind
    var choices: [Choice] = []
    /// A question stays until it is answered.
    var stays = false

    static func == (a: Toast, b: Toast) -> Bool { a.id == b.id }
}

/// What the menus and the window ask of the open document.
@MainActor
protocol DocumentCommands: AnyObject {
    /// What it adds to the menus and to the palette: compile, check, explain.
    var commands: [DocCommand] { get }
    func save()
    /// Shows the field to search it, if there is something to search.
    func find(replacing: Bool) -> Bool
    /// Goes to the next place of what is looked for, or back to the one
    /// before. Whether it can look for anything.
    func step(_ by: Int) -> Bool
    /// What its usual size is called, if it can be set larger and smaller.
    var usualSize: String? { get }
    func zoom(_ way: Zoom)
    func goto(line: Int)
    func visit(_ goal: Goal)
    /// Shows a statement of the paper that was analysed.
    func locate(_ element: JSON, in analysis: JSON)
    /// Shows a sentence of a statement or its proof, or at least the
    /// statement when the sentence cannot be found.
    func reveal(_ sentence: String, in element: JSON, of analysis: JSON)
}

extension DocumentCommands {
    func step(_ by: Int) -> Bool { false }
    var usualSize: String? { nil }
    func zoom(_ way: Zoom) {}
    func visit(_ goal: Goal) {
        if case .line(let line) = goal { goto(line: line) }
    }
    func locate(_ element: JSON, in analysis: JSON) {}
    func reveal(_ sentence: String, in element: JSON, of analysis: JSON) { locate(element, in: analysis) }
}

struct DocCommand: Identifiable {
    let label: String
    let symbol: String
    /// What the document is there for. It is bound to ⌘↵.
    var isMain = false
    let run: () -> Void
    var id: String { label }
}

/// One window: a folder, the engine over it, and what is shown.
@MainActor
@Observable
final class Workspace {
    let folder: URL
    private(set) var engine: Engine?
    var failure: String?
    var status: JSON = .null
    var files: [FileEntry] = []
    var name: String { folder.lastPathComponent }

    var route: Route = .desk
    private var back: [Route] = []
    /// What was gone back from.
    private var ahead: [Route] = []
    /// Where to go once the document opens.
    @ObservationIgnored var goal: Goal?

    /// Buttons of the open document, shown in the toolbar.
    let toolbar = DocumentToolbar()

    /// The library of papers.
    let papers = PapersModel()
    /// The papers being downloaded, by id.
    var fetching: Set<String> = []
    /// A paper that a site gives only to a person: the window for it is open.
    var errand: PaperErrand?
    /// A paper to be explained, if the person agrees to what that takes.
    var request: ExplanationRequest?
    /// Where the person was in the documents of all folders. It is kept, so
    /// that a paper is open where it was left the last time.
    private static var bookmarks: Bookmarks = UserDefaults.standard.data(forKey: "bookmarks").flatMap { try? JSONDecoder().decode(Bookmarks.self, from: $0) } ?? Bookmarks() {
        didSet { UserDefaults.standard.set(try? JSONEncoder().encode(bookmarks), forKey: "bookmarks") }
    }

    var inspector: [InspectorPage] = []
    var inspectorShown = false
    var toasts: [Toast] = []
    var paletteShown = false
    var palettePrefill = ""

    /// The outline of the open document, shown in the sidebar.
    var outline: [OutlineItem] = []
    /// Folders open in the sidebar.
    var expanded: Set<String> = []
    /// The open document. The toolbar and the outline are its own, and empty
    /// until it fills them.
    @ObservationIgnored weak var document: (any DocumentCommands)? {
        didSet {
            guard document !== oldValue else { return }
            toolbar.items = []
            outline = []
            changes += 1
        }
    }
    private var changes = 0
    /// The same for whatever is drawn again when another document is open.
    var current: (any DocumentCommands)? {
        _ = changes
        return document
    }
    /// The window it is in.
    @ObservationIgnored weak var window: NSWindow?

    /// The atlas: what is assumed, and what to show.
    var hypotheses: [String] {
        didSet { UserDefaults.standard.set(hypotheses, forKey: "hypotheses") }
    }
    var atlasFocus: String?
    /// The edges of a derivation to draw on the atlas: `[[from, to, kind]]`.
    var atlasPath: JSON = .null
    var atlasFootprint: [String]?

    @ObservationIgnored var atlasCache: JSON?
    @ObservationIgnored private var lexiconTask: Task<JSON, Never>?
    @ObservationIgnored private var toolsTask: Task<[JSON], Never>?

    init(folder: URL) {
        self.folder = folder
        hypotheses = UserDefaults.standard.stringArray(forKey: "hypotheses") ?? []
        papers.workspace = self
    }

    // MARK: - Opening

    func start() async {
        guard engine == nil else { return }
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let corpus = UserDefaults.standard.string(forKey: "corpusURL")
            engine = try await Engine.open(workspace: folder, corpusURL: corpus)
            status = (try? await engine!.get("/api/status")) ?? .null
            await refreshFiles()
            await papers.refresh()
            Launcher.shared.remember(folder)
        } catch {
            failure = error.localizedDescription
        }
    }

    func refreshFiles() async {
        guard let engine else { return }
        guard let r = try? await engine.get("/api/fs/list") else { return }
        files = r["entries"].array.map {
            FileEntry(path: $0["path"].str, dir: $0["dir"].isTrue, size: $0["size"].int ?? 0, modified: $0["modified"].double ?? 0)
        }
    }

    func refreshStatus() async {
        if let s = try? await engine?.get("/api/status") { status = s }
    }

    // MARK: - Navigation

    func go(_ r: Route) {
        if r == route { return }
        back.append(route)
        if back.count > 50 { back.removeFirst() }
        ahead = []
        route = r
        paletteShown = false
    }

    var canGoBack: Bool { !back.isEmpty }
    var canGoForward: Bool { !ahead.isEmpty }

    func goBack() {
        guard let r = back.popLast() else { return }
        ahead.append(route)
        goal = nil
        route = r
    }

    func goForward() {
        guard let r = ahead.popLast() else { return }
        back.append(route)
        goal = nil
        route = r
    }

    func open(_ path: String, line: Int? = nil) { open(path, at: line.map(Goal.line)) }

    func open(_ path: String, at goal: Goal?) {
        guard Paths.kind(path) != .other else {
            toast("Kurt cannot open .\(Paths.ext(path)) files", .error, action: ("Open in Finder", { [folder] in
                NSWorkspace.shared.activateFileViewerSelecting([folder.appendingPathComponent(path)])
            }))
            return
        }
        if case .file(let p) = route, p == path {
            guard let goal else { return }
            // It may still be loading.
            if let document { document.visit(goal) } else { self.goal = goal }
            return
        }
        self.goal = goal
        outline = []
        var dir = Paths.dirname(path)
        while !dir.isEmpty {
            expanded.insert(dir)
            dir = Paths.dirname(dir)
        }
        go(.file(path))
        var recent = self.recent.filter { $0 != path }
        recent.insert(path, at: 0)
        UserDefaults.standard.set(Array(recent.prefix(12)), forKey: recentKey)
    }

    /// The file that a link in a document of the folder `dir` leads to. Says
    /// so when there is none.
    func file(linked link: String, from dir: String) -> String? {
        let found = PaperPlace.file(link, from: dir) { path in
            var isDir: ObjCBool = false
            return FileManager.default.fileExists(atPath: url(path).path, isDirectory: &isDir) && !isDir.boolValue
        }
        if found == nil { toast("There is no “\(link.removingPercentEncoding ?? link)” where this link leads", .error) }
        return found
    }

    /// The same for a link in a PDF, which may have been completed to an
    /// address already.
    func file(linked url: URL, from dir: String) -> String? {
        let there = url.isFileURL ? url.standardizedFileURL.path : ""
        let root = folder.standardizedFileURL.path + "/"
        if there.hasPrefix(root) { return file(linked: String(there.dropFirst(root.count)), from: "") }
        return file(linked: url.isFileURL ? url.lastPathComponent : url.relativeString.components(separatedBy: "#")[0], from: dir)
    }

    /// Where the person was in a document when they left it.
    func bookmark(in path: String) -> Bookmark? { Self.bookmarks[url(path).path] }
    func keep(_ mark: Bookmark, in path: String) { Self.bookmarks[url(path).path] = mark }

    /// Looks for something in what is open, or else everywhere.
    func find(replacing: Bool = false) {
        if document?.find(replacing: replacing) != true { openPalette() }
    }

    /// Goes to the next place of what is looked for, or to the one before.
    func findNext(_ by: Int) {
        if document?.step(by) != true { NSSound.beep() }
    }

    func ask(_ q: String) { go(.ask(q)) }

    func showAtlas(focus: String? = nil, footprint: [String]? = nil) {
        atlasFocus = focus
        atlasFootprint = footprint
        if route != .atlas { go(.atlas) }
    }

    func toggleAtlas() {
        if route == .atlas { goBack() } else { showAtlas() }
    }

    func home() { go(.desk) }

    func openPalette(_ prefill: String = "") {
        palettePrefill = prefill
        paletteShown = true
    }

    private var recentKey: String { "recent:\(folder.path)" }
    var recent: [String] { UserDefaults.standard.stringArray(forKey: recentKey) ?? [] }

    // MARK: - The inspector

    func show(_ page: InspectorPage, push: Bool = false) {
        if push && inspectorShown { inspector.append(page) } else { inspector = [page] }
        inspectorShown = true
    }

    func showConcept(_ id: String, push: Bool = false) { show(.concept(id), push: push) }

    func inspectorBack() {
        if inspector.count > 1 { inspector.removeLast() }
    }

    // MARK: - Messages

    func toast(_ message: String, _ kind: Toast.Kind = .info, action: (String, () -> Void)? = nil) {
        let t = Toast(message: message, kind: kind, choices: action.map { [Toast.Choice(label: $0.0, run: $0.1)] } ?? [])
        toasts.append(t)
        // A long message, or one with something to do in it, takes more time.
        let seconds = max(kind == .error || action != nil ? 7 : 3.5, Double(message.count) * 0.06)
        Task {
            try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
            withdraw(t.id)
        }
    }

    /// Tells what came to an end while the person was busy with something
    /// else, or away: it stays until it is seen.
    func announce(_ message: String, _ kind: Toast.Kind = .info, choices: [Toast.Choice] = []) {
        toasts.append(Toast(message: message, kind: kind, choices: choices))
    }

    /// Offers a choice. It stops nobody, and stays until it is made or
    /// withdrawn because it no longer matters.
    func offer(_ message: String, _ choices: [Toast.Choice]) -> Toast.ID {
        let t = Toast(message: message, kind: .error, choices: choices, stays: true)
        toasts.append(t)
        return t.id
    }

    func withdraw(_ id: Toast.ID) { toasts.removeAll { $0.id == id } }

    func fail(_ error: Error) { toast(error.localizedDescription, .error) }

    // MARK: - Shared lookups

    /// The surface forms of every concept, to recognise terms in text.
    func lexicon() async -> JSON {
        if let t = lexiconTask { return await t.value }
        let engine = self.engine
        let t = Task { (try? await engine?.get("/api/kb/lexicon")) ?? .null }
        lexiconTask = t
        return await t.value
    }

    /// The formal tools and whether each is installed.
    func tools(refresh: Bool = false) async -> [JSON] {
        if !refresh, let t = toolsTask { return await t.value }
        let engine = self.engine
        let t = Task { (try? await engine?.get("/api/tools", refresh ? ["refresh": "true"] : [:]))?.array ?? [] }
        toolsTask = t
        return await t.value
    }

    func toolInstalled(_ id: String) async -> Bool {
        await tools().contains { $0["tool"]["id"].string == id && $0["status"]["available"].isTrue }
    }

    // MARK: - Files

    func url(_ path: String) -> URL { folder.appendingPathComponent(path) }

    var paths: Set<String> { Set(files.map(\.path)) }

    func createFile(_ name: String, content: String? = nil, open: Bool = true) async {
        guard let engine else { return }
        let path = content == nil ? Paths.fresh(name, taken: paths) : name
        do {
            if !paths.contains(path) || content == nil {
                var body: [String: JSON] = ["path": .string(path)]
                if let content { body["content"] = .string(content) }
                _ = try await engine.post("/api/fs/create", .object(body))
            }
            await refreshFiles()
            if open { self.open(path) }
        } catch {
            fail(error)
        }
    }

    /// Opens a file Kurt wrote (a model, a skeleton, an export), making it first.
    func newFile(_ path: String, _ content: String) {
        Task { await createFile(path, content: content) }
    }

    func openExample() async {
        guard let engine else { return }
        do {
            let r = try await engine.post("/api/fs/example")
            await refreshFiles()
            open(r["open"].str)
        } catch {
            fail(error)
        }
    }

    /// Renames a file or folder. What is open in it stays open.
    func rename(_ from: String, to: String) async {
        guard let engine, from != to, !to.isEmpty else { return }
        let work: @MainActor () async throws -> Void = {
            _ = try await engine.post("/api/fs/rename", ["from": .string(from), "to": .string(to)])
        }
        let doc = document as? DocumentModel
        do {
            if let doc, let buffer = doc.buffer, let path = Paths.moved(doc.path, from: from, to: to) {
                try await buffer.file.follow(to: path, work)
            } else {
                try await work()
            }
        } catch {
            fail(error)
            return
        }
        doc?.remember()
        Self.bookmarks.move(from: url(from).path, to: url(to).path)
        func moved(_ r: Route) -> Route {
            guard case .file(let p) = r, let q = Paths.moved(p, from: from, to: to) else { return r }
            return .file(q)
        }
        if moved(route) != route { route = moved(route) }
        back = back.map { moved($0) }
        ahead = ahead.map { moved($0) }
        UserDefaults.standard.set(recent.map { Paths.moved($0, from: from, to: to) ?? $0 }, forKey: recentKey)
        await refreshFiles()
    }

    /// Moves a file or folder to the Trash.
    func trash(_ path: String) async {
        func inside(_ p: String) -> Bool { Paths.moved(p, from: path, to: path) != nil }
        let doc = (document as? DocumentModel).flatMap { inside($0.path) ? $0 : nil }
        // What was typed last goes there with the rest.
        await doc?.buffer?.save(.mine)
        do {
            try FileManager.default.trashItem(at: url(path), resultingItemURL: nil)
            doc?.buffer?.discard()
            if case .file(let p) = route, inside(p) { route = .desk }
            await refreshFiles()
        } catch {
            fail(error)
        }
    }

    /// Copies files dropped on the window into the folder (PDFs into
    /// `papers/`) and opens the first.
    func add(_ urls: [URL]) async {
        var first: String?
        for u in urls {
            let isPDF = u.pathExtension.lowercased() == "pdf"
            let dir = isPDF ? "papers" : ""
            if u.path.hasPrefix(folder.path + "/") {
                first = first ?? String(u.path.dropFirst(folder.path.count + 1))
                continue
            }
            let destDir = dir.isEmpty ? folder : folder.appendingPathComponent(dir)
            try? FileManager.default.createDirectory(at: destDir, withIntermediateDirectories: true)
            let taken = Set((try? FileManager.default.contentsOfDirectory(atPath: destDir.path)) ?? [])
            let name = Paths.fresh(u.lastPathComponent, taken: taken)
            do {
                try FileManager.default.copyItem(at: u, to: destDir.appendingPathComponent(name))
                first = first ?? Paths.join(dir, name)
            } catch {
                fail(error)
            }
        }
        await refreshFiles()
        if let first { open(first) }
    }
}

struct OutlineItem: Identifiable, Hashable {
    let id = UUID()
    let label: String
    let level: Int
    let verdict: String
    let run: () -> Void

    static func == (a: OutlineItem, b: OutlineItem) -> Bool { a.id == b.id }
    func hash(into h: inout Hasher) { h.combine(id) }
}
