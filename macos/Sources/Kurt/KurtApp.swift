import AppKit
import KurtKit
import SwiftUI

@main
struct KurtApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    var body: some Scene {
        WindowGroup("Kurt", id: "workspace", for: URL.self) { $folder in
            WorkspaceRoot(folder: folder ?? Launcher.shared.initialFolder())
        }
        .defaultSize(width: 1360, height: 860)
        .windowToolbarStyle(.unified(showsTitle: false))
        .commands { KurtCommands() }

        Settings {
            SettingsView()
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        // Before any engine starts, so that it finds the installed tools.
        ShellEnvironment.adoptLoginPath()
        UserDefaults.standard.register(defaults: ["NSWindowRestoresWorkspaceAtLaunch": false])
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        NSApp.activate(ignoringOtherApps: true)
        NSWindow.allowsAutomaticWindowTabbing = false
        Heartbeat.start()
    }

    /// An explanation that Claude writes does not end with its window.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { Explanations.shared.running.isEmpty }

    /// What was typed in the last moment is not on disk yet.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard Explanations.shared.mayQuit() else { return .terminateCancel }
        Buffer.saveAll()
        for w in Launcher.shared.workspaces.values { (w.document as? DocumentModel)?.remember() }
        return .terminateNow
    }

    /// Files and folders opened from the Finder or dropped on the icon.
    func application(_ application: NSApplication, open urls: [URL]) {
        for u in urls { Launcher.shared.open(u) }
    }
}

/// What the application remembers across windows: the folders opened
/// before, and how to open another window.
@MainActor
final class Launcher {
    static let shared = Launcher()
    var openWindow: OpenWindowAction?
    /// Windows by folder, to route a file opened from the Finder.
    var workspaces: [URL: Workspace] = [:]
    private var pending: [URL] = []

    var desk: URL { Engine.defaultDataDirectory.appendingPathComponent("desk", isDirectory: true) }

    var recentFolders: [URL] {
        (UserDefaults.standard.stringArray(forKey: "recentFolders") ?? []).map { URL(fileURLWithPath: $0, isDirectory: true) }
            .filter { FileManager.default.fileExists(atPath: $0.path) }
    }

    func initialFolder() -> URL {
        if !pending.isEmpty { return pending.removeFirst().deletingLastPathComponentIfFile() }
        if ProcessInfo.processInfo.environment["KURT_SNAPSHOT_DIR"] != nil { return desk }
        return Explanations.shared.folder ?? recentFolders.first ?? desk
    }

    func remember(_ folder: URL) {
        var list = (UserDefaults.standard.stringArray(forKey: "recentFolders") ?? []).filter { $0 != folder.path }
        list.insert(folder.path, at: 0)
        UserDefaults.standard.set(Array(list.prefix(10)), forKey: "recentFolders")
        NSDocumentController.shared.noteNewRecentDocumentURL(folder)
    }

    func register(_ w: Workspace, openWindow: OpenWindowAction) {
        workspaces[w.folder.standardizedFileURL] = w
        self.openWindow = openWindow
        let queued = pending
        pending = []
        for u in queued { open(u) }
    }

    /// The window that shows a folder.
    func window(of folder: URL) -> Workspace? { workspaces[folder.standardizedFileURL] }

    func unregister(_ w: Workspace) {
        if workspaces[w.folder.standardizedFileURL] === w { workspaces[w.folder.standardizedFileURL] = nil }
    }

    /// Opens a folder in its window, or a file in the window of the folder
    /// that holds it.
    func open(_ url: URL) {
        let isDir = (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) ?? false
        let target = url.standardizedFileURL
        // A window whose folder holds the file opens it there.
        for (folder, w) in workspaces where !isDir && target.path.hasPrefix(folder.path + "/") {
            w.open(String(target.path.dropFirst(folder.path.count + 1)))
            NSApp.activate(ignoringOtherApps: true)
            return
        }
        if isDir, let w = workspaces[target] {
            _ = w
            NSApp.activate(ignoringOtherApps: true)
            return
        }
        guard let openWindow else {
            pending.append(url)
            return
        }
        let folder = isDir ? target : target.deletingLastPathComponent()
        if !isDir { pendingFiles[folder] = target.lastPathComponent }
        openWindow(id: "workspace", value: folder)
    }

