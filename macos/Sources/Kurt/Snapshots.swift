import AppKit
import KurtKit
import PDFKit
import SwiftUI
import WebKit

/// Pictures of the application for CI: with `KURT_SNAPSHOT_DIR` set, the
/// first window walks through the main screens, saves a picture of each
/// into that folder, writes `done` and quits. Not used otherwise.
@MainActor
enum Snapshots {
    private static var started = false

    static func runIfAsked(_ w: Workspace) {
        guard !started, let dir = ProcessInfo.processInfo.environment["KURT_SNAPSHOT_DIR"], !dir.isEmpty else { return }
        started = true
        Exceptions.watch()
        Hitches.watch()
        let out = URL(fileURLWithPath: dir, isDirectory: true)
        Task { await run(w, out) }
    }

    private static func pause(_ seconds: Double) async {
        try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
    }

    /// Waits until something is so, but no longer than that. Whether it is.
    private static func wait(_ seconds: Double, until done: () -> Bool) async -> Bool {
        for _ in 0..<Int(seconds * 10) where !done() { await pause(0.1) }
        return done()
    }

    /// A line for the log of the run.
    private static func say(_ line: String) {
        FileHandle.standardError.write(Data("snapshots: \(line)\n".utf8))
    }

    /// What became of the last key, told when something is wrong.
    private static var lastKey = ""
    /// How many keys were sent, and how many the menu bar saw go by.
    private static var keysSent = 0
    private static var keysSeen = 0

    /// The run fails when one of these is wrong.
    private static func check(_ what: String, _ right: Bool) {
        say("\(right ? "right" : "wrong"): \(what)")
        if !right, !lastKey.isEmpty { say("the last key: \(lastKey)") }
    }

    /// The same for a text. The log says where it goes wrong.
    private static func check(_ what: String, _ text: String, is expected: String) {
        guard text != expected else { return check(what, true) }
        let same = zip(text.utf16, expected.utf16).prefix { $0 == $1 }.count
        check("\(what) (\(text.utf16.count) characters instead of \(expected.utf16.count), the first \(same) alike)", false)
    }

    /// The menus know the document that is open. Some of them are filled only
    /// when they are about to be shown.
    private static func menus() async {
        let all = NSApp.mainMenu?.items.compactMap(\.submenu) ?? []
        let before = all.map(\.items.count)
        for menu in all { menu.delegate?.menuNeedsUpdate?(menu) }
        await pause(0.3)
        var keys: [String: [String]] = [:]
        for (menu, count) in zip(all, before) {
            menu.update()
            let items = menu.items.map { item -> String in
                if item.isSeparatorItem { return "|" }
                let signs: [(NSEvent.ModifierFlags, String)] = [(.control, "⌃"), (.option, "⌥"), (.shift, "⇧"), (.command, "⌘")]
                let key = item.keyEquivalent.isEmpty ? "" : signs.map { item.keyEquivalentModifierMask.contains($0.0) ? $0.1 : "" }.joined() + item.keyEquivalent.replacingOccurrences(of: "\r", with: "↵")
                if !key.isEmpty { keys[key, default: []].append(item.title) }
                return item.title + (key.isEmpty ? "" : " " + key) + (item.isEnabled ? "" : " (off)")
            }
            say("the menu \(menu.title), of \(count) items before it was asked for: \(items.joined(separator: ", "))")
        }
        for (key, titles) in keys where titles.count > 1 { say("\(key) stands for \(titles.joined(separator: " and "))") }
        func isOn(_ title: String, in menu: String) -> Bool {
            all.first { $0.title == menu }?.items.first { $0.title == title }?.isEnabled == true
        }
        check("the Document menu has the commands of the document", isOn("Show the paper at a glance", in: "Document"))
        check("the document can be saved from the menu", isOn("Save", in: "File"))
        check("and searched", isOn("Find…", in: "Edit"))
        check("and be set larger", isOn("Zoom In", in: "View"))
    }

    /// The item of the menus that stands for a key, as it is at the moment.
    private static func item(for key: String, _ modifiers: NSEvent.ModifierFlags) -> String {
        for menu in NSApp.mainMenu?.items.compactMap(\.submenu) ?? [] {
            for item in menu.items where item.keyEquivalent == key && item.keyEquivalentModifierMask == modifiers {
                return "\(menu.title) › \(item.title)\(item.isEnabled ? "" : " (off)")"
            }
        }
        return "no item"
    }

    /// A key, as the keyboard sends it.
    private static func press(_ key: String, _ modifiers: NSEvent.ModifierFlags = .command) async {
        let codes: [String: UInt16] = [
            "s": 1, "f": 3, "g": 5, "=": 24, "+": 24, "-": 27, "0": 29, "]": 30, "[": 33, "i": 34, "\r": 36, "l": 37, "\u{1B}": 53,
        ]
        guard let window = NSApp.keyWindow else { return check("a window for the keys", false) }
        let before = item(for: key, modifiers)
        let keys = window.firstResponder.map { "\(Swift.type(of: $0))" } ?? "nothing"
        let count = MenuBar.keys
        for kind in [NSEvent.EventType.keyDown, .keyUp] {
            let event = NSEvent.keyEvent(
                with: kind, location: .zero, modifierFlags: modifiers, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, characters: key, charactersIgnoringModifiers: key, isARepeat: false, keyCode: codes[key] ?? 0)
            if let event { NSApp.postEvent(event, atStart: false) }
        }
        await pause(0.35)
        let saw = MenuBar.keys > count
        keysSent += 1
        keysSeen += saw ? 1 : 0
        lastKey = "\(key.debugDescription) while \(keys) had the keys, \(saw ? "seen" : "not seen") by the menu bar; in the menus \(before), then \(item(for: key, modifiers))"
    }

