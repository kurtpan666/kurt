import AppKit
import KurtKit
import SwiftUI
import UniformTypeIdentifiers

/// One window: its folder, opened in the engine.
struct WorkspaceRoot: View {
    @State private var workspace: Workspace
    @Environment(\.openWindow) private var openWindow

    init(folder: URL) {
        _workspace = State(initialValue: Workspace(folder: folder))
    }

    var body: some View {
        Group {
            if workspace.engine != nil {
                WorkspaceWindow()
            } else if let failure = workspace.failure {
                ContentUnavailableView {
                    Label("Kurt could not open this folder", systemImage: "exclamationmark.triangle")
                } description: {
                    Text(failure)
                } actions: {
                    Button("Open Another Folder…") { Launcher.shared.chooseFolder() }
                }
            } else {
                VStack(spacing: 18) {
                    KurtMark(size: 44, blink: true).foregroundStyle(Color.ink)
                    Text("Loading the knowledge base…").foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Color.paper)
            }
        }
        .environment(workspace)
        .modifier(InFront(workspace: workspace))
        .background {
            WindowFinder { workspace.window = $0 }
            // ⌘+ without the shift key, as people press it.
            Button("Zoom In") { workspace.document?.zoom(.larger) }
                .keyboardShortcut("=")
                .opacity(0)
                .accessibilityHidden(true)
        }
        .navigationTitle(workspace.name)
        .navigationSubtitle(subtitle)
        .frame(minWidth: 820, minHeight: 520)
        .task {
            Launcher.shared.register(workspace, openWindow: openWindow)
            await workspace.start()
            if let file = Launcher.shared.pendingFiles.removeValue(forKey: workspace.folder.standardizedFileURL) {
                workspace.open(file)
            }
            await Explanations.shared.tellRest(in: workspace)
            Snapshots.runIfAsked(workspace)
            await workspace.papers.syncIfDue()
        }
        .onDisappear { Launcher.shared.unregister(workspace) }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            Task {
                await (workspace.document as? DocumentModel)?.buffer?.refresh()
                await workspace.refreshFiles()
                await workspace.papers.syncIfDue()
            }
        }
    }

    private var subtitle: String {
        switch workspace.route {
        case .desk: return ""
        case .file(let p): return p
        case .atlas: return "Atlas"
        case .ask: return "Question"
        case .papers: return "Papers"
        }
    }
}

/// Says which window it is in.
private struct WindowFinder: NSViewRepresentable {
    let found: (NSWindow?) -> Void

    final class Finder: NSView {
        var found: ((NSWindow?) -> Void)?
        override func viewDidMoveToWindow() { found?(window) }
    }

    func makeNSView(context: Context) -> Finder {
        let view = Finder()
        view.found = found
        return view
    }

    func updateNSView(_ nsView: Finder, context: Context) {}
}

struct WorkspaceWindow: View {
    @Environment(Workspace.self) private var workspace
    @State private var columns = NavigationSplitViewVisibility.all
    @State private var dropping = false
    @State private var searchText = ""
    @State private var searching = false

    private var crumb: String {
        switch workspace.route {
        case .desk: return "Search or ask  ⌘K"
        case .file(let p): return p
        case .atlas: return "Atlas"
        case .ask(let q): return q
        case .papers: return "Papers"
        }
    }

    var body: some View {
        @Bindable var workspace = workspace
        NavigationSplitView(columnVisibility: $columns) {
            Sidebar()
                .navigationSplitViewColumnWidth(min: 200, ideal: 240, max: 360)
        } detail: {
            ZStack(alignment: .bottom) {
                Stage()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .sheet(item: $workspace.errand) { PaperErrandSheet(errand: $0) }
                Toasts()
                    .sheet(item: $workspace.request) { ExplanationSheet(paper: $0.paper) }
            }
            .toolbar { WindowToolbar() }
            .searchable(text: $searchText, isPresented: $searching, placement: .toolbar, prompt: Text(crumb))
            .onChange(of: searching) {
                // The field in the toolbar opens the palette, where results live.
                guard searching else { return }
                searching = false
                workspace.openPalette(searchText)
                searchText = ""
            }
            .onChange(of: searchText) {
                guard !searchText.isEmpty else { return }
                let typed = searchText
                searchText = ""
                searching = false
                workspace.openPalette(typed)
            }
            .inspector(isPresented: $workspace.inspectorShown) {
                InspectorView()
                    .inspectorColumnWidth(min: 300, ideal: 380, max: 560)
            }
        }
        .sheet(isPresented: $workspace.paletteShown) {
            CommandPalette(prefill: workspace.palettePrefill)
        }
        .overlay {
            if dropping {
                RoundedRectangle(cornerRadius: 14)
                    .strokeBorder(Color.kurtAccent, style: StrokeStyle(lineWidth: 2, dash: [7, 5]))
                    .background(RoundedRectangle(cornerRadius: 14).fill(Color.accentSoft.opacity(0.5)))
                    .overlay(Text("Drop to add to \(workspace.name)").font(.title3.weight(.medium)).foregroundStyle(Color.kurtAccent))
                    .padding(10)
                    .allowsHitTesting(false)
            }
        }
        .onDrop(of: [.fileURL], isTargeted: $dropping) { providers in
            Task { @MainActor in
                var urls: [URL] = []
                for p in providers {
                    if let u = try? await p.loadItem(forTypeIdentifier: UTType.fileURL.identifier) as? Data,
                       let url = URL(dataRepresentation: u, relativeTo: nil) {
                        urls.append(url)
                    }
                }
                await workspace.add(urls)
            }
            return true
        }
    }
}

