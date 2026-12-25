import AppKit
import KurtKit
import SwiftUI

/// A text file in an editor: saved shortly after each change, and kept in
/// step with the disk, where other programs may write to it as well.
@MainActor
final class Buffer {
    let file: TextFile
    private let folder: URL
    private weak var workspace: Workspace?
    private var soon: Task<Void, Never>?
    private var poll: Timer?
    private var question: Toast.ID?
    private var closing: Task<Void, Never>?

    /// The buffers that are open or still have something to write. They are
    /// held here: what was typed outlives its window.
    private static var all: [Buffer] = []

    init(path: String, workspace: Workspace) {
        file = TextFile(path: path, engine: workspace.engine!)
        folder = workspace.folder
        self.workspace = workspace
    }

    private var name: String { Paths.basename(file.path) }

    func load() async throws -> String {
        // The same file may still be open, as just after it was renamed: what
        // was typed there is written first.
        for b in Self.all where b.file.path == file.path && b.folder == folder {
            if let closing = b.closing { await closing.value } else { await b.save() }
        }
        let text = try await file.load()
        file.onConverted = { [weak self] lacked in self?.converted(lacked) }
        Self.all.append(self)
        // Also while another program is in front, as an editor beside Kurt.
        poll = Timer.scheduledTimer(withTimeInterval: 2.5, repeats: true) { [weak self] _ in
            Task { @MainActor in
                if NSApp.occlusionState.contains(.visible) { await self?.refresh() }
            }
        }
        return text
    }

    /// An old paper says how it is encoded, which is wrong from now on.
    private func converted(_ lacked: String) {
        var message = "\(name) is UTF-8 now: its old encoding has no “\(lacked)”."
        if let r = file.text.range(of: #"\\(usepackage|RequirePackage)\[(?!utf8)[^\]]*\]\{inputenc\}"#, options: .regularExpression) {
            message += " Change \(file.text[r]) to utf8."
        }
        workspace?.toast(message)
    }

    func changed(_ text: String) {
        file.typed(text)
        soon?.cancel()
        soon = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 700_000_000)
            guard !Task.isCancelled else { return }
            await self?.save()
        }
    }

    /// Writes what was typed, and takes in what others wrote.
    func save(_ choice: TextFile.Choice? = nil) async {
        do {
            answered(try await file.save(choice))
        } catch {
            if closing == nil { workspace?.fail(error) }
        }
    }

    /// Reads the file again when another program, or the engine, changed it.
    func refresh() async {
        if let outcome = try? await file.refresh() { answered(outcome) }
    }

    /// Asks whose lines count when the same ones were changed here and
    /// elsewhere. Until that is answered, nothing is written.
    private func answered(_ outcome: TextFile.Outcome) {
        guard closing == nil, let workspace else { return }
        switch outcome {
        case .clash where question == nil:
            question = workspace.offer("\(name) was changed elsewhere, in the same lines as here.", [
                Toast.Choice(label: "Keep Mine") { [weak self] in self?.decide(.mine) },
                Toast.Choice(label: "Take the Other") { [weak self] in self?.decide(.theirs) },
            ])
        case .settled:
            if let question { workspace.withdraw(question) }
            question = nil
        default:
            break
        }
    }

    private func decide(_ choice: TextFile.Choice) {
        if let question { workspace?.withdraw(question) }
        question = nil
        Task { await save(choice) }
    }

    /// Lets the file go, once what was typed is on disk.
    func close() {
        guard closing == nil else { return }
        poll?.invalidate()
        soon?.cancel()
        // The editor is gone, and there is nobody to ask.
        file.onEdits = { _ in }
        file.busy = { false }
        let workspace = self.workspace
        if let question { workspace?.withdraw(question) }
        closing = Task {
            while true {
                do {
                    let outcome = try await file.save(.aside)
                    if case .aside(let other) = outcome {
                        workspace?.toast("\(name) was changed elsewhere, in the same lines as here. Your text is in \(Paths.basename(other)).", .error, action: ("Open", { [weak workspace] in
                            workspace?.open(other)
                        }))
                        await workspace?.refreshFiles()
                    }
                    break
                } catch {
                    if rescued(from: error) { break }
                }
            }
            Self.all.removeAll { $0 === self }
        }
    }

    /// Lets the file go that was put into the Trash.
    func discard() {
        file.discard()
        close()
    }

    /// Writes everything that is not on disk yet, as the application ends.
    static func saveAll() {
        for b in all {
            while true {
                do {
                    try b.file.saveNow()
                    break
                } catch {
                    if b.rescued(from: error) { break }
                }
            }
        }
    }

    /// What was typed cannot go where it belongs. Keeps it among Kurt's own
    /// files and says where. When that fails too, asks whether to try again
    /// or to give it up; false means to try again.
    private func rescued(from error: Error) -> Bool {
        let alert = NSAlert()
        alert.messageText = error.localizedDescription
        if let kept = try? file.rescue() {
            alert.informativeText = "What you typed is in \(kept.path)."
            alert.addButton(withTitle: "OK")
            alert.addButton(withTitle: "Show in Finder")
            if alert.runModal() == .alertSecondButtonReturn { NSWorkspace.shared.activateFileViewerSelecting([kept]) }
            return true
        }
        alert.informativeText = "What you typed could not be kept anywhere else either."
        alert.addButton(withTitle: "Try Again")
        alert.addButton(withTitle: "Discard")
        return alert.runModal() == .alertSecondButtonReturn
    }
}