    /// What the menus make of a key when they are not filled again as it
    /// comes, after what it stands for has changed. Only said, not checked.
    private static func alone(_ key: String, _ modifiers: NSEvent.ModifierFlags = .command, for what: String, _ done: () -> Bool) async {
        MenuBar.kept = false
        await press(key, modifiers)
        MenuBar.kept = true
        say("the menus by themselves: \(what): \(done()); \(lastKey)")
        guard !done(), let menu = NSApp.mainMenu else { return }
        for sub in menu.items.compactMap(\.submenu) { sub.delegate?.menuNeedsUpdate?(sub) }
        await pause(0.2)
        MenuBar.kept = false
        await press(key, modifiers)
        MenuBar.kept = true
        say("and once they were asked for: \(done()); \(lastKey)")
    }

    /// Writes into the field that has the cursor, over what is there.
    private static func fill(_ text: String) async {
        guard let field = NSApp.keyWindow?.firstResponder as? NSTextView, field.isFieldEditor else {
            return check("a field to write \(text) into, instead of \(String(describing: NSApp.keyWindow?.firstResponder.map { Swift.type(of: $0) }))", false)
        }
        field.insertText(text, replacementRange: NSRange(location: 0, length: (field.string as NSString).length))
        await pause(0.7)
    }

    /// The keys of the menus, with a source open.
    private static func keys(_ w: Workspace, _ out: URL) async {
        guard let tex = w.document as? TexModel, let editor = tex.editor, let view = editor.textView else { return check("a source for the keys", false) }
        w.inspectorShown = false
        editor.place(at: (editor.text as NSString).range(of: "\\begin{construction}").location)
        _ = await wait(10, until: { tex.analysis != nil })
        await pause(0.5)
        await press("\r")
        check("⌘↵ does what the document is there for", w.inspectorShown || tex.compiling)
        // The inspector does not go while it is still coming.
        await pause(1)
        await press("i", [.command, .option])
        check("⌥⌘I puts the inspector away", await wait(1, until: { !w.inspectorShown }))
        await pause(0.4)
        await alone("i", [.command, .option], for: "⌥⌘I shows the inspector") { w.inspectorShown }
        w.inspectorShown = true
        await pause(0.4)
        await alone("i", [.command, .option], for: "⌥⌘I puts it away") { !w.inspectorShown }
        w.inspectorShown = false
        await pause(0.4)

        view.insertText("% Typed.\n", replacementRange: NSRange(location: 0, length: 0))
        NSApp.endUndoStep()
        await press("s")
        check("⌘S saves at once", (try? String(contentsOf: w.url(tex.path), encoding: .utf8)) == editor.text)
        view.undoManager?.undo()
        await tex.buffer?.save()

        // Larger and smaller, with the cursor where it was.
        func look() async -> (size: CGFloat, line: CGFloat, page: Double) {
            (view.font?.pointSize ?? 0, view.top(of: editor.location) - view.visibleRect.minY, await measure("innerWidth", in: tex.preview.webView))
        }
        let usual = await look()
        await press("=")
        await press("+", [.command, .shift])
        await pause(0.4)
        let large = await look()
        say("the source in \(usual.size) and \(large.size) points, its line at \(usual.line) and \(large.line), the page \(usual.page) and \(large.page) wide")
        check("⌘+ sets the source and the page larger", large.size > usual.size + 2 && large.page < usual.page - 40)
        check("the line with the cursor stays", abs(large.line - usual.line) < 2)
        shoot("02c-larger", out)
        await press("0")
        await press("-")
        let small = await look()
        await press("0")
        await pause(0.4)
        let again = await look()
        check("⌘− sets them smaller, and ⌘0 as before", small.size < usual.size && again.size == usual.size && again.page == usual.page)

        // Searching the source. The text finder looks as one types; what a
        // program writes into its field is looked for once Return is pressed.
        await press("f")
        check("⌘F shows the field to search the source", view.enclosingScrollView?.isFindBarVisible == true)
        await fill("commitment scheme")
        shoot("02b-find-in-source", out)
        await press("\r", [])
        let returned = view.selectedRange()
        await press("g")
        let stepped = view.selectedRange()
        await press("\u{1B}", [])
        check("Esc puts the field away", view.enclosingScrollView?.isFindBarVisible == false)
        let first = view.selectedRange()
        await press("g")
        let second = view.selectedRange()
        let looked = NSPasteboard(name: .find).string(forType: .string) ?? ""
        say("looked for “\(looked)”: Return selected \(returned), ⌘G \(stepped), Esc left \(first), and ⌘G then \(second)")
        // While the field is there, the text finder may show the place it
        // is at without selecting it; it is selected when the field goes.
        func apart(_ a: NSRange, _ b: NSRange) -> Bool {
            let text = editor.text as NSString
            return a != b && [a, b].allSatisfy { NSMaxRange($0) <= text.length && text.substring(with: $0).lowercased() == "commitment scheme" }
        }
        check("⌘G goes from place to place", (apart(returned, stepped) || apart(first, second)) && w.route != .atlas)

        let here = w.route
        await press("l")
        check("⌘L shows the library", w.route.isPapers)
        await press("[")
        check("⌘[ goes back", w.route == here)
        await press("]")
        check("⌘] goes forward again", w.route.isPapers)
        await press("[")
        await alone("]", for: "⌘] goes forward") { w.route.isPapers }
        if w.route.isPapers { await alone("[", for: "⌘[ goes back") { w.route == here } }
        w.route = here
        check("a source is open again", await wait(10, until: { (w.document as? TexModel)?.analysis != nil }))
        await pause(1)
        say("the menu bar saw \(keysSeen) of the \(keysSent) keys sent; the window knows itself: \(w.window === NSApp.keyWindow)")
    }

