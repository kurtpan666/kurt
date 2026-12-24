import AppKit
import KurtKit
import SwiftUI

/// A folder of the workspace with what it holds, for the file tree.
struct FileNode: Identifiable, Hashable {
    let path: String
    let name: String
    let dir: Bool
    var children: [FileNode]?
    var id: String { path }

    static func tree(_ entries: [FileEntry]) -> [FileNode] {
        final class Box {
            var name: String
            var path: String
            var dir: Bool
            var kids: [String: Box] = [:]
            init(name: String, path: String, dir: Bool) {
                self.name = name
                self.path = path
                self.dir = dir
            }
        }
        let root = Box(name: "", path: "", dir: true)
        for e in entries {
            var node = root
            let parts = e.path.split(separator: "/").map(String.init)
            for (i, part) in parts.enumerated() {
                let path = parts[0...i].joined(separator: "/")
                let isLast = i == parts.count - 1
                if let next = node.kids[part] {
                    node = next
                } else {
                    let b = Box(name: part, path: path, dir: isLast ? e.dir : true)
                    node.kids[part] = b
                    node = b
                }
            }
        }
        func convert(_ b: Box) -> [FileNode] {
            b.kids.values
                .sorted { a, b in
                    if a.dir != b.dir { return a.dir }
                    return a.name.localizedStandardCompare(b.name) == .orderedAscending
                }
                .map { FileNode(path: $0.path, name: $0.name, dir: $0.dir, children: $0.dir ? convert($0) : nil) }
        }
        return convert(root)
    }
}

func fileSymbol(_ path: String, dir: Bool = false) -> String {
    if dir { return "folder" }
    switch Paths.kind(path) {
    case .tex: return "doc.text"
    case .pdf: return "doc.richtext"
    case .hop: return "arrow.triangle.branch"
    case .anb: return "arrow.left.arrow.right"
    case .formal: return "checkmark.seal"
    case .image: return "photo"
    case .text: return Paths.ext(path) == "bib" ? "books.vertical" : "doc.plaintext"
    case .other: return "doc"
    }
}

struct Sidebar: View {
    @Environment(Workspace.self) private var workspace
    @State private var renaming: String?
    @State private var newName = ""

    var body: some View {
        let tree = FileNode.tree(workspace.files)
        List(selection: selection) {
            Section {
                Label("Papers", systemImage: "books.vertical")
                    .badge(workspace.papers.count)
                    .tag(Self.papers)
                Label("Atlas", systemImage: "point.3.connected.trianglepath.dotted")
                    .tag(Self.atlas)
            }
            if !workspace.outline.isEmpty {
                Section("Outline") {
                    ForEach(workspace.outline) { item in
                        Button(action: item.run) {
                            HStack(spacing: 6) {
                                if item.verdict != "none" {
                                    Circle().fill(Color(nsColor: Palette.verdict(item.verdict).fg)).frame(width: 7, height: 7)
                                }
                                Text(item.label)
                                    .font(item.level <= 1 ? .callout.weight(.medium) : .callout)
                                    .foregroundStyle(item.level >= 5 ? .secondary : .primary)
                                    .lineLimit(1)
                            }
                            .padding(.leading, CGFloat(max(0, min(item.level, 4) - 1)) * 10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            Section(workspace.name) {
                FileTree(nodes: tree) { node in AnyView(row(node)) }
            }
        }
        .listStyle(.sidebar)
        .contextMenu {
            Button("New Paper") { Task { await workspace.createFile("paper.tex") } }
            Button("New File…") { workspace.openPalette("new ") }
            Divider()
            Button("Show Folder in Finder") { NSWorkspace.shared.activateFileViewerSelecting([workspace.folder]) }
        }
        .safeAreaInset(edge: .bottom) {
            HStack {
                Menu {
                    Button("New Paper") { Task { await workspace.createFile("paper.tex") } }
                    Button("New Proof by Games") { Task { await workspace.createFile("proof.hop") } }
                    Button("New Protocol") { Task { await workspace.createFile("protocol.anb") } }
                    Button("New File…") { workspace.openPalette("new ") }
                    Divider()
                    Button("Open the Example") { Task { await workspace.openExample() } }
                } label: {
                    Image(systemName: "plus")
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .help("New file")
                Spacer()
                SyncButton(papers: workspace.papers).font(.caption2).foregroundStyle(.tertiary)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
        }
        .alert("Rename", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField("Name", text: $newName)
            Button("Rename") {
                if let from = renaming {
                    let to = Paths.join(Paths.dirname(from), newName.trimmingCharacters(in: .whitespaces))
                    Task { await workspace.rename(from, to: to) }
                }
                renaming = nil
            }
            Button("Cancel", role: .cancel) { renaming = nil }
        }
    }

    /// The places above the files. Paths of files do not start with a slash.
    private static let papers = "/papers"
    private static let atlas = "/atlas"

    private var selection: Binding<String?> {
        Binding(
            get: {
                switch workspace.route {
                case .file(let p): return p
                case .papers: return Self.papers
                case .atlas: return Self.atlas
                case .desk, .ask: return nil
                }
            },
            set: { p in
                switch p {
                case Self.papers: if !workspace.route.isPapers { workspace.showPapers() }
                case Self.atlas: if workspace.route != .atlas { workspace.showAtlas() }
                default:
                    guard let p, !(workspace.files.first { $0.path == p }?.dir ?? true) else { return }
                    workspace.open(p)
                }
            }
        )
    }

    @ViewBuilder
    private func row(_ node: FileNode) -> some View {
        Label {
            Text(node.name).lineLimit(1).truncationMode(.middle)
        } icon: {
            Image(systemName: fileSymbol(node.path, dir: node.dir))
                .foregroundStyle(node.dir ? Color.kurtAccent : Color.secondary)
        }
        .tag(node.path)
        .contextMenu {
            if !node.dir {
                Button("Open") { workspace.open(node.path) }
                Button("Open with Default Application") { NSWorkspace.shared.open(workspace.url(node.path)) }
            }
            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([workspace.url(node.path)]) }
            Button("Copy Path") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(workspace.url(node.path).path, forType: .string)
            }
            Divider()
            Button("Rename…") {
                newName = node.name
                renaming = node.path
            }
            Button("Move to Trash", role: .destructive) { Task { await workspace.trash(node.path) } }
        }
    }
}

/// The folders of the workspace, opened down to the file being read.
struct FileTree: View {
    let nodes: [FileNode]
    let row: (FileNode) -> AnyView
    @Environment(Workspace.self) private var workspace

    var body: some View {
        ForEach(nodes) { node in
            if let kids = node.children {
                DisclosureGroup(isExpanded: Binding(
                    get: { workspace.expanded.contains(node.path) },
                    set: { open in
                        if open { workspace.expanded.insert(node.path) } else { workspace.expanded.remove(node.path) }
                    }
                )) {
                    FileTree(nodes: kids, row: row)
                } label: {
                    row(node)
                }
            } else {
                row(node)
            }
        }
    }
}
