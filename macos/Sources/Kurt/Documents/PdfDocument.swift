import AppKit
import KurtKit
import PDFKit
import SwiftUI

/// The links of one PDF to formal sources, kept in `paper.pdf.links.json`.
@MainActor
@Observable
final class PdfLinks {
    let pdfPath: String
    var items: [PaperLink] = []
    @ObservationIgnored weak var view: KurtPDFView?
    @ObservationIgnored weak var workspace: Workspace?
    @ObservationIgnored private var last: Task<Void, Never>?
    @ObservationIgnored private var changes = 0

    init(pdfPath: String, workspace: Workspace) {
        self.pdfPath = pdfPath
        self.workspace = workspace
    }

    var file: String { "\(pdfPath).links.json" }
    var formalized: Int { items.filter { $0.status == "formalized" }.count }

    func load() async {
        items = (try? await read())?.items ?? []
        paint()
    }

    /// The links as the file has them now, and its version. Most papers have
    /// none yet, and no file.
    private func read() async throws -> (items: [PaperLink], version: String?) {
        guard let engine = workspace?.engine else { return ([], nil) }
        guard try await engine.get("/api/fs/stat", ["path": file])["exists"].isTrue else { return ([], nil) }
        let (data, version) = try await engine.read(file)
        let json = try JSON(data: data)
        return (PaperLink.parse(json), version)
    }

    func paint() { view?.showRegions(items) }

    func update(_ link: PaperLink) {
        change { all in
            if let i = all.firstIndex(where: { $0.id == link.id }) { all[i] = link } else { all.append(link) }
        }
    }

    func remove(_ link: PaperLink) {
        change { $0.removeAll { $0.id == link.id } }
    }

    /// Makes a change here, and in the file as it is by then: Git or another
    /// window may have brought in links of others.
    private func change(_ edit: @escaping (inout [PaperLink]) -> Void) {
        edit(&items)
        paint()
        changes += 1
        let mine = changes
        let before = last
        last = Task {
            await before?.value
            guard let workspace, let engine = workspace.engine else { return }
            do {
                let there = try await read()
                var all = there.items
                edit(&all)
                let doc = PaperLink.document(all, source: Paths.basename(pdfPath))
                try await engine.write(file, doc.data(pretty: true), base: there.version)
                // The file does not have the changes yet that came after.
                guard mine == changes else { return }
                items = all
                paint()
            } catch {
                workspace.toast("\(Paths.basename(file)) was not saved: \(error.localizedDescription)", .error)
            }
        }
    }

    func reveal(_ link: PaperLink) {
        view?.scroll(toPage: link.subject.page, fraction: max(0, (link.subject.rect.count > 1 ? link.subject.rect[1] : 0) - 0.05))
    }

    /// A new link for the passage selected in the PDF.
    func createFromSelection() {
        guard let subject = view?.selectionRegion() else {
            workspace?.toast("Select a sentence, an equation or a proof step first.")
            return
        }
        let head = subject.text.range(of: #"^(Theorem|Lemma|Proposition|Corollary|Definition|Claim)\b"#, options: .regularExpression)
        let kind = head.map { subject.text[$0].lowercased() } ?? "proof_step"
        let link = PaperLink(id: "link-\(String(Int(Date().timeIntervalSince1970 * 1000), radix: 36))", kind: kind, status: "formalized", relation: "exactMatch", subject: subject, object: [PaperLink.Target(type: "lean")])
        workspace?.show(.editLink(link, links: self, fresh: true))
    }
}

@MainActor
@Observable
final class PdfModel: DocumentModel {
    let view = KurtPDFView(frame: .zero)
    let links: PdfLinks
    var analysis: JSON?
    /// What the library has on this paper.
    var record: JSON = .null
    var loaded = false
    var failure: String?
    var selection = ""
    @ObservationIgnored private let popover = ConceptPopover()
    /// Where the heading of each statement stands: its page, how far down in
    /// parts of the page, and its box.
    @ObservationIgnored private var places: [String: (page: Int, y: Double, box: CGRect)] = [:]
    /// Where to go once the paper is there, or once Kurt has read it.
    @ObservationIgnored private var wanted: PaperPlace?
    /// Whether it is on screen, at the place where it was opened.
    @ObservationIgnored private var there = false

