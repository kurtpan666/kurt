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
        content.focusedSceneValue(\.front, Front(workspace))
    }
}

/// Keys whose meaning changes with what is in front. The menus name them
/// too, but a menu learns of a change only when it is opened, and until then
/// it takes a key for what it was before.
@MainActor
enum Keys {
    /// Set to false to see what the menus make of the keys by themselves.
    static var watched = true
    private static var monitor: Any?

    static func watch() {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            MainActor.assumeIsolated { watched && takes(event) } ? nil : event
        }
    }

    private static func takes(_ event: NSEvent) -> Bool {
        guard let window = event.window, let w = Launcher.shared.workspaces.values.first(where: { $0.window === window }) else { return false }
        let key = event.charactersIgnoringModifiers?.lowercased() ?? ""
        let held = event.modifierFlags.intersection([.command, .shift, .option, .control])
        // While something is looked for, ⌘G goes to its next place, as
        // everywhere on a Mac, and not to the atlas.
        if key == "g", held == .command || held == [.command, .shift] {
            return w.document?.step(held == .command ? 1 : -1) ?? false
        }
        if key == "i", held == [.command, .option] {
            w.inspectorShown.toggle()
            return true
        }
        guard held == .command else { return false }
        if key == "[", w.canGoBack {
            w.goBack()
            return true
        }
        if key == "]", w.canGoForward {
            w.goForward()
            return true
        }
        return false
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
            Button("Atlas") { w?.toggleAtlas() }
                .keyboardShortcut("g")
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
