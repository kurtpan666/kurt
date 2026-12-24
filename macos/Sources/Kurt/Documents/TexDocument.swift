import AppKit
import KurtKit
import PDFKit
import SwiftUI

@MainActor
@Observable
final class TexModel: DocumentModel {
    enum Pane { case preview, pdf }

    var pane: Pane = .preview
    /// A paper that this document speaks of, over the source while it is
    /// looked at.
    private(set) var beside: PdfModel?
    var analysis: JSON?
    var canCompile = false
    var hasPDF = false
    var compiling = false
    var failure: String?
    @ObservationIgnored var preview: PreviewController!
    @ObservationIgnored let pdf = KurtPDFView(frame: .zero)
    @ObservationIgnored private var tex: JSON = .null
    @ObservationIgnored private var root = ""
    @ObservationIgnored private var bibliography: JSON = []
    /// The keys in the list of references, every key of its `.bib` files, and
    /// the version of those files.
    @ObservationIgnored private var listed: [String] = []
    @ObservationIgnored private var keys: [String] = []
    @ObservationIgnored private var keysVersion: String?
    @ObservationIgnored private var outline: JSON = []
    @ObservationIgnored private var labels: [String] = []
    @ObservationIgnored private var macros: [String] = []
    @ObservationIgnored private var buildMarks: [Mark] = []
    @ObservationIgnored private var sourceMarks: [Mark] = []
    @ObservationIgnored private let renderSoon = Debouncer(milliseconds: 60)
    @ObservationIgnored private let analyzeSoon = Debouncer(milliseconds: 450)
    @ObservationIgnored private let popover = ConceptPopover()
    @ObservationIgnored private var lexicon: JSON = .null
    /// Where to go once the paper was read.
    @ObservationIgnored private var wanted: PaperPlace?
    /// What is read in the typeset page: the passage of a line, and how far
    /// down it. None at the top.
    @ObservationIgnored private var read: (line: Int, part: Double)?
    @ObservationIgnored private var resuming = false
    /// How often the paper was read: of two answers, the later question's counts.
    @ObservationIgnored private var readings = 0

    override var commands: [DocCommand] {
        var list = [
            DocCommand(label: "Show the paper at a glance", symbol: "text.magnifyingglass", isMain: !canCompile) { [weak self] in self?.overview() },
            DocCommand(label: "Explain the main proof with Claude…", symbol: "sparkles") { [weak self] in self?.explain() },
        ]
        if hasPDF {
            list.append(DocCommand(label: pane == .pdf ? "Show the typeset page" : "Show the PDF", symbol: "doc.richtext") { [weak self] in self?.switchPane() })
        }
        if canCompile {
            list.append(DocCommand(label: "Compile to PDF", symbol: "play", isMain: true) { [weak self] in Task { await self?.compile() } })
            list.append(DocCommand(label: "Show this line in the PDF", symbol: "arrow.right.doc.on.clipboard") { [weak self] in Task { await self?.forward() } })
        }
        return list
    }

    /// Between the typeset page and the PDF that was compiled.
    private func switchPane() {
        pane = pane == .pdf ? .preview : .pdf
        updateToolbar()
    }

    /// Searches what the person reads: the source, unless the PDF beside it
    /// or in its place was clicked last. The typeset page follows the source.
    override func find(replacing: Bool) -> Bool {
        if let beside { return beside.find(replacing: replacing) }
        if pane == .pdf, editor?.hasKeys != true, !replacing {
            pdf.search.open()
            return true
        }
        return super.find(replacing: replacing)
    }

    override func step(_ by: Int) -> Bool {
        if let beside, beside.step(by) { return true }
        if pane == .pdf, pdf.step(by) { return true }
        return super.step(by)
    }

    override func zoom(_ way: Zoom) {
        if let beside, beside.view.hasKeys { return beside.zoom(way) }
        if pane == .pdf, editor?.hasKeys != true { pdf.zoom(way) } else { super.zoom(way) }
    }

    func overview() {
        if let analysis { workspace.show(.overview(analysis: analysis, path: path, dir: dir)) }
    }

    func explain() { workspace.explainProof(of: path) }