/// The document, the desk, the library, the atlas or an answer.
struct Stage: View {
    @Environment(Workspace.self) private var workspace

    var body: some View {
        switch workspace.route {
        case .desk:
            Desk()
        case .file(let path):
            DocumentStage(path: path).id(path)
        case .atlas:
            AtlasScreen()
        case .ask(let q):
            AnswerSheet(question: q).id(q)
        case .papers(let chosen):
            PapersScreen(chosen: chosen)
        }
    }
}

struct DocumentStage: View {
    let path: String

    var body: some View {
        switch Paths.kind(path) {
        case .tex: TexDocumentView(path: path)
        case .pdf: PdfDocumentView(path: path)
        case .hop: HopDocumentView(path: path)
        case .anb: AnbDocumentView(path: path)
        case .formal: FormalDocumentView(path: path, tool: Paths.formal[Paths.ext(path)] ?? "")
        case .image: ImageDocumentView(path: path)
        case .text, .other: TextDocumentView(path: path)
        }
    }
}

struct WindowToolbar: ToolbarContent {
    @Environment(Workspace.self) private var workspace

    var body: some ToolbarContent {
        ToolbarItem(placement: .navigation) {
            ControlGroup {
                Button { workspace.goBack() } label: { Label("Back", systemImage: "chevron.left") }
                    .disabled(!workspace.canGoBack)
                    .help("Back  ⌘[")
                Button { workspace.goForward() } label: { Label("Forward", systemImage: "chevron.right") }
                    .disabled(!workspace.canGoForward)
                    .help("Forward  ⌘]")
            }
            .controlGroupStyle(.navigation)
        }
        ToolbarItemGroup(placement: .primaryAction) {
            if let work = Explanations.shared.running(in: workspace.folder) { ExplanationActivity(explanation: work) }
            DocumentActions()
            Button { workspace.showPapers() } label: { Label("Papers", systemImage: "books.vertical") }
                .help("The library of papers  ⌘L")
            Button { workspace.toggleAtlas() } label: { Label("Atlas", systemImage: "point.3.connected.trianglepath.dotted") }
                .help("The atlas of concepts  ⇧⌘A")
            Button { workspace.inspectorShown.toggle() } label: { Label("Inspector", systemImage: "sidebar.right") }
                .help("Show or hide the inspector  ⌥⌘I")
        }
    }
}

/// Buttons a document puts in the toolbar while it is open.
@MainActor
@Observable
final class DocumentToolbar {
    var items: [ToolbarAction] = []
}

struct ToolbarAction: Identifiable {
    let id: String
    let label: String
    let symbol: String
    var busy = false
    var prominent = false
    var help = ""
    var badge: String?
    let run: () -> Void
}

struct DocumentActions: View {
    @Environment(Workspace.self) private var workspace

    var body: some View {
        ForEach(workspace.toolbar.items) { a in
            Button(action: a.run) {
                if a.busy {
                    ProgressView().controlSize(.small)
                } else {
                    Label(a.label, systemImage: a.symbol)
                }
            }
            .help(a.help.isEmpty ? a.label : a.help)
            .disabled(a.busy)
        }
    }
}

struct Toasts: View {
    @Environment(Workspace.self) private var workspace

    var body: some View {
        VStack(spacing: 8) {
            ForEach(workspace.toasts) { t in
                HStack(spacing: 10) {
                    Image(systemName: t.kind == .error ? "exclamationmark.circle.fill" : "info.circle.fill")
                        .foregroundStyle(t.kind == .error ? Color.bad : Color.kurtAccent)
                    Text(t.message).lineLimit(5).textSelection(.enabled)
                    ForEach(t.choices) { c in
                        Button(c.label) {
                            c.run()
                            workspace.withdraw(t.id)
                        }
                        .buttonStyle(.link)
                    }
                    if !t.stays {
                        Button { workspace.withdraw(t.id) } label: { Image(systemName: "xmark").font(.system(size: 10, weight: .bold)) }
                            .buttonStyle(.plain)
                            .foregroundStyle(.secondary)
                    }
                }
                .font(.callout)
                .padding(.horizontal, 14)
                .padding(.vertical, 9)
                .frame(maxWidth: 560)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Color.primary.opacity(0.08)))
                .shadow(color: .black.opacity(0.12), radius: 12, y: 4)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .padding(.bottom, 18)
        .animation(.spring(duration: 0.3), value: workspace.toasts)
    }
}