    /// A file to open once its folder's window is ready.
    var pendingFiles: [URL: String] = [:]

    func chooseFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = true
        panel.allowsMultipleSelection = false
        panel.prompt = "Open"
        panel.message = "Choose a folder of papers, or a paper to open in its folder."
        if panel.runModal() == .OK, let u = panel.url { open(u) }
    }
}

extension URL {
    func deletingLastPathComponentIfFile() -> URL {
        let isDir = (try? resourceValues(forKeys: [.isDirectoryKey]).isDirectory) ?? true
        return isDir ? self : deletingLastPathComponent()
    }
}

// MARK: - Menus

struct WorkspaceKey: FocusedValueKey {
    typealias Value = Workspace
}

extension FocusedValues {
    var workspace: Workspace? {
        get { self[WorkspaceKey.self] }
        set { self[WorkspaceKey.self] = newValue }
    }
}

struct KurtCommands: Commands {
    @FocusedValue(\.workspace) private var workspace

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("New Paper") { Task { await workspace?.createFile("paper.tex") } }
                .keyboardShortcut("n")
                .disabled(workspace == nil)
            Button("New File…") { workspace?.openPalette("new ") }
                .keyboardShortcut("n", modifiers: [.command, .shift])
                .disabled(workspace == nil)
            Divider()
            Button("Open…") { Launcher.shared.chooseFolder() }
                .keyboardShortcut("o")
            Menu("Open Recent") {
                ForEach(Launcher.shared.recentFolders, id: \.self) { u in
                    Button(u.path.replacingOccurrences(of: NSHomeDirectory(), with: "~")) { Launcher.shared.open(u) }
                }
            }
            Button("Open the Desk") { Launcher.shared.open(Launcher.shared.desk) }
            Divider()
            Button("Open the Example") { Task { await workspace?.openExample() } }
                .disabled(workspace == nil)
            Button("Fetch a Paper…") { workspace?.openPalette("") }
                .disabled(workspace == nil)
            Button("Look for New Papers") { Task { await workspace?.papers.sync() } }
                .disabled(workspace == nil)
            Button("Show Folder in Finder") {
                if let w = workspace { NSWorkspace.shared.activateFileViewerSelecting([w.folder]) }
            }
            .disabled(workspace == nil)
        }
        CommandGroup(replacing: .saveItem) {
            Button("Save") { workspace?.document?.save() }
                .keyboardShortcut("s")
                .disabled(workspace?.current == nil)
        }
        CommandMenu("Go") {
            Button("Search or Ask…") { workspace?.openPalette() }
                .keyboardShortcut("k")
            Button("Quick Open…") { workspace?.openPalette() }
                .keyboardShortcut("p")
            Divider()
            Button("Home") { workspace?.home() }
                .keyboardShortcut("h", modifiers: [.command, .shift])
            Button("Papers") { workspace?.showPapers() }
                .keyboardShortcut("l")
            Button("Atlas") { workspace?.toggleAtlas() }
                .keyboardShortcut("g")
            Section {
                Button("Back") { workspace?.goBack() }
                    .keyboardShortcut("[")
                    .disabled(!(workspace?.canGoBack ?? false))
                Button("Forward") { workspace?.goForward() }
                    .keyboardShortcut("]")
                    .disabled(!(workspace?.canGoForward ?? false))
            }
            Button(workspace?.inspectorShown == true ? "Hide Inspector" : "Show Inspector") { workspace.map { $0.inspectorShown.toggle() } }
                .keyboardShortcut("i", modifiers: [.command, .option])
                .disabled(workspace == nil)
        }
        CommandMenu("Document") {
            Button("Run") { workspace?.document?.primary() }
                .keyboardShortcut(.return, modifiers: .command)
                .disabled(workspace?.current == nil)
            Divider()
            Button("Cite a Paper…") { workspace?.openPalette("cite ") }
                .keyboardShortcut("k", modifiers: [.command, .shift])
                .disabled(workspace == nil)
            Divider()
            ForEach(workspace?.current?.commands ?? []) { c in
                Button(c.label, action: c.run)
            }
        }
    }
}