    /// Searching a PDF, and looking at it more closely.
    private static func finding(_ pdf: PdfModel, _ w: Workspace, _ out: URL) async {
        let view = pdf.view
        w.inspectorShown = false
        await pause(0.5)
        view.scroll(toPage: 1)
        await press("f")
        await fill("identification")
        say("identification: \(view.search.standing), in “\(view.page(2)?.string?.components(separatedBy: "Schnorr iden").last?.prefix(24) ?? "")”")
        check("a word that a line divides is found", view.search.count == 1 && view.search.current == 0 && view.place?.page == 2)
        await press("f")
        await fill("pseudorandom generator")
        shoot("04e-find-in-pdf", out)
        let first = view.search.current ?? -1
        say("pseudorandom generator: \(view.search.standing)")
        check("so are words in two lines", view.search.count >= 8 && first >= 0)
        await press("g")
        check("⌘G goes to the next place, and not to the atlas", view.search.current == (first + 1) % max(1, view.search.count) && w.route != .atlas)
        await press("\u{1B}", [])
        say("the search is \(view.search.shown ? "still there" : "gone"), at \(view.search.standing); selected: “\(view.selectedText.prefix(40))”; the window shows \(w.route)")
        check("Esc puts the search away and selects what it found", !view.search.shown && view.selectedText.lowercased().hasPrefix("pseudorandom gen"))
        let (scale, place) = (view.scaleFactor, view.place)
        await press("=")
        let (larger, there) = (view.scaleFactor, view.place)
        check("⌘+ makes a PDF larger, around what is read", larger > scale * 1.05 && same(place, there))
        await press("0")
        check("⌘0 fits it into its view", abs(view.scaleFactor - scale) < 0.001 && view.autoScales)
    }

    /// A walk through the application without a plan, the same in every run.
    /// Nothing may break on it, and what is typed on the way gets to the disk.
    private static func wander(_ w: Workspace, steps: Int) async {
        var seed: UInt64 = 0x4B75_7274
        func random(_ below: Int) -> Int {
            seed ^= seed << 13
            seed ^= seed >> 7
            seed ^= seed << 17
            return Int(seed % UInt64(max(1, below)))
        }
        func pick<T>(_ list: [T]) -> T? { list.isEmpty ? nil : list[random(list.count)] }
        let files = w.files.filter { !$0.dir && Paths.kind($0.path) != .other }.map(\.path)
        // What asks, fetches or writes elsewhere is left alone.
        let apart = ["Explain", "Open the PDF", "Compile", "Check with", "Cite in"]
        var way: [String] = []
        for _ in 0..<steps {
            let doc = w.document as? DocumentModel
            switch random(21) {
            case 0...3:
                if let file = pick(files) { way.append(Paths.basename(file)); w.open(file) }
            case 4: way.append("back"); w.goBack()
            case 5: way.append("forward"); w.goForward()
            case 6: way.append("inspector"); w.inspectorShown.toggle()
            case 7:
                way.append("papers")
                w.showPapers(narrowed: PaperFilter(text: pick(["", "zero knowledge", "lattice", "0x"]) ?? ""))
            case 8:
                if let hit = pick(w.papers.hits) { way.append(hit.id); w.choosePaper(hit.id) }
            case 9:
                if let q = pick(["Does OWF imply PKE?", "Is P = NP?", "What if P = NP?", "What is known about lattices?"]) { way.append("ask"); w.ask(q) }
            case 10: way.append("atlas"); w.showAtlas(focus: pick(["owf", "pke", "lwe", ""]).flatMap { $0.isEmpty ? nil : $0 })
            case 11:
                way.append("palette")
                w.openPalette(pick(["", "one-way", "cite lattice", "new ", "2024/"]) ?? "")
                await pause(0.4)
                w.paletteShown = false
            case 12...14:
                guard let view = doc?.editor?.textView, let text = pick(["a", "\\", "{", "}", "$", "\n", "%", "\\begin{", "證明"]) else { continue }
                way.append("type")
                let all = view.string as NSString
                let at = all.length == 0 ? 0 : all.rangeOfComposedCharacterSequence(at: random(all.length)).location
                view.insertText(text, replacementRange: NSRange(location: at, length: 0))
                if random(3) == 0 { view.undoManager?.undo() }
            case 15:
                if let item = pick(w.outline) { way.append("outline"); item.run() }
            case 16:
                if let c = pick((w.document?.commands ?? []).filter { c in !apart.contains { c.label.hasPrefix($0) } }) { way.append(c.label); c.run() }
            case 17:
                guard let search = (doc as? PdfModel)?.view.search else { continue }
                way.append("find")
                search.open()
                search.words = pick(["game", "the", "zero knowledge", "x", ""]) ?? ""
                await pause(Double(random(3)) / 10)
                search.step(random(2) == 0 ? 1 : -1)
                if random(2) == 0 { search.close() }
            case 18:
                guard let editor = doc?.editor, editor.ready else { continue }
                way.append("find in the source")
                editor.find(replacing: random(3) == 0)
            case 19:
                way.append("zoom")
                w.document?.zoom(pick([Zoom.larger, .larger, .smaller, .usual]) ?? .usual)
            default:
                way.append("scroll")
                scroll(to: CGFloat(random(11)) / 10, inspector: random(3) == 0)
            }
            await pause(Double(random(40)) / 100)
        }
        TextSize.change(.usual)
        say("walked: \(way.joined(separator: ", "))")
        await pause(2)
        for file in files where [.tex, .hop, .anb, .text, .formal].contains(Paths.kind(file)) {
            w.open(file)
            _ = await wait(6, until: { (w.document as? DocumentModel)?.path == file && (w.document as? DocumentModel)?.editor?.ready == true })
            await pause(0.5)
            guard let text = (w.document as? DocumentModel)?.editor?.text else { check("\(file) opens after the walk", false); continue }
            check("\(file) is on disk as it was typed", (try? String(contentsOf: w.url(file), encoding: .utf8)) ?? "", is: text)
        }
    }

