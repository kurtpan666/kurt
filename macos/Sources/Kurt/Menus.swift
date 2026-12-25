import AppKit
import KurtKit
import SwiftUI

/// What the menus have to know of the window in front. It reaches them as a
/// value, so that they are drawn again whenever it is another one.
struct Front: Equatable {
    struct Command: Equatable, Identifiable {
        let label: String
        let isMain: Bool
        var id: String { label }
    }

    let workspace: Workspace
    /// What the open document adds.
    let commands: [Command]
    /// Whether a source is open, which can be changed and saved.
    let hasSource: Bool
    let usualSize: String?
    let canGoBack: Bool
    let canGoForward: Bool
    let inspectorShown: Bool

    @MainActor
    init(_ w: Workspace) {
        let document = w.current
        workspace = w
        commands = (document?.commands ?? []).map { Command(label: $0.label, isMain: $0.isMain) }
        hasSource = (document as? DocumentModel)?.editor != nil
        usualSize = document?.usualSize
        canGoBack = w.canGoBack
        canGoForward = w.canGoForward
        inspectorShown = w.inspectorShown
    }

    static func == (a: Front, b: Front) -> Bool {
        a.workspace === b.workspace && a.commands == b.commands && a.hasSource == b.hasSource && a.usualSize == b.usualSize
            && a.canGoBack == b.canGoBack && a.canGoForward == b.canGoForward && a.inspectorShown == b.inspectorShown
    }
}

private struct FrontKey: FocusedValueKey {
    typealias Value = Front
}

extension FocusedValues {
    var front: Front? {
        get { self[FrontKey.self] }
        set { self[FrontKey.self] = newValue }
    }
}

/// Tells the menus what a window shows while it is in front.
struct InFront: ViewModifier {
    let workspace: Workspace

    func body(content: Content) -> some View {
        let front = Front(workspace)
        return content
            .focusedSceneValue(\.front, front)
            .onChange(of: front, initial: true) { MenuBar.updateSoon() }
    }
}

/// A menu learns what the window in front can do only when it is opened,
/// and until then takes a key for what it meant before: ⌘S would not save a
/// source opened after a PDF, nor ⌘] go forward after ⌘[. So the menus are
/// filled again whenever that changes, and before a key with ⌘ reaches them.
@MainActor
enum MenuBar {
    /// Set to false to see what the menus make of a key without it.
    static var kept = true {
        didSet { if kept { updateSoon() } }
    }
    /// How many keys went by it, which the smoke run tells.
    private(set) static var keys = 0
    private static var monitor: Any?
    /// Whether a menu is open. It is filled as it opens.
    private static var tracking = false
    private static var due = false

    static func keep() {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            MainActor.assumeIsolated {
                keys += 1
                if event.modifierFlags.contains(.command), !event.isARepeat { update() }
            }
            return event
        }
        let center = NotificationCenter.default
        _ = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { tracking = true }
        }
        _ = center.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated {
                tracking = false
                updateSoon()
            }
        }
    }

    /// Has every menu of the bar filled again, as when it is about to be shown.
    static func update() {
        guard kept, !tracking, let bar = NSApp.mainMenu else { return }
        for menu in bar.items.compactMap(\.submenu) { menu.delegate?.menuNeedsUpdate?(menu) }
    }

    /// The same, once SwiftUI has told the menus what changed.
    static func updateSoon() {
        guard !due else { return }
        due = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
            MainActor.assumeIsolated {
                due = false
                update()
            }
        }
    }
}

struct KurtCommands: Commands {
    @FocusedValue(\.front) private var front