    override init(path: String, workspace: Workspace) {
        links = PdfLinks(pdfPath: path, workspace: workspace)
        super.init(path: path, workspace: workspace)
    }

    override var commands: [DocCommand] {
        [
            DocCommand(label: "Show the paper at a glance", symbol: "text.magnifyingglass", isMain: true) { [weak self] in self?.overview() },
            DocCommand(label: "Explain the main proof with Claude…", symbol: "sparkles") { [weak self] in self?.explain() },
            DocCommand(label: "Show the links to formal sources", symbol: "link") { [weak self] in self?.showLinks() },
            DocCommand(label: "Ask Kurt about the selection", symbol: "questionmark.bubble") { [weak self] in self?.askSelection() },
            DocCommand(label: "Link the selection to a formal source", symbol: "link.badge.plus") { [weak self] in self?.links.createFromSelection() },
            DocCommand(label: "Fit the page width", symbol: "arrow.left.and.right") { [weak self] in self?.zoom(.usual) },
        ]
    }

    override func save() {}

    override func find(replacing: Bool) -> Bool {
        view.search.open()
        return true
    }

    override func step(_ by: Int) -> Bool { view.step(by) }

    override var usualSize: String? { "Zoom to Fit" }
    override func zoom(_ way: Zoom) { view.zoom(way) }

    func overview() {
        if let analysis { workspace.show(.overview(analysis: analysis, path: path, dir: "")) }
    }

    func explain() { workspace.explainProof(of: path) }

    func showLinks() { showLinksOverview() }

    override var bookmark: Bookmark? {
        guard there, let place = view.place else { return nil }
        return place.down > 0 ? Bookmark(at: place.page, part: place.part) : Bookmark()
    }

    override func visit(_ goal: Goal) {
        if case .place(let place) = goal { go(to: place) }
    }

    /// Goes to a place that a link names: at once to its page, and to the
    /// statement or section when Kurt knows where that is.
    private func go(to place: PaperPlace) {
        wanted = nil
        guard loaded else {
            wanted = place
            return
        }
        guard let analysis else {
            wanted = place
            if let page = place.page { view.scroll(toPage: page) }
            return
        }
        if let id = place.statement(in: analysis)?["id"].string, let spot = places[id], let page = view.page(spot.page) {
            view.flash(spot.box, on: page)
        } else if let s = place.section(in: analysis), let page = s["page"].int {
            view.scroll(toPage: page, fraction: max(0, (locate(s["title"].str, onPage: page) ?? 0) - 0.03))
        } else if let page = place.page {
            view.scroll(toPage: page)
        }
    }

    func askSelection() {
        let t = view.selectedText
        guard t.count >= 3 else {
            workspace.toast("Select a passage of the paper first.")
            return
        }
        workspace.show(.snippet(t))
    }