    /// The library: with the papers of the site when it answers, else with
    /// those of the knowledge base. The log says which.
    private static func library(_ w: Workspace, _ out: URL) async {
        for _ in 0..<60 {
            if w.papers.fromSite > 0 || w.papers.problem != nil { break }
            await pause(0.5)
        }
        say("\(w.papers.count) papers, \(w.papers.fromSite) from \(w.papers.site); \(w.papers.standing); \(w.papers.problem ?? "no problem")")
        w.showPapers()
        await pause(3)
        shoot("20-papers", out)
        for (name, filter) in [
            ("21-paper-broken", PaperFilter(show: "broken")),
            ("22-paper-discussed", PaperFilter(order: .active)),
            ("23-paper-search", PaperFilter(text: "folding schemes")),
        ] {
            w.papers.narrow { $0 = filter }
            await pause(1.5)
            guard let hit = w.papers.hits.first else {
                say("\(name): no paper")
                continue
            }
            say("\(name): \(w.papers.total) papers, first \(hit.id)")
            w.choosePaper(hit.id)
            await pause(2)
            shoot(name, out)
            if filter.order == .active { await discussion(w, out) }
        }
        w.papers.narrow { $0 = PaperFilter() }
        w.home()
        await pause(2)
        shoot("24-desk-papers", out)
    }

    /// What people say of the paper that was talked about last, as the site
    /// has it now.
    private static func discussion(_ w: Workspace, _ out: URL) async {
        guard let engine = w.engine, let id = w.papers.hits.first?.id else { return }
        do {
            let r = try await engine.get("/api/corpus/comments", ["id": id])
            say("discussion of \(id): \(r["comments"].array.count) comments, read \(r["read_at"].str); \(r["error"].string ?? "no problem")")
        } catch {
            say("discussion of \(id): \(error.localizedDescription)")
        }
        await pause(2)
        scroll(to: 1)
        await pause(1)
        shoot("22b-paper-discussion", out)
    }

    /// Bringing a paper of the library into the folder, and reading it. It
    /// comes from arXiv: ePrint gives its papers to people only.
    private static func reading(_ w: Workspace, _ out: URL) async {
        guard let engine = w.engine else { return }
        var found: JSON?
        for offset in [0, 500, 1000] where found == nil {
            let r = try? await engine.get("/api/corpus/search", ["sort": "newest", "limit": "500", "offset": String(offset)])
            found = r?["hits"].array.map { $0["paper"] }.first { $0["pdf_url"].str.contains("//arxiv.org/") }
        }
        guard let paper = found else { return say("no paper to download") }
        await w.openPDF(of: paper)
        // A message is gone after some seconds.
        let message = w.toasts.last?.message ?? "no message"
        for _ in 0..<80 {
            if (w.document as? PdfModel)?.analysis != nil { break }
            await pause(0.5)
        }
        guard let pdf = w.document as? PdfModel, let a = pdf.analysis else {
            return say("\(paper["id"].str) was not read: \(message)")
        }
        say("\(paper["id"].str): \(pdf.path), \(a["elements"].array.count) statements")
        w.document?.commands.first { $0.label.hasPrefix("Show the paper") }?.run()
        await pause(2)
        shoot("27-paper-read", out)
        w.inspectorShown = false
    }

    /// A paper that its site gives only to a person: the window for it, with
    /// a page of the smoke run in the place of such a site.
    private static func browsing(_ w: Workspace, _ out: URL) async {
        guard let site = ProcessInfo.processInfo.environment["KURT_SNAPSHOT_SITE"], !site.isEmpty else {
            return say("no page to get a paper from")
        }
        await w.fetchPaper(site + "/check.html")
        await pause(4)
        shoot("28-paper-in-browser", out)
        func web(_ v: NSView) -> WKWebView? {
            if let page = v as? WKWebView { return page }
            for s in v.subviews { if let page = web(s) { return page } }
            return nil
        }
        var page: WKWebView?
        for window in NSApp.windows where window.isSheet && page == nil {
            if let content = window.contentView { page = web(content) }
        }
        guard w.errand != nil, let page else {
            return say("the window for the paper did not open: \(w.toasts.last?.message ?? "no message")")
        }
        page.evaluateJavaScript("document.querySelector('a').click()", completionHandler: nil)
        for _ in 0..<60 {
            if w.errand == nil, case .file = w.route { break }
            await pause(0.25)
        }
        say("got in the browser window: \(w.route), \(w.toasts.last?.message ?? "no message")")
        await pause(3)
        shoot("28b-paper-got", out)
    }

    private static func measure(_ script: String, in page: WKWebView) async -> Double {
        await withCheckedContinuation { done in
            page.evaluateJavaScript(script) { value, _ in done.resume(returning: (value as? Double) ?? .nan) }
        }
    }

    /// The inspector goes and comes back, and the lines break anew: the line
    /// with the cursor stays where it is, and so does its place in the page.
    private static func steady(_ w: Workspace) async {
        guard let tex = w.document as? TexModel, let editor = tex.editor, let view = editor.textView else {
            return check("a document to look at", false)
        }
        let at = (editor.text as NSString).range(of: "\\begin{construction}").location
        editor.place(at: at)
        await pause(1.5)
        let line = editor.line
        func places() async -> (CGFloat, Double, CGFloat) {
            let page = await measure("[...document.querySelectorAll('#paper > *')].filter((b) => +b.dataset.l <= \(line)).pop().getBoundingClientRect().top", in: tex.preview.webView)
            return (view.top(of: at) - view.visibleRect.minY, page, view.frame.width)
        }
        let before = await places()
        for (shown, what) in [(false, "goes"), (true, "comes back")] {
            w.inspectorShown = shown
            await pause(1)
            let now = await places()
            say("the inspector \(what): the line at \(now.0) and \(now.1), before \(before.0) and \(before.1), in \(now.2) points")
            check("the line with the cursor stays when the inspector \(what)", abs(now.0 - before.0) < 2)
            check("and so does its place in the page", abs(now.1 - before.1) < 3)
        }
    }