    // MARK: - Where the person was

    override var bookmark: Bookmark? {
        guard var mark = super.bookmark else { return nil }
        mark.at = read?.line
        mark.part = read?.part
        mark.beside = beside?.path
        return mark
    }

    override func remember() {
        beside?.remember()
        super.remember()
    }

    override func resume(_ mark: Bookmark) {
        // The page goes to what was read, not to the cursor.
        resuming = mark.at != nil
        super.resume(mark)
        resuming = false
        if let line = mark.at {
            read = (line, mark.part ?? 0)
            preview.turn(to: line, part: mark.part ?? 0)
        }
        if let paper = mark.beside, FileManager.default.fileExists(atPath: workspace.url(paper).path) { show(beside: paper) }
    }

    // MARK: - The paper beside it

    override func visit(_ goal: Goal) {
        switch goal {
        case .line(let line): goto(line: line)
        case .beside(let paper): show(beside: paper)
        case .place(let place):
            wanted = place
            arrive()
        }
    }

    /// Goes to the place that a link named, once the paper was read: to a
    /// statement or a section by the number it has in print.
    private func arrive() {
        guard let analysis, let place = wanted else { return }
        wanted = nil
        guard let there = place.statement(in: analysis) ?? place.section(in: analysis) else { return }
        show(there["anchor"], of: analysis)
    }

    /// Shows a paper in the place of the source, so that both can be read.
    private func show(beside paper: String, at place: PaperPlace? = nil) {
        if beside?.path != paper {
            beside?.remember()
            let model = PdfModel(path: paper, workspace: workspace)
            beside = model
            editor?.covered = true
            Task { await model.load() }
        }
        if let place { beside?.visit(.place(place)) }
    }

    /// Goes back to the source.
    func showSource() {
        beside?.remember()
        beside = nil
        editor?.covered = false
    }

    /// Follows a link to another file. A PDF is shown beside the page that
    /// speaks of it.
    private func follow(_ file: String?, to place: PaperPlace) {
        guard let file else { return }
        if Paths.kind(file) == .pdf { show(beside: file, at: place) } else { workspace.open(file, at: .place(place)) }
    }

    /// Something asks for a line of the source.
    override func goto(line: Int) {
        showSource()
        super.goto(line: line)
    }

    /// Goes to a line in the page, and in the source if that is shown.
    private func turn(to line: Int) {
        if beside == nil { editor?.goto(line: line) }
        preview.sync(line: line, force: true)
    }

    /// The source in its editor, and the page beside it.
    func load() async {
        preview = PreviewController(workspace: workspace.folder)
        preview.onMessage = { [weak self] m in self?.heard(m) }
        do {
            let editor = try await loadEditor { [weak self] _ in
                self?.renderSoon.call { self?.render() }
                self?.analyzeSoon.call { await self?.analyze() }
            }
            editor.onCursorLine = { [weak self] line in
                guard let self, self.pane == .preview, !self.resuming else { return }
                self.preview.sync(line: line)
            }
            editor.completions = { [weak self] kind, _ in
                guard let self else { return [] }
                switch kind {
                case .label: return self.labels
                case .citation: return self.citable
                case .macro: return self.macros
                }
            }
        } catch {
            failure = error.localizedDescription
            return
        }
        pdf.autoScales = true
        pdf.displayMode = .singlePageContinuous
        pdf.backgroundColor = Palette.paper2
        pdf.onSourceClick = { [weak self] page, x, y in Task { await self?.inverse(page: page, x: x, y: y) } }
        pdf.onFile = { [weak self] url, place in
            guard let self else { return }
            self.follow(self.workspace.file(linked: url, from: self.dir), to: place)
        }
        render()
    }

    /// What Kurt makes of the paper.
    func study() async {
        guard failure == nil else { return }
        lexicon = await workspace.lexicon()
        guard shown else { return }
        preview.lexicon(lexicon)
        await analyze()
        await probeBuild()
    }

    private func render() {
        guard let editor else { return }
        preview.render(text: editor.text, bibliography: bibliography, dir: dir)
    }

