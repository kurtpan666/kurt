import AppKit
import KurtKit
import SwiftUI

/// What a window does with the papers of the library: shows them, brings
/// their PDFs into the folder, and cites them in what is being written.
extension Workspace {
    // MARK: - Showing

    /// The library as it was left; or narrowed to something else.
    func showPapers(narrowed filter: PaperFilter? = nil) {
        if let filter {
            papers.narrow { $0 = filter }
            papers.last = nil
        }
        paletteShown = false
        if route.isPapers {
            if filter == nil { papers.searches += 1 } else { route = .papers(nil) }
        } else {
            go(.papers(papers.last))
        }
    }

    /// A paper of the library, on its own page; beside a document, an
    /// answer or the atlas, in the inspector.
    func showPaper(_ id: String) {
        switch route {
        case .desk, .papers:
            papers.last = id
            go(.papers(id))
        case .file, .atlas, .ask:
            show(.paper(id), push: true)
        }
    }

    /// The paper chosen in the list. It takes the place of the one before,
    /// so that Back leaves the library instead of retracing the list.
    func choosePaper(_ id: String?) {
        guard route.isPapers, let id else { return }
        papers.last = id
        if route != .papers(id) { route = .papers(id) }
    }

    // MARK: - Reading

    /// Opens the PDF of a paper: the copy in the folder, or one downloaded
    /// now. When something else was opened meanwhile, it only says so.
    func openPDF(of p: JSON, file: String? = nil) async {
        let id = p["id"].str
        if let file, paths.contains(file) {
            open(file)
            return
        }
        guard let engine, !fetching.contains(id) else { return }
        guard !p["pdf_url"].str.isEmpty else {
            openPage(of: p)
            return
        }
        fetching.insert(id)
        defer { fetching.remove(id) }
        let from = route
        do {
            await arrived(try await engine.post("/api/fs/fetch", ["corpus_id": .string(id)]), title: p["title"].str, from: from)
        } catch {
            if getInBrowser(error, title: p["title"].str, paper: id, from: from) { return }
            let page = URL(string: p["url"].str)
            toast(error.localizedDescription, .error, action: page.map { u in ("Open the page", { _ = NSWorkspace.shared.open(u) }) })
        }
    }

    /// Downloads a paper named by an address or a number.
    func fetchPaper(_ q: String) async {
        guard let engine else { return }
        toast("Fetching \(q)…")
        let from = route
        do {
            let r = try await engine.post("/api/fs/fetch", ["url": .string(q)])
            await arrived(r, title: Paths.basename(r["path"].str), from: from)
        } catch {
            if !getInBrowser(error, title: q, paper: nil, from: from) { fail(error) }
        }
    }

    /// A paper is in the folder now, as the engine says in `r`. It opens,
    /// unless something else was opened meanwhile.
    func arrived(_ r: JSON, title: String, from: Route) async {
        let path = r["path"].str
        await refreshFiles()
        if let id = r["corpus_id"].string { papers.got(id, file: path) }
        if route == from {
            open(path)
        } else {
            toast("“\(title)” is in the folder", action: ("Open", { [weak self] in self?.open(path) }))
        }
    }

    /// The page of a paper where it was published.
    func openPage(of p: JSON) {
        guard let u = URL(string: p["url"].str), !p["url"].str.isEmpty else {
            toast("No page is known for this paper", .error)
            return
        }
        NSWorkspace.shared.open(u)
    }

    // MARK: - Citing

    /// The document a paper would be cited in: the one being written, or
    /// the last one that was.
    var citable: String? {
        if case .file(let p) = route, ["tex", "bib"].contains(Paths.ext(p)) { return p }
        let all = paths
        return recent.first { Paths.ext($0) == "tex" && all.contains($0) }
    }

    func copy(_ text: String, saying message: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        toast(message)
    }

    func copyBibTeX(_ id: String) async {
        do {
            copy(try await papers.detail(id)["cite"]["bibtex"].str, saying: "BibTeX entry copied")
        } catch {
            fail(error)
        }
    }

    /// Cites a paper: its entry goes into the bibliography of the document,
    /// the command where the cursor is, and the lines a first citation
    /// needs into the source. Without a document, the entry is copied.
    func cite(_ id: String, in path: String? = nil) async {
        guard let engine else { return }
        guard let path = path ?? citable else {
            await copyBibTeX(id)
            return
        }
        if route != .file(path) { open(path) }
        guard let doc = await opened(path), let editor = doc.editor else {
            toast("\(Paths.basename(path)) could not be opened", .error)
            return
        }
        do {
            // The engine adds to the bibliography on disk, so what was
            // typed there has to be on disk first.
            await doc.buffer?.save()
            var text: String
            var r: JSON
            repeat {
                text = editor.text
                r = try await engine.post("/api/corpus/cite", ["id": .string(id), "path": .string(path), "text": .string(text)])
            } while text != editor.text
            let key = r["key"].str
            let bib = r["file"].string.map { Paths.basename($0) }
            await refreshFiles()
            if Paths.ext(path) == "bib" {
                await doc.buffer?.reread()
                let all = editor.text
                if let entry = all.range(of: "{\(key),") {
                    editor.goto(line: all[..<entry.lowerBound].split(separator: "\n", omittingEmptySubsequences: false).count)
                }
                toast(r["added"].isTrue ? "\(key) added" : "\(key) is there already")
                return
            }
            let lines = Citing.lines(r)
            for (file, more) in Dictionary(grouping: lines.filter { $0.file != path }, by: { $0.file }) {
                try await put(more, into: file)
            }
            let entry = r["added"].isTrue ? bib.map { "; its entry is in \($0)" } ?? "" : ""
            switch editor.cite(key, lines: lines.filter { $0.file == path }) {
            case .placed: toast("Cited as \(key)\(entry)")
            case .already: toast("\(key) is cited here already")
            case .nowhere: copy("\\cite{\(key)}", saying: "\\cite{\(key)} copied\(entry). Paste it where it belongs.")
            }
        } catch {
            fail(error)
        }
    }

    /// Cites a work that the bibliography of the document has already.
    func cite(key: String, in path: String) async {
        if route != .file(path) { open(path) }
        guard let doc = await opened(path), let editor = doc.editor else {
            toast("\(Paths.basename(path)) could not be opened", .error)
            return
        }
        switch editor.cite(key, lines: []) {
        case .placed: toast("Cited as \(key)")
        case .already: toast("\(key) is cited here already")
        case .nowhere: copy("\\cite{\(key)}", saying: "\\cite{\(key)} copied. Paste it where it belongs.")
        }
    }

    /// The document at `path`, once its editor is on screen.
    private func opened(_ path: String) async -> DocumentModel? {
        for _ in 0..<120 {
            if let d = document as? DocumentModel, d.path == path, d.editor?.ready == true { return d }
            try? await Task.sleep(nanoseconds: 50_000_000)
        }
        return nil
    }

    /// Puts lines into a file that is not open.
    private func put(_ lines: [Citing.Line], into file: String) async throws {
        guard let engine else { return }
        let (data, version) = try await engine.read(file)
        let text = Citing.put(lines, into: String(decoding: data, as: UTF8.self))
        _ = try await engine.write(file, Data(text.utf8), base: version)
    }
}