    private var w: Workspace? { front?.workspace }

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("New Paper") { Task { await w?.createFile("paper.tex") } }
                .keyboardShortcut("n")
                .disabled(front == nil)
            Button("New File…") { w?.openPalette("new ") }
                .keyboardShortcut("n", modifiers: [.command, .shift])
                .disabled(front == nil)
            Divider()
            Button("Open…") { Launcher.shared.chooseFolder() }
                .keyboardShortcut("o")
            RecentFolders()
            Button("Open the Desk") { Launcher.shared.open(Launcher.shared.desk) }
            Divider()
            Button("Open the Example") { Task { await w?.openExample() } }
                .disabled(front == nil)
            Button("Fetch a Paper…") { w?.openPalette("") }
                .disabled(front == nil)
            Button("Look for New Papers") { Task { await w?.papers.sync() } }
                .disabled(front == nil)
            Button("Show Folder in Finder") {
                if let w { NSWorkspace.shared.activateFileViewerSelecting([w.folder]) }
            }
            .disabled(front == nil)
        }
        CommandGroup(replacing: .saveItem) {
            Button("Save") { w?.document?.save() }
                .keyboardShortcut("s")
                .disabled(front?.hasSource != true)
        }
        CommandGroup(after: .pasteboard) {
            Section {
                Button("Find…") { w?.find() }
                    .keyboardShortcut("f")
                    .disabled(front == nil)
                Button("Find and Replace…") { w?.find(replacing: true) }
                    .keyboardShortcut("f", modifiers: [.command, .option])
                    .disabled(front?.hasSource != true)
                Button("Find Next") { w?.findNext(1) }
                    .keyboardShortcut("g")
                    .disabled(front == nil)
                Button("Find Previous") { w?.findNext(-1) }
                    .keyboardShortcut("g", modifiers: [.command, .shift])
                    .disabled(front == nil)
            }
        }
        CommandGroup(before: .toolbar) {
            Section {
                Button("Zoom In") { w?.document?.zoom(.larger) }
                    .keyboardShortcut("+")
                    .disabled(front?.usualSize == nil)
                Button("Zoom Out") { w?.document?.zoom(.smaller) }
                    .keyboardShortcut("-")
                    .disabled(front?.usualSize == nil)
                Button(front?.usualSize ?? "Actual Size") { w?.document?.zoom(.usual) }
                    .keyboardShortcut("0")
                    .disabled(front?.usualSize == nil)
            }
            Section {
                Button(front?.inspectorShown == true ? "Hide Inspector" : "Show Inspector") { w?.inspectorShown.toggle() }
                    .keyboardShortcut("i", modifiers: [.command, .option])
                    .disabled(front == nil)
            }
        }
        SidebarCommands()
        CommandMenu("Go") {
            Button("Search or Ask…") { w?.openPalette() }
                .keyboardShortcut("k")
                .disabled(front == nil)
            Button("Quick Open…") { w?.openPalette() }
                .keyboardShortcut("p")
                .disabled(front == nil)
            Divider()
            Button("Home") { w?.home() }
                .keyboardShortcut("h", modifiers: [.command, .shift])
                .disabled(front == nil)
            Button("Papers") { w?.showPapers() }
                .keyboardShortcut("l")
                .disabled(front == nil)
            // ⌘G is Find Next, as on every Mac; ⇧⌘A goes to the atlas as
            // ⇧⌘H goes home, after the Go menu of the Finder.
            Button("Atlas") { w?.toggleAtlas() }
                .keyboardShortcut("a", modifiers: [.command, .shift])
                .disabled(front == nil)
            Divider()
            Button("Back") { w?.goBack() }
                .keyboardShortcut("[")
                .disabled(front?.canGoBack != true)
            Button("Forward") { w?.goForward() }
                .keyboardShortcut("]")
                .disabled(front?.canGoForward != true)
        }
        CommandMenu("Document") {
            if let front, !front.commands.isEmpty {
                ForEach(front.commands) { c in
                    // What it does is up to the document as it is by then.
                    Button(c.label) { front.workspace.document?.commands.first { $0.label == c.label }?.run() }
                        .keyboardShortcut(c.isMain ? KeyboardShortcut(.return, modifiers: .command) : nil)
                }
                Divider()
            }
            Button("Cite a Paper…") { w?.openPalette("cite ") }
                .keyboardShortcut("k", modifiers: [.command, .shift])
                .disabled(front == nil)
        }
        CommandGroup(replacing: .help) {
            Link("Kurt on the Web", destination: URL(string: "https://kurt.expert")!)
            Link("SNARK Express", destination: URL(string: "https://news.snark.express")!)
        }
    }
}

private struct RecentFolders: View {
    var body: some View {
        Menu("Open Recent") {
            ForEach(Launcher.shared.recentFolders, id: \.self) { u in
                Button(u.path.replacingOccurrences(of: NSHomeDirectory(), with: "~")) { Launcher.shared.open(u) }
            }
        }
    }
}
