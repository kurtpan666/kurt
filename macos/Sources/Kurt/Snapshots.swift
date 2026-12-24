import AppKit
import KurtKit
import SwiftUI

/// Pictures of the application for CI: with `KURT_SNAPSHOT_DIR` set, the
/// first window walks through the main screens, saves a picture of each
/// into that folder, writes `done` and quits. Not used otherwise.
@MainActor
enum Snapshots {
    private static var started = false

    static func runIfAsked(_ w: Workspace) {
        guard !started, let dir = ProcessInfo.processInfo.environment["KURT_SNAPSHOT_DIR"], !dir.isEmpty else { return }
        started = true
        let out = URL(fileURLWithPath: dir, isDirectory: true)
        Task { await run(w, out) }
    }

    private static func pause(_ seconds: Double) async {
        try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
    }

    /// A line for the log of the run.
    private static func say(_ line: String) {
        FileHandle.standardError.write(Data("snapshots: \(line)\n".utf8))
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
        }
        w.papers.narrow { $0 = PaperFilter() }
        w.home()
        await pause(2)
        shoot("24-desk-papers", out)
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
        await w.cite(id)
        await pause(2.5)
        shoot("26-cited", out)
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
        w.document?.commands.first { $0.label.hasPrefix("Show the paper") }?.run()
        await pause(2)
        shoot("03-tex-overview", out)
        w.inspectorShown = false
        await citing(w, out)

        w.open("kurt-example/paper.pdf")
        await pause(8)
        shoot("04-pdf", out)
        if let pdf = w.document as? PdfModel, let a = pdf.analysis,
           let bad = a["elements"].array.first(where: { Verdict.of(a, $0["id"].str).cls == .bad }) {
            pdf.gotoElement(bad["id"].str)
            pdf.showStatement(bad["id"].str)
            await pause(3)
            shoot("04b-pdf-statement", out)
        }
        w.inspectorShown = false

        w.open("kurt-example/hiding.hop")
        await pause(3)
        shoot("05-hop", out)

        w.open("kurt-example/handshake.anb")
        await pause(3)
        shoot("06-anb", out)

        w.showAtlas()
        await pause(5)
        shoot("07-atlas", out)
        w.showAtlas(focus: "pke")
        await pause(4)
        shoot("08-atlas-focus", out)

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

        NSApp.appearance = NSAppearance(named: .darkAqua)
        w.open("kurt-example/paper.tex")
        await pause(6)
        shoot("10-tex-dark", out)
        w.home()
        await pause(3)
        shoot("11-desk-dark", out)

        try? Data().write(to: out.appendingPathComponent("done"))
        await pause(0.5)
        NSApp.terminate(nil)
    }

    /// The window as the screen shows it, through `screencapture`; failing
    /// that, as AppKit draws it (which leaves web and PDF views blank).
    private static func shoot(_ name: String, _ out: URL) {
        guard let window = NSApp.keyWindow ?? NSApp.windows.first(where: { $0.isVisible }) else { return }
        let file = out.appendingPathComponent("shot-\(name).png")
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        p.arguments = ["-x", "-o", "-l\(window.windowNumber)", file.path]
        try? p.run()
        p.waitUntilExit()
        if FileManager.default.fileExists(atPath: file.path) { return }
        guard let view = window.contentView, let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: file)
    }
}