    /// Finding a paper from a document, and citing it where the cursor is.
    private static func citing(_ w: Workspace, _ out: URL) async {
        guard let tex = w.document as? TexModel, let editor = tex.editor else { return say("no document to cite in") }
        let at = (editor.text as NSString).range(of: "\\end{proof}")
        editor.place(at: at.location == NSNotFound ? (editor.text as NSString).length / 2 : max(0, at.location - 1))
        w.openPalette("cite commitment")
        await pause(3)
        shoot("25-cite-palette", out)
        w.paletteShown = false
        await pause(1)
        guard let engine = w.engine,
              let r = try? await engine.get("/api/corpus/search", ["q": "commitment", "limit": "1"]),
              let id = r["hits"][0]["paper"]["id"].string else { return say("no paper to cite") }
        let before = editor.text
        await w.cite(id)
        await pause(2.5)
        shoot("26-cited", out)
        let cited = editor.text
        editor.textView?.undoManager?.undo()
        check("a citation is undone in one step", editor.text, is: before)
        editor.textView?.undoManager?.redo()
        check("and comes back in one", editor.text, is: cited)
    }

    /// A document that another program changes while it is being typed in.
    private static func together(_ w: Workspace, _ out: URL) async {
        guard let tex = w.document as? TexModel, let editor = tex.editor, let view = editor.textView else {
            return check("a document to type in", false)
        }
        let file = w.url(tex.path)
        func disk() -> String { (try? String(contentsOf: file, encoding: .utf8)) ?? "" }
        func write(_ text: String) { try? Data(text.utf8).write(to: file) }
        // As typing does, with an event of its own.
        func insert(_ text: String, at place: Int) async {
            view.insertText(text, replacementRange: NSRange(location: place, length: 0))
            NSApp.endUndoStep()
            await pause(0.1)
        }
        await tex.buffer?.save()
        let before = editor.text
        let line = "% Written elsewhere.\n"
        await insert("% Typed here.\n", at: (before as NSString).length)
        let typed = editor.text
        let cursor = editor.location
        write(line + before)
        await pause(2)
        check("what was typed and what was written elsewhere are both kept", editor.text == line + typed && disk() == editor.text)
        check("the cursor is still behind what was typed", editor.location == cursor + (line as NSString).length)
        await insert("% Typed after it.\n", at: (editor.text as NSString).length)
        view.undoManager?.undo()
        check("what was typed last is undone by itself", editor.text, is: line + typed)
        view.undoManager?.undo()
        check("then the change from elsewhere", editor.text, is: typed)
        view.undoManager?.undo()
        check("then what was typed before it", editor.text, is: before)
        await tex.buffer?.save()

        await insert("% Mine. ", at: 0)
        write("% Theirs. " + before)
        await pause(2)
        shoot("26b-changed-twice", out)
        let question = w.toasts.last { $0.stays }
        check("a question about the line that both changed", question != nil && disk().hasPrefix("% Theirs. "))
        question?.choices.first?.run()
        await pause(1)
        check("what was typed counts then", editor.text == "% Mine. " + before && disk() == editor.text && !w.toasts.contains { $0.stays })

        await insert("% Last. ", at: 0)
        w.open("kurt-example/paper.pdf")
        await pause(1)
        check("what was typed last is saved when another file is opened", disk() == "% Last. % Mine. " + before)
        write(before)
    }

    /// The inspector goes and comes back, and the pages of a PDF get wider and
    /// narrower: what is read stays where it is.
    private static func still(_ pdf: PdfModel, _ w: Workspace) async {
        guard let place = pdf.view.place else { return check("a place in the PDF", false) }
        for (shown, what) in [(false, "goes"), (true, "comes back")] {
            let width = pdf.view.frame.width
            w.inspectorShown = shown
            var way: [Int] = []
            for _ in 0..<20 {
                await pause(0.05)
                way.append(Int(pdf.view.way(to: place) ?? 9999))
            }
            say("the inspector \(what), from \(width) to \(pdf.view.frame.width) points; what was read at \(place) is off by \(way)")
            check("what is read in a PDF stays when the inspector \(what)", abs(way.last ?? 9999) < 3)
        }
    }