    func load() async {
        let url = workspace.url(path)
        guard let doc = PDFDocument(url: url) else {
            failure = "This PDF cannot be read."
            return
        }
        view.document = doc
        view.autoScales = true
        view.displayMode = .singlePageContinuous
        view.displaysPageBreaks = true
        view.backgroundColor = Palette.paper2
        view.pageShadowsEnabled = true
        links.view = view
        loaded = true
        view.onBadge = { [weak self] id in self?.showStatement(id) }
        view.onRegion = { [weak self] id in
            guard let self, let l = self.links.items.first(where: { $0.id == id }) else { return }
            self.workspace.show(.link(l, links: self.links))
        }
        view.onAsk = { [weak self] t in self?.workspace.show(.snippet(t)) }
        view.onLink = { [weak self] in self?.links.createFromSelection() }
        view.onFile = { [weak self] url, place in self?.follow(url, to: place) }
        view.onSelectionChange = { [weak self] t in
            self?.selection = t
            self?.updateToolbar()
        }
        await view.settled()
        if let wanted {
            go(to: wanted)
        } else if let mark = workspace.bookmark(in: path), let page = mark.at {
            view.turn(to: KurtPDFView.Place(page: page, part: mark.part ?? 0, down: 0.4))
        }
        there = true
        let lexicon = await workspace.lexicon()
        view.onHover = { [weak self] page, point in
            guard let self else { return }
            guard let hit = conceptAt(page, point, lexicon: lexicon), let sel = page.selection(for: hit.range) else {
                self.popover.close()
                return
            }
            let box = self.view.convert(sel.bounds(for: page), from: page)
            self.popover.show(hit.id, lexicon: lexicon, at: box, in: self.view) { id in self.workspace.showConcept(id) }
        }
        updateToolbar()
        await links.load()
        updateToolbar()
        await analyze()
        if analysis != nil, let wanted { go(to: wanted) }
    }

    /// A link to another file: Kurt shows that instead of this one.
    private func follow(_ url: URL, to place: PaperPlace) {
        guard let file = workspace.file(linked: url, from: dir) else { return }
        workspace.open(file, at: .place(place))
    }

    func updateToolbar() {
        var items: [ToolbarAction] = []
        if selection.count >= 3 {
            items.append(ToolbarAction(id: "ask", label: "Ask Kurt", symbol: "questionmark.bubble", help: "What Kurt reads in the selected passage") { [weak self] in self?.askSelection() })
            items.append(ToolbarAction(id: "link", label: "Link", symbol: "link.badge.plus", help: "Link the selected passage to its formal source") { [weak self] in self?.links.createFromSelection() })
        }
        if !links.items.isEmpty {
            items.append(ToolbarAction(id: "links", label: "\(links.formalized)/\(links.items.count) linked", symbol: "link", help: "Links to formal sources") { [weak self] in self?.showLinksOverview() })
        }
        if analysis != nil {
            let alert = analysis?["claims"].array.contains { $0["checks"].array.contains { $0["status"].string == "separated" } } ?? false
            items.append(ToolbarAction(id: "glance", label: "At a glance", symbol: alert ? "exclamationmark.triangle" : "text.magnifyingglass", help: "The paper at a glance: verdicts, advice, concepts") { [weak self] in self?.overview() })
        }
        show(toolbar: items)
    }

    func showLinksOverview() {
        workspace.show(.linksOverview(links))
    }

    func showStatement(_ id: String) {
        guard let analysis else { return }
        workspace.show(.statement(analysis: analysis, id: id, dir: ""))
    }

    override func goto(line: Int) {}

    override func locate(_ element: JSON, in analysis: JSON) {
        if let p = places[element["id"].str] { view.scroll(toPage: p.page, fraction: p.y) }
    }

    override func reveal(_ sentence: String, in element: JSON, of analysis: JSON) {
        let proof = element["proof"]
        let first = element["page"].int ?? proof["page"].int ?? 1
        let last = max(first, proof["end_page"].int ?? proof["page"].int ?? first)
        let found = view.passage(ReadingText.needles(sentence), pages: first...last, after: element["heading"].str.components(separatedBy: " (")[0])
        guard let found else { return locate(element, in: analysis) }
        view.letGo()
        view.go(to: found)
        view.setCurrentSelection(found, animate: true)
    }

    private func analyze() async {
        guard let engine = workspace.engine else { return }
        do {
            let r = try await engine.post("/api/pdf/analyze", ["path": .string(path)])
            record = r["corpus"]
            let a = r["analysis"].with("cited", r["cited"]).with("record", record)
            analysis = a
            if shown, record["standing"].string == "broken" {
                let by = PaperText.reports(record).first { $0["kind"].string == "breaks" }
                let id = record["id"].str
                workspace.toast("This paper is reported broken by “\(by?["other_title"].str ?? "another")”", .error, action: ("Show", { [weak self] in
                    self?.workspace.show(.paper(id))
                }))
            }
            updateToolbar()
            await placeMarks(a)
        } catch {
            workspace.fail(error)
        }
    }

