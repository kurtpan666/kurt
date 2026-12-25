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
        MenuBar.keep()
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

    /// Files and folders opened from the Finder or dropped on the icon, and
    /// links to concepts (`kurt://concept/7VZBEH`).
    func application(_ application: NSApplication, open urls: [URL]) {
        for u in urls { Launcher.shared.open(u) }
    }
}

/// What the application remembers across windows: the folders opened
/// before, and how to open another window.
@MainActor
@Observable
final class Launcher {
    static let shared = Launcher()
    @ObservationIgnored var openWindow: OpenWindowAction?
    /// Windows by folder, to route a file opened from the Finder.
    @ObservationIgnored var workspaces: [URL: Workspace] = [:]
    @ObservationIgnored private var pending: [URL] = []
    /// The folders opened last. The menu is drawn again when they change.
    private(set) var recentFolders = Launcher.stored()

    var desk: URL { Engine.defaultDataDirectory.appendingPathComponent("desk", isDirectory: true) }

    private static func stored() -> [URL] {
        (UserDefaults.standard.stringArray(forKey: "recentFolders") ?? []).map { URL(fileURLWithPath: $0, isDirectory: true) }
            .filter { FileManager.default.fileExists(atPath: $0.path) }
    }

    func initialFolder() -> URL {
        if !pending.isEmpty { return pending.removeFirst().deletingLastPathComponentIfFile() }
        if ProcessInfo.processInfo.environment["KURT_SNAPSHOT_DIR"] != nil { return desk }
        // Not of `recentFolders`: no window is to be made again when they change.
        return Explanations.shared.folder ?? Launcher.stored().first ?? desk
    }

    func remember(_ folder: URL) {
        // One on a disk that is not there now is kept.
        let others = (UserDefaults.standard.stringArray(forKey: "recentFolders") ?? []).filter { $0 != folder.path }
        UserDefaults.standard.set(Array(([folder.path] + others).prefix(10)), forKey: "recentFolders")
        recentFolders = Launcher.stored()
        NSDocumentController.shared.noteNewRecentDocumentURL(folder)
    }

    func register(_ w: Workspace, openWindow: OpenWindowAction) {
        workspaces[w.folder.standardizedFileURL] = w
        self.openWindow = openWindow
        let queued = pending
        pending = []
        for u in queued { open(u) }
        if let c = pendingConcept {
            pendingConcept = nil
            w.showConcept(c)
        }
    }

    /// The window that shows a folder.
    func window(of folder: URL) -> Workspace? { workspaces[folder.standardizedFileURL] }

    func unregister(_ w: Workspace) {
        if workspaces[w.folder.standardizedFileURL] === w { workspaces[w.folder.standardizedFileURL] = nil }
    }

    /// A concept that a link named before a window was there to show it.
    @ObservationIgnored private var pendingConcept: String?

    /// Shows the concept that a link names (`kurt://concept/7VZBEH`), in the
    /// window in front.
    func openConcept(_ typed: String) {
        let all = Array(workspaces.values)
        guard let w = all.first(where: { $0.window?.isKeyWindow == true }) ?? all.first(where: { $0.window?.isVisible == true }) ?? all.first else {
            pendingConcept = typed
            // While Kurt starts, the first window comes by itself.
            openWindow?(id: "workspace", value: initialFolder())
            return
        }
        NSApp.activate(ignoringOtherApps: true)
        w.window?.makeKeyAndOrderFront(nil)
        w.showConcept(typed)
    }

    /// Opens a folder in its window, a file in the window of the folder that
    /// holds it, or the concept a `kurt://` link names.
    func open(_ url: URL) {
        if let c = Address.concept(url) { return openConcept(c) }
        guard url.isFileURL else { return }
        let isDir = (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) ?? false
        let target = url.standardizedFileURL
        func show(_ w: Workspace) {
            NSApp.activate(ignoringOtherApps: true)
            w.window?.makeKeyAndOrderFront(nil)
        }
        // A window whose folder holds the file opens it there.
        for (folder, w) in workspaces where !isDir && target.path.hasPrefix(folder.path + "/") {
            w.open(String(target.path.dropFirst(folder.path.count + 1)))
            return show(w)
        }
        if isDir, let w = workspaces[target] { return show(w) }
        guard let openWindow else {
            pending.append(url)
            return
        }
        let folder = isDir ? target : target.deletingLastPathComponent()
        if !isDir { pendingFiles[folder] = target.lastPathComponent }
        openWindow(id: "workspace", value: folder)
    }

    /// A file to open once its folder's window is ready.
    @ObservationIgnored var pendingFiles: [URL: String] = [:]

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