    /// Claude explains the proof of the example, with a program in its place:
    /// what Kurt asks before, the work, and the explanation with the paper
    /// beside it.
    private static func explaining(_ w: Workspace, _ out: URL) async {
        guard ProcessInfo.processInfo.environment["ANTHROPIC_BASE_URL"] != nil else { return say("nobody to explain a paper") }
        let paper = "kurt-example/paper.pdf"
        w.open(paper)
        guard await wait(15, until: { (w.document as? PdfModel)?.analysis != nil }) else { return check("a paper to explain", false) }
        w.openPalette("explain")
        await pause(1.5)
        w.document?.commands.first { $0.label.hasPrefix("Explain") }?.run()
        await pause(3)
        shoot("30-explain-sheet", out)
        check("Kurt asks before anything is sent", w.request != nil && Explanations.shared.running.isEmpty)
        w.request = nil
        await pause(0.7)
        do {
            try await Explanations.shared.begin(paper, Explanation.Wish(audience: .graduate, language: "English", focus: "", most: nil), in: w)
        } catch {
            return check("Claude begins: \(error.localizedDescription)", false)
        }
        await pause(4)
        shoot("31-explaining", out, screen: true)
        check("the explanation is done", await wait(45, until: { Explanations.shared.running.isEmpty }))
        await pause(1.5)
        shoot("32-explained", out)
        guard let told = w.toasts.last, let open = told.choices.first else { return check("the explanation can be opened", false) }
        say("explained: \(told.message)")
        w.withdraw(told.id)
        open.run()
        guard await wait(15, until: { (w.document as? TexModel)?.analysis != nil }), let tex = w.document as? TexModel else {
            return check("the explanation opens", false)
        }
        await pause(3)
        shoot("33-explanation", out)

        // A link leads to the statement in the paper beside it.
        let page = tex.preview.webView
        _ = await measure("[...document.querySelectorAll('a.file')].find((a) => a.textContent.includes('Theorem 3.2')).click(), 1", in: page)
        await pause(1)
        shoot("34-link-to-the-paper", out)
        await pause(2)
        guard let beside = tex.beside else { return check("the paper is beside its explanation", false) }
        check("a link shows the statement in the paper", seen("Theorem 3.2. Assuming", in: beside.view))

        // Whoever comes back finds both where they were.
        _ = await measure("window.scrollTo(0, 1100), 1", in: page)
        beside.view.turn(to: KurtPDFView.Place(page: 2, part: 0.7, down: 0.4))
        await pause(1)
        let left = await passage(in: page)
        let read = beside.view.place
        w.open("kurt-example/hiding.hop")
        await pause(2)
        w.goBack()
        guard await wait(10, until: { (w.document as? TexModel)?.beside != nil }), let again = w.document as? TexModel else {
            return check("the paper is beside its explanation again", false)
        }
        await pause(3)
        let found = await passage(in: again.preview.webView)
        say("left at \(left) and \(String(describing: read)), found at \(found) and \(String(describing: again.beside?.view.place))")
        check("a page is where it was left", left[0] == found[0] && abs(left[1] - found[1]) < 3)
        check("and so is the paper beside it", same(again.beside?.view.place, read))
        shoot("35-back", out)
        w.open(paper)
        await pause(3)
        guard let pdf = w.document as? PdfModel else { return check("the paper by itself", false) }
        check("a paper is open where it was read last", same(pdf.view.place, read))
        await still(pdf, w)
        w.inspectorShown = false
    }

    /// What is read in the typeset page: the line of its passage, and how far
    /// down the window that starts. Then the measures of the page: how high
    /// the passage is, the window's width and height, how far the page is
    /// scrolled, and its height.
    private static func passage(in page: WKWebView) async -> [Double] {
        var all: [Double] = []
        for what in ["+b.dataset.l", "r.top", "r.height", "innerWidth", "innerHeight", "scrollY", "document.documentElement.scrollHeight"] {
            all.append(await measure(
                """
                (() => {
                  const b = [...document.querySelectorAll("#paper > *")].findLast((k) => k.getBoundingClientRect().top <= innerHeight * 0.4);
                  const r = b.getBoundingClientRect();
                  return \(what);
                })()
                """, in: page))
        }
        return all
    }

    private static func same(_ a: KurtPDFView.Place?, _ b: KurtPDFView.Place?) -> Bool {
        guard let a, let b else { return false }
        return a.page == b.page && abs(a.part - b.part) < 0.005
    }

    /// Whether a text of a PDF is on screen.
    private static func seen(_ text: String, in view: KurtPDFView) -> Bool {
        (view.document?.findString(text, withOptions: []) ?? []).contains { hit in
            hit.pages.contains { view.bounds.contains(view.convert(hit.bounds(for: $0), from: $0)) }
        }
    }

    /// The links in a PDF, as LaTeX writes them: to a page of another PDF, to
    /// a file and to an address.
    private static func links(_ w: Workspace, _ out: URL) async {
        guard let file = ProcessInfo.processInfo.environment["KURT_SNAPSHOT_LINKS"] else { return say("no PDF with links") }
        let path = "kurt-example/links.pdf"
        try? FileManager.default.copyItem(at: URL(fileURLWithPath: file), to: w.url(path))
        await w.refreshFiles()
        for (link, target) in [(0, "kurt-example/paper.pdf"), (1, "kurt-example/paper.tex")] {
            w.open(path)
            _ = await wait(8, until: { (w.document as? PdfModel)?.analysis != nil })
            await pause(1)
            guard let pdf = w.document as? PdfModel, let page = pdf.view.page(1), page.annotations.count > link else {
                return check("a PDF with links", false)
            }
            let a = page.annotations[link]
            let address = (a.action as? PDFActionURL)?.url ?? (a.action as? PDFActionRemoteGoTo)?.url
            say("link \(link): \(a.type ?? "no type"), \(a.action.map { "\(Swift.type(of: $0))" } ?? "no action"), \(address?.absoluteString ?? "no address"), on “\(page.selection(for: a.bounds)?.string ?? "")”")
            click(pdf.view, at: pdf.view.convert(NSPoint(x: a.bounds.midX, y: a.bounds.midY), from: page))
            let there = await wait(5, until: { w.route == .file(target) })
            check("a link in a PDF leads to \(target)", there)
            await pause(1)
            if link == 0, let paper = w.document as? PdfModel {
                _ = await wait(8, until: { paper.analysis != nil })
                await pause(0.7)
                shoot("36-link-followed", out)
                check("and to the statement there", seen("Theorem 3.2. Assuming", in: paper.view))
            }
        }
    }

    /// A click, as the mouse makes it.
    private static func click(_ view: NSView, at point: NSPoint) {
        guard let window = view.window else { return }
        for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = NSEvent.mouseEvent(
                with: kind, location: view.convert(point, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: kind == .leftMouseDown ? 1 : 0)
            if let event { NSApp.postEvent(event, atStart: false) }
        }
    }

    /// A page of the settings, in a window of its own.
    private static func settings(_ name: String, _ page: some View, _ out: URL) async {
        let window = NSWindow(contentViewController: NSHostingController(rootView: page.frame(width: 560, height: 480)))
        window.title = "Claude"
        window.isReleasedWhenClosed = false
        window.makeKeyAndOrderFront(nil)
        await pause(2)
        shoot(name, out)
        window.close()
        await pause(0.5)
    }

