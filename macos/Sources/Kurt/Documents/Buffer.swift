import AppKit
import KurtKit
import SwiftUI

/// A text file kept in step with the disk: saved shortly after each change,
/// reloaded when another program changes it, and never silently written
/// over a newer version.
@MainActor
final class Buffer {
    let path: String
    private let engine: Engine
    private weak var workspace: Workspace?
    private(set) var version = ""
    private var dirty = false
    private var saveTask: Task<Void, Never>?
    private var poll: Timer?
    var current: () -> String = { "" }
    var onReload: ((String) -> Void)?
    var onSaved: (() -> Void)?

    init(path: String, workspace: Workspace) {
        self.path = path
        self.workspace = workspace
        engine = workspace.engine!
    }

    func load() async throws -> String {
        let (data, version) = try await engine.read(path)
        self.version = version
        poll = Timer.scheduledTimer(withTimeInterval: 2.5, repeats: true) { [weak self] _ in
            Task { @MainActor in await self?.check() }
        }
        return String(decoding: data, as: UTF8.self)
    }

    func changed() {
        dirty = true
        saveTask?.cancel()
        saveTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 700_000_000)
            guard !Task.isCancelled else { return }
            await self?.save()
        }
    }

    /// Saves now. With `force`, writes over whatever is on disk.
    func save(force: Bool = false) async {
        guard dirty || force else { return }
        saveTask?.cancel()
        let text = current()
        do {
            version = try await engine.write(path, Data(text.utf8), base: force ? nil : version)
            dirty = current() != text
            onSaved?()
        } catch let e as EngineError where e.status == 409 {
            workspace?.toast("\(Paths.basename(path)) changed on disk", .error, action: ("Overwrite", { [weak self] in
                Task { await self?.save(force: true) }
            }))
        } catch {
            workspace?.fail(error)
        }
    }

    private func check() async {
        if NSApp.isActive { await reread() }
    }

    /// Reads the file again when another program, or the engine, changed it.
    func reread() async {
        guard !dirty else { return }
        guard let s = try? await engine.get("/api/fs/stat", ["path": path]) else { return }
        if s["exists"].isTrue, let v = s["version"].string, v != version {
            if let (data, v2) = try? await engine.read(path) {
                version = v2
                onReload?(String(decoding: data, as: UTF8.self))
            }
        }
    }

    func close() {
        poll?.invalidate()
        poll = nil
        if dirty { Task { await save() } }
    }
}

/// A document's place in the window: registers its commands and toolbar
/// buttons while it is shown.
@MainActor
class DocumentModel: DocumentCommands {
    let path: String
    unowned let workspace: Workspace
    var buffer: Buffer?
    var editor: EditorController?

    init(path: String, workspace: Workspace) {
        self.path = path
        self.workspace = workspace
    }

    var dir: String { Paths.dirname(path) }

    var commands: [DocCommand] { [] }
    func primary() {}
    func save() { Task { await buffer?.save(force: true) } }
    func goto(line: Int) { editor?.goto(line: line) }

    /// Shows a statement of the paper that was analysed.
    func locate(_ element: JSON, in analysis: JSON) {}

    /// Shows a sentence of a statement or its proof, or at least the
    /// statement when the sentence cannot be found.
    func reveal(_ sentence: String, in element: JSON, of analysis: JSON) { locate(element, in: analysis) }

    /// Loads the text into an editor that saves as you type.
    func loadEditor(ext: String? = nil, onText: ((String) -> Void)? = nil) async throws -> EditorController {
        let buffer = Buffer(path: path, workspace: workspace)
        let text = try await buffer.load()
        let editor = EditorController(text: text, ext: ext ?? Paths.ext(path))
        buffer.current = { [weak editor] in editor?.text ?? text }
        buffer.onReload = { [weak editor] t in editor?.setText(t) }
        editor.onChange = { [weak buffer] t in
            buffer?.changed()
            onText?(t)
        }
        self.buffer = buffer
        self.editor = editor
        return editor
    }

    func attach() {
        workspace.document = self
        let line = workspace.pendingLine
        workspace.pendingLine = nil
        let cursor = workspace.cursors[path]
        editor?.whenReady { [weak self] in
            if let line { self?.goto(line: line) } else if let cursor { self?.editor?.place(at: cursor) }
        }
    }

    func detach() {
        if let editor, editor.ready { workspace.cursors[path] = editor.location }
        buffer?.close()
        if workspace.document === self { workspace.document = nil }
        workspace.toolbar.items = []
        workspace.outline = []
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