/// A document's place in the window: registers its commands and toolbar
/// buttons while it is shown.
@MainActor
class DocumentModel: DocumentCommands {
    let path: String
    let workspace: Workspace
    var buffer: Buffer?
    var editor: EditorController?

    init(path: String, workspace: Workspace) {
        self.path = path
        self.workspace = workspace
    }

    var dir: String { Paths.dirname(path) }

    var commands: [DocCommand] { [] }
    func save() { Task { await buffer?.save() } }

    func find(replacing: Bool) -> Bool {
        editor?.find(replacing: replacing)
        return editor != nil
    }

    func step(_ by: Int) -> Bool { editor?.step(by) ?? false }

    var usualSize: String? { editor == nil ? nil : "Actual Size" }
    func zoom(_ way: Zoom) { TextSize.change(way) }

    func goto(line: Int) { editor?.goto(line: line) }

    func visit(_ goal: Goal) {
        if case .line(let line) = goal { goto(line: line) }
    }

    /// Where the person is in it, once it is on screen.
    var bookmark: Bookmark? {
        guard let editor, editor.ready else { return nil }
        return Bookmark(cursor: editor.location)
    }

    func remember() {
        if let bookmark { workspace.keep(bookmark, in: path) }
    }

    /// Goes back to where they left it.
    func resume(_ mark: Bookmark) {
        if let cursor = mark.cursor { editor?.place(at: cursor) }
    }

    func locate(_ element: JSON, in analysis: JSON) {}
    func reveal(_ sentence: String, in element: JSON, of analysis: JSON) { locate(element, in: analysis) }

    /// Loads the text into an editor that saves as you type.
    func loadEditor(ext: String? = nil, onText: ((String) -> Void)? = nil) async throws -> EditorController {
        let buffer = Buffer(path: path, workspace: workspace)
        let text = try await buffer.load()
        let editor = EditorController(text: text, ext: ext ?? Paths.ext(path))
        buffer.file.busy = { [weak editor] in editor?.composing ?? false }
        buffer.file.onEdits = { [weak editor] edits in editor?.apply(edits) }
        editor.onChange = { [weak buffer] t in
            buffer?.changed(t)
            onText?(t)
        }
        self.buffer = buffer
        self.editor = editor
        return editor
    }

    /// Whether the window shows this document. One that was left has no say
    /// in the toolbar and the outline, even if it was still being read.
    var shown: Bool { workspace.document === self }

    func show(toolbar items: [ToolbarAction]) { if shown { workspace.toolbar.items = items } }
    func show(outline items: [OutlineItem]) { if shown { workspace.outline = items } }

    /// Takes the window, unless it went on to something else while this
    /// document was loading. Whether it did.
    func attach() -> Bool {
        if Task.isCancelled {
            buffer?.close()
            return false
        }
        workspace.document = self
        let goal = workspace.goal
        workspace.goal = nil
        guard let editor else {
            if let goal { visit(goal) }
            return true
        }
        var mark = workspace.bookmark(in: path)
        if case .line = goal { mark = nil }
        editor.whenReady { [weak self, mark] in
            if let mark { self?.resume(mark) }
            if let goal { self?.visit(goal) }
        }
        return true
    }

    func detach() {
        remember()
        buffer?.close()
        if shown { workspace.document = nil }
    }
}

/// Runs `work` at most once per `delay`, after the last call.
@MainActor
final class Debouncer {
    private var task: Task<Void, Never>?
    let delay: UInt64

    init(milliseconds: UInt64) { delay = milliseconds * 1_000_000 }

    func call(_ work: @escaping @MainActor () async -> Void) {
        task?.cancel()
        task = Task {
            try? await Task.sleep(nanoseconds: delay)
            guard !Task.isCancelled else { return }
            await work()
        }
    }
}

/// A document loading, or failing to.
struct Loading: View {
    var body: some View {
        ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.paper)
    }
}

struct LoadFailure: View {
    let message: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        ContentUnavailableView {
            Label("Kurt could not open this file", systemImage: "doc.questionmark")
        } description: {
            Text(message)
        } actions: {
            Button("Home") { workspace.home() }
        }
    }
}