    private static func run(_ w: Workspace, _ out: URL) async {
        try? FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        await pause(1)
        if let window = NSApp.windows.first(where: { $0.isVisible && $0.contentView != nil }) {
            window.setFrame(NSRect(x: 40, y: 40, width: 1440, height: 900), display: true)
            window.makeKeyAndOrderFront(nil)
        }
        NSApp.activate(ignoringOtherApps: true)
        await pause(2)
        shoot("01-desk", out)
        await library(w, out)

        await w.openExample()
        await pause(7)
        shoot("02-tex", out)
        await menus()
        await keys(w, out)
        w.document?.commands.first { $0.label.hasPrefix("Show the paper") }?.run()
        await pause(2)
        shoot("03-tex-overview", out)
        await steady(w)
        w.inspectorShown = false
        await citing(w, out)
        await together(w, out)

        w.open("kurt-example/paper.pdf")
        await pause(8)
        shoot("04-pdf", out)
        if let pdf = w.document as? PdfModel, let a = pdf.analysis,
           let bad = a["elements"].array.first(where: { Verdict.of(a, $0["id"].str).cls == .bad }) {
            pdf.locate(bad, in: a)
            pdf.showStatement(bad["id"].str)
            await pause(3)
            shoot("04b-pdf-statement", out)
            // The statement with the longest proof, and how it goes.
            let length = { (id: String) in a["reading"]["statements"][id]["steps"].array.count }
            if let long = a["elements"].array.max(by: { length($0["id"].str) < length($1["id"].str) }) {
                pdf.locate(long, in: a)
                pdf.showStatement(long["id"].str)
                await pause(3)
                shoot("04c-pdf-proof", out)
                scroll(to: 1, inspector: true)
                await pause(1)
                shoot("04d-pdf-proof-end", out)
            }
            await still(pdf, w)
            await finding(pdf, w, out)
        }
        w.inspectorShown = false

        w.open("kurt-example/hiding.hop")
        await pause(3)
        shoot("05-hop", out)
        scroll(to: 1)
        await pause(1)
        shoot("05b-hop-security", out)
        if let hop = w.document as? DocumentModel, let view = hop.editor?.textView {
            view.insertText("# Typed.\n", replacementRange: NSRange(location: 0, length: 0))
            await alone("s", for: "⌘S saves a source that was opened after a PDF") {
                (try? String(contentsOf: w.url(hop.path), encoding: .utf8)) == view.string
            }
            view.undoManager?.undo()
            await hop.buffer?.save()
        }

        w.open("kurt-example/handshake.anb")
        await pause(3)
        shoot("06-anb", out)

        w.showAtlas()
        await pause(5)
        shoot("07-atlas", out)
        if let map = w.document as? AtlasCanvas {
            let size = map.view.k
            await press("=")
            await pause(0.8)
            check("⌘+ makes the atlas larger", map.view.k > size * 1.2)
            await press("0")
            await pause(0.8)
            check("⌘0 fits it into the window", abs(map.view.k - size) < 0.01)
        } else {
            check("the menus know the atlas", false)
        }
        w.showAtlas(focus: "pke")
        await pause(4)
        shoot("08-atlas-focus", out)
        scroll(to: 0.45, inspector: true)
        await pause(1)
        shoot("08a-concept", out)

        // A link to a concept shows its page in the window in front, and
        // Kurt tells the system that it opens such links.
        let schemes = (Bundle.main.object(forInfoDictionaryKey: "CFBundleURLTypes") as? [[String: Any]] ?? [])
            .flatMap { $0["CFBundleURLSchemes"] as? [String] ?? [] }
        check("Kurt opens kurt:// links", schemes.contains("kurt"))
        if let engine = w.engine, let r = try? await engine.get("/api/kb/concept/owf"), let uid = r["card"]["concept"]["uid"].string,
           let link = URL(string: "kurt://concept/\(uid.lowercased())") {
            Launcher.shared.open(link)
            check("a link to a concept shows its page", await wait(3, until: { w.inspectorShown && w.inspector.last?.id == "concept:\(uid.lowercased())" }))
            await pause(2)
            scroll(to: 1, inspector: true)
            await pause(1)
            shoot("08a2-concept-id", out)
        } else {
            check("concepts have IDs", false)
        }

        w.home()
        w.hypotheses = ["holds(io)", "holds(owf)"]
        await pause(1)
        w.showAtlas()
        await pause(5)
        shoot("08b-atlas-assumed", out)
        w.hypotheses = []
        w.inspectorShown = false

        w.openPalette("one-way")
        await pause(3)
        shoot("08c-palette", out)
        w.paletteShown = false
        await pause(1)

        w.ask("Does iO plus one-way functions give public-key encryption?")
        await pause(4)
        shoot("09-answer", out)
        scroll(to: 1)
        await pause(1)
        shoot("09b-answer-evidence", out)
        for (name, question) in [
            ("09c-answer-no", "Does OWF imply PKE?"),
            ("09d-answer-open", "Is P = NP?"),
            ("09e-what-if", "What if P = NP?"),
            ("09f-worlds", "If one-way functions exist but key agreement does not, which world are we in?"),
            ("09g-list", "Which SNARKs are post-quantum?"),
            ("09h-what-if-apart", "What if one-way functions exist?"),
            ("09i-for-the-library", "How much faster are provers with GPUs?"),
            ("09j-what-breaks", "What breaks if LWE is easy?"),
        ] {
            w.ask(question)
            await pause(3)
            shoot(name, out)
        }
        await reading(w, out)
        w.inspectorShown = false
        await browsing(w, out)
        await explaining(w, out)
        await links(w, out)
        await settings("37-claude-settings", ClaudeSettings(), out)
        await settings("38-claude-access", Form { Section("Kurt has no access to Claude yet") { ClaudeAccessForm() } }.formStyle(.grouped), out)

        NSApp.appearance = NSAppearance(named: .darkAqua)
        w.open("kurt-example/paper.tex")
        await pause(6)
        shoot("10-tex-dark", out)
        w.home()
        await pause(3)
        shoot("11-desk-dark", out)
        await wander(w, steps: 160)

        w.open("kurt-example/paper.tex")
        await pause(3)
        standstill(w, out)
    }