    /// What the page reports.
    private func heard(_ m: JSON) {
        switch m["type"].str {
        case "goto":
            if let line = m["line"].int { goto(line: line) }
        case "ref":
            if let line = m["line"].int { turn(to: line) }
        case "file":
            follow(workspace.file(linked: m["file"].str, from: dir), to: PaperPlace(name: m["text"].str, page: m["page"].int))
        case "cite":
            let key = m["key"].str
            let b = bibliography.array.first { $0["key"].string == key }
            workspace.show(.citation(key: key, text: b?["text"].string ?? "This key is not in the bibliography.", url: b?["url"].string))
        case "statement":
            if let analysis { workspace.show(.statement(analysis: analysis, id: m["id"].str, dir: dir)) }
        case "concept":
            popover.close()
            workspace.showConcept(m["id"].str)
        case "hover":
            popover.show(m["id"].str, lexicon: lexicon, at: preview.box(m), in: preview.webView) { [weak self] id in self?.workspace.showConcept(id) }
        case "read":
            let line = m["line"].int ?? 0
            read = line > 0 ? (line, m["part"].double ?? 0) : nil
        case "unhover":
            break
        case "rendered":
            outline = m["outline"]
            labels = m["labels"].array.compactMap { $0["name"].string }
            macros = m["macros"].strings.map { $0.hasPrefix("\\") ? String($0.dropFirst()) : $0 }.filter { $0.range(of: "^[A-Za-z]+$", options: .regularExpression) != nil }
            paintOutline()
        default:
            break
        }
    }

    override func locate(_ element: JSON, in analysis: JSON) {
        // It may be a statement of the paper beside this document.
        if let beside, element["anchor"].isNull { return beside.locate(element, in: analysis) }
        show(element["anchor"], of: analysis)
    }

    override func reveal(_ sentence: String, in element: JSON, of analysis: JSON) {
        if let beside, element["anchor"].isNull { return beside.reveal(sentence, in: element, of: analysis) }
        let proof = element["proof"]["anchor"]
        show(proof.isNull ? element["anchor"] : proof, of: analysis, sentence: sentence)
    }

    /// Goes to a passage of the source, in this file or another one, and to
    /// the line of `sentence` in it when its words are found there.
    private func show(_ anchor: JSON, of analysis: JSON, sentence: String = "") {
        guard let file = anchor["file"].int, let line = anchor["line"].int else { return }
        let source = analysis["files"][file].str
        guard source == path else { return workspace.open(source, line: line) }
        let at = editor.flatMap { ReadingText.line(of: sentence, in: $0.text, lines: line...max(line, anchor["end_line"].int ?? line)) } ?? line
        goto(line: at)
        preview.sync(line: at, force: true)
    }

    /// Statements of this file by the line they start on.
    private func statementsByLine() -> [Int: JSON] {
        guard let analysis else { return [:] }
        var out: [Int: JSON] = [:]
        for e in analysis["elements"].array {
            let anchor = e["anchor"]
            guard let file = anchor["file"].int, analysis["files"][file].string == path, let line = anchor["line"].int else { continue }
            out[line] = e
        }
        return out
    }

    private func paintOutline() {
        let byLine = statementsByLine()
        show(outline: outline.array.map { o in
            let line = o["line"].int ?? 1
            let e = o["kind"].string == "statement" ? byLine[line] : nil
            let v = e.map { Verdict.of(analysis ?? .null, $0["id"].str).cls.rawValue } ?? "none"
            let number = o["kind"].string == "section" && !(o["number"].str.isEmpty) ? o["number"].str + "  " : ""
            return OutlineItem(label: number + o["title"].str, level: o["level"].int ?? 1, verdict: v) { [weak self] in self?.turn(to: line) }
        })
    }

    /// The keys that can be cited, those in use first.
    private var citable: [String] {
        let used = Set(listed)
        return listed + keys.filter { !used.contains($0) }
    }