    /// Where a heading starts on a page, as a fraction of its height from the top.
    private func locate(_ text: String, onPage number: Int) -> Double? {
        guard let page = view.page(number), let all = page.string else { return nil }
        let pb = page.bounds(for: view.displayBox)
        // The start of a heading with a formula in it is better than nothing.
        let start = String(text.prefix { $0.isLetter || $0.isNumber || " -,'".contains($0) })
        for needle in unique([text, start]) where needle.count > 3 || needle == text {
            if let r = ReadingText.heading(needle, in: all), let box = page.box(of: r, in: all) {
                return Double((pb.maxY - box.maxY) / pb.height)
            }
        }
        return nil
    }

    /// Puts each statement's verdict in the margin beside its heading and
    /// fills the outline with sections and statements in reading order. Page
    /// by page, so that a long paper can be scrolled meanwhile.
    private func placeMarks(_ a: JSON) async {
        view.clearMarks(BadgeAnnotation.self)
        places = [:]
        var number = 0
        var text = ""
        for e in a["elements"].array {
            guard let n = e["page"].int, let page = view.page(n) else { continue }
            if n != number {
                await Task.yield()
                if Task.isCancelled { return }
                number = n
                text = page.string ?? ""
            }
            let heading = e["heading"].str.components(separatedBy: " (").first ?? e["heading"].str
            let r = ReadingText.heading(heading, in: text) ?? ReadingText.find(String(e["snippet"].str.prefix(40)), in: text)
            guard let r, let box = page.box(of: r, in: text) else { continue }
            let pb = page.bounds(for: view.displayBox)
            let y = box.maxY
            places[e["id"].str] = (n, Double((pb.maxY - y) / pb.height), box)
            let v = Verdict.of(a, e["id"].str)
            guard v.cls != .none else { continue }
            view.mark(BadgeAnnotation(at: CGPoint(x: pb.minX + 14, y: y - 13), elementId: e["id"].str, cls: v.cls.rawValue, title: "\(e["heading"].str): \(v.word)"), on: page)
        }
        struct Entry { let label: String; let level: Int; let order: Int; let verdict: String; let run: () -> Void }
        var entries: [Entry] = a["sections"].array.map { s in
            let page = s["page"].int ?? 1
            let y = locate(s["title"].str, onPage: page) ?? 0
            let label = "\(s["number"].str)  \(s["title"].str)".trimmingCharacters(in: .whitespaces)
            return Entry(label: label, level: s["level"].int ?? 1, order: s["order"].int ?? 0, verdict: "none") { [weak self] in
                self?.view.scroll(toPage: page, fraction: max(0, y - 0.03))
            }
        }
        for e in a["elements"].array {
            let id = e["id"].str
            let p = places[id]
            let page = e["page"].int ?? 1
            entries.append(Entry(label: e["heading"].str, level: 5, order: e["order"].int ?? 0, verdict: Verdict.of(a, id).cls.rawValue) { [weak self] in
                self?.view.scroll(toPage: page, fraction: max(0, (p?.y ?? 0) - 0.04))
                self?.showStatement(id)
            })
        }
        entries.sort { $0.order < $1.order }
        show(outline: entries.map { OutlineItem(label: $0.label, level: $0.level, verdict: $0.verdict, run: $0.run) })
    }
}

struct PdfDocumentView: View {
    let path: String
    @Environment(Workspace.self) private var workspace
    @State private var model: PdfModel?

    var body: some View {
        Group {
            if let model {
                if let failure = model.failure {
                    LoadFailure(message: failure)
                } else {
                    PDFPane(view: model.view)
                }
            } else {
                Loading()
            }
        }
        .task {
            let m = PdfModel(path: path, workspace: workspace)
            guard m.attach() else { return }
            model = m
            await m.load()
        }
        .onDisappear { model?.detach() }
    }
}