    /// The end: a job of the main queue throws, and nothing is done in this
    /// queue any more. What was typed gets to the disk all the same, and so
    /// does what is typed as the application ends.
    private static func standstill(_ w: Workspace, _ out: URL) {
        guard let tex = w.document as? TexModel, let view = tex.editor?.textView else {
            return check("a document to type in at the end", false)
        }
        let file = w.url(tex.path)
        func insert(_ text: String) { view.insertText(text, replacementRange: NSRange(location: 0, length: 0)) }
        Heartbeat.stopped = {
            let saved = (try? String(contentsOf: file, encoding: .utf8)) ?? ""
            check("what was typed is saved when the main queue stands still", saved.hasPrefix("% Typed late.\n"))
            // `smoke.sh` looks for this line in the file.
            insert("% Typed last.\n")
            try? Data().write(to: out.appendingPathComponent("done"))
            NSApp.terminate(nil)
        }
        insert("% Typed late.\n")
        Task { @MainActor in NSException(name: NSExceptionName("KurtSmokeRun"), reason: "thrown to see what follows", userInfo: nil).raise() }
    }

    /// Scrolls what fills the window, or the inspector beside it: 0 is the
    /// top, 1 the end.
    private static func scroll(to part: CGFloat, inspector: Bool = false) {
        guard let content = NSApp.keyWindow?.contentView else { return }
        var found: NSScrollView?
        func size(_ s: NSScrollView) -> CGFloat { s.frame.width * s.frame.height }
        func look(_ v: NSView) {
            if let s = v as? NSScrollView, let d = s.documentView, d.frame.height > s.contentSize.height + 1 {
                let aside = s.convert(s.bounds, to: nil).minX > content.bounds.width * 0.6
                if aside == inspector, found.map({ size($0) < size(s) }) ?? true { found = s }
            }
            v.subviews.forEach(look)
        }
        look(content)
        guard let found, let d = found.documentView else { return }
        let rest = d.frame.height - found.contentSize.height
        found.contentView.scroll(to: NSPoint(x: 0, y: d.isFlipped ? rest * part : rest * (1 - part)))
        found.reflectScrolledClipView(found.contentView)
    }

    /// The window as the screen shows it, through `screencapture`, or the
    /// whole `screen`; failing that, as AppKit draws it (which leaves web and
    /// PDF views blank).
    private static func shoot(_ name: String, _ out: URL, screen: Bool = false) {
        guard let window = NSApp.keyWindow ?? NSApp.windows.first(where: { $0.isVisible }) else { return }
        say("busy until \(name): \(Hitches.told())")
        defer { Hitches.forget() }
        let file = out.appendingPathComponent("shot-\(name).png")
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        p.arguments = screen ? ["-x", file.path] : ["-x", "-o", "-l\(window.windowNumber)", file.path]
        try? p.run()
        p.waitUntilExit()
        if FileManager.default.fileExists(atPath: file.path) { return }
        guard let view = window.contentView, let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: file)
    }
}

/// How long the main thread works without a pause. For that long, nothing
/// that a person does is answered.
@MainActor
private enum Hitches {
    private static var since = CFAbsoluteTimeGetCurrent()
    private static var start = CFAbsoluteTimeGetCurrent()
    /// In milliseconds: when it began, and how long it was.
    private static var long: [(at: Int, took: Int)] = []

    static func watch() {
        let moments: CFRunLoopActivity = [.afterWaiting, .beforeWaiting]
        let observer = CFRunLoopObserverCreateWithHandler(nil, moments.rawValue, true, 0) { _, moment in
            MainActor.assumeIsolated { pass(waits: moment == .beforeWaiting) }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    private static func pass(waits: Bool) {
        let now = CFAbsoluteTimeGetCurrent()
        let length = Int((now - since) * 1000)
        if waits, length >= 60 { long.append((at: Int((since - start) * 1000), took: length)) }
        since = now
    }

    /// The five longest stretches since it was asked last.
    static func told() -> String {
        if long.isEmpty { return "never for long" }
        let most = long.sorted { $0.took > $1.took }.prefix(5).sorted { $0.at < $1.at }
        let list = most.map { "\($0.took) ms after \($0.at)" }.joined(separator: ", ")
        return long.count > most.count ? "\(list) and \(long.count - most.count) shorter" : list
    }

    static func forget() {
        long = []
        start = CFAbsoluteTimeGetCurrent()
        since = start
    }
}

/// Writes every exception of Objective-C into the log at the moment it is
/// thrown, with its stack. AppKit catches those that nobody else catches and
/// goes on, but Swift code that one went through never does: after it, the
/// main queue stands still, and nothing is saved any more.
private enum Exceptions {
    typealias Preprocessor = @convention(c) (AnyObject) -> AnyObject
    nonisolated(unsafe) static var before: Preprocessor?

    static func watch() {
        typealias Setter = @convention(c) (Preprocessor) -> Preprocessor?
        guard let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "objc_setExceptionPreprocessor") else { return }
        before = unsafeBitCast(symbol, to: Setter.self)({ object in
            let thrown = Exceptions.before?(object) ?? object
            var lines = ["snapshots: exception: \(thrown)"]
            if let e = thrown as? NSException { lines[0] = "snapshots: exception: \(e.name.rawValue): \(e.reason ?? "")" }
            lines += Thread.callStackSymbols.dropFirst().prefix(45).map { "    " + $0 }
            FileHandle.standardError.write(Data((lines.joined(separator: "\n") + "\n").utf8))
            return thrown
        })
    }
}