    private func analyze() async {
        guard let engine = workspace.engine, let editor else { return }
        readings += 1
        let mine = readings
        let ask: JSON = ["path": .string(path), "text": .string(editor.text), "keys": keysVersion.map(JSON.string) ?? .null]
        guard let r = try? await engine.post("/api/tex/analyze", ask), mine == readings else { return }
        analysis = r["analysis"].with("cited", r["cited"])
        tex = r["tex"]
        root = r["root"].string ?? root
        let fileIndex = tex["files"].array.firstIndex { $0.string == path }
        sourceMarks = tex["diagnostics"].array.compactMap { d in
            guard d["loc"]["file"].int == fileIndex, let line = d["loc"]["line"].int else { return nil }
            return Mark(line: line, severity: d["severity"].str, message: d["message"].str)
        }
        editor.setMarks(sourceMarks + buildMarks)
        let works = tex["bibliography"].array
        listed = works.map { $0["key"].str }
        if let version = tex["keys_version"].string, version != keysVersion {
            keysVersion = version
            keys = tex["keys"].strings
        }
        let there = works.map { b -> JSON in
            ["key": b["key"], "label": b["label"], "who": b["who"], "year": b["year"], "text": b["text"], "url": b["url"]]
        }
        let missing = tex["missing"].strings.map { key -> JSON in ["key": .string(key), "text": "", "missing": true] }
        let bib: JSON = .array(there + missing)
        if bib != bibliography {
            bibliography = bib
            render()
        }
        let byLine = statementsByLine()
        preview.badges(.array(byLine.compactMap { line, e in
            let v = Verdict.of(analysis ?? .null, e["id"].str)
            guard v.cls != .none else { return nil }
            return ["line": .number(Double(line)), "cls": .string(v.cls.rawValue), "id": e["id"], "title": .string(v.word)]
        }))
        paintOutline()
        updateToolbar()
        arrive()
    }

    private func probeBuild() async {
        guard let engine = workspace.engine else { return }
        guard let r = try? await engine.post("/api/tex/built", ["path": .string(path)]) else { return }
        root = r["root"].string ?? root
        canCompile = !r["engines"]["engines"].array.isEmpty
        if let v = r["pdf_version"].string { await showPDF(version: v, switchTo: false) }
        updateToolbar()
    }

    func updateToolbar() {
        var items: [ToolbarAction] = []
        if let analysis, !(analysis["elements"].array.isEmpty && analysis["concepts"].array.isEmpty) {
            let alert = analysis["claims"].array.contains { $0["checks"].array.contains { $0["status"].string == "separated" } }
            items.append(ToolbarAction(id: "glance", label: "At a glance", symbol: alert ? "exclamationmark.triangle" : "text.magnifyingglass", help: "The paper at a glance: verdicts, advice, concepts") { [weak self] in self?.overview() })
        }
        if hasPDF {
            items.append(ToolbarAction(id: "pane", label: pane == .pdf ? "Preview" : "PDF", symbol: pane == .pdf ? "doc.richtext" : "doc.text.image", help: pane == .pdf ? "Show the typeset preview" : "Show the compiled PDF") { [weak self] in
                self?.switchPane()
            })
        }
        if canCompile {
            items.append(ToolbarAction(id: "compile", label: "Compile", symbol: "play.fill", busy: compiling, help: "Compile to PDF  ⌘↵") { [weak self] in Task { await self?.compile() } })
        }
        show(toolbar: items)
    }

    func compile() async {
        guard let engine = workspace.engine, !compiling else { return }
        compiling = true
        updateToolbar()
        defer {
            compiling = false
            updateToolbar()
        }
        await buffer?.save()
        do {
            let r = try await engine.post("/api/tex/compile", ["path": .string(path)])
            root = r["root"].string ?? root
            let items = r["log"]["items"].array
            buildMarks = items.compactMap { i in
                guard i["file"].string == path, let line = i["line"].int, i["severity"].string != "info" else { return nil }
                return Mark(line: line, severity: i["severity"].str, message: i["message"].str)
            }
            editor?.setMarks(sourceMarks + buildMarks)
            let errors = r["log"]["errors"].int ?? 0
            if errors > 0, let first = items.first(where: { $0["severity"].string == "error" }) {
                var action: (String, () -> Void)?
                if let line = first["line"].int {
                    let file = first["file"].str
                    action = ("Line \(line)", { [weak self] in
                        guard let self else { return }
                        if file == self.path { self.goto(line: line) } else { self.workspace.open(file, line: line) }
                    })
                }
                workspace.toast("\(errors) error\(errors > 1 ? "s" : ""): \(first["message"].str)", .error, action: action)
            }
            if let v = r["pdf_version"].string {
                await showPDF(version: v, switchTo: true)
                if errors == 0 { await forward() }
            } else if errors == 0 {
                workspace.toast("No PDF was produced", .error)
            }
        } catch {
            workspace.fail(error)
        }
    }

    private func showPDF(version: String, switchTo: Bool) async {
        guard let engine = workspace.engine else { return }
        let reply = await engine.send("GET", Engine.uri("/api/tex/pdf", ["root": root, "v": version]))
        guard reply.ok, let doc = PDFDocument(data: reply.body) else { return }
        // What is read stays where it is across builds.
        let place = pdf.place
        pdf.document = doc
        if let place {
            pdf.layoutDocumentView()
            pdf.turn(to: place)
        }
        hasPDF = true
        if switchTo { pane = .pdf }
        updateToolbar()
    }

    func forward() async {
        guard let engine = workspace.engine, hasPDF, let editor else { return }
        guard let r = try? await engine.post("/api/tex/forward", ["root": .string(root), "file": .string(path), "line": .number(Double(editor.line))]) else { return }
        let s = r["spots"][0]
        guard let page = s["page"].int else { return }
        pane = .pdf
        updateToolbar()
        let h = s["height"].double ?? 10
        pdf.flash(page: page, x: s["h"].double ?? 0, y: (s["v"].double ?? 0) - h, width: s["width"].double ?? 200, height: h + 3)
    }

    private func inverse(page: Int, x: Double, y: Double) async {
        guard let engine = workspace.engine else { return }
        guard let r = try? await engine.post("/api/tex/inverse", ["root": .string(root), "page": .number(Double(page)), "x": .number(x), "y": .number(y)]) else { return }
        let spot = r["spot"]
        guard let file = spot["file"].string, let line = spot["line"].int else { return }
        if file == path { goto(line: line) } else { workspace.open(file, line: line) }
    }
}

struct TexDocumentView: View {
    let path: String
    @Environment(Workspace.self) private var workspace
    @State private var model: TexModel?

    var body: some View {
        Group {
            if let model, let editor = model.editor {
                HSplitView {
                    ZStack {
                        SourceEditor(controller: editor)
                        if let paper = model.beside { PaperBeside(paper: paper) { model.showSource() } }
                    }
                    .frame(minWidth: 320, idealWidth: 560)
                    ZStack {
                        PreviewPane(controller: model.preview)
                            .opacity(model.pane == .preview ? 1 : 0)
                        PDFPane(view: model.pdf)
                            .opacity(model.pane == .pdf ? 1 : 0)
                            .allowsHitTesting(model.pane == .pdf)
                    }
                    .frame(minWidth: 320, idealWidth: 620)
                    .background(Color.paper2)
                }
            } else if let failure = model?.failure {
                LoadFailure(message: failure)
            } else {
                Loading()
            }
        }
        .task {
            let m = TexModel(path: path, workspace: workspace)
            await m.load()
            guard m.attach() else { return }
            model = m
            await m.study()
        }
        .onDisappear { model?.detach() }
    }
}

/// The paper that a document speaks of, in the place of its source.
private struct PaperBeside: View {
    let paper: PdfModel
    let close: () -> Void
    @Environment(Workspace.self) private var workspace

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Text(Paths.basename(paper.path)).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                Spacer()
                Button("Open by Itself") { workspace.open(paper.path) }
                Button("Show the Source", action: close)
            }
            .buttonStyle(.link)
            .font(.callout)
            .padding(.horizontal, 14)
            .padding(.vertical, 7)
            .background(Color.panel)
            Divider()
            if let failure = paper.failure {
                LoadFailure(message: failure)
            } else {
                PDFPane(view: paper.view).id(paper.path)
            }
        }
        .background(Color.paper2)
    }
}
