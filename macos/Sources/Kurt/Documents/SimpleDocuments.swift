import AppKit
import KurtKit
import SwiftUI

/// A plain text file: the editor alone.
struct TextDocumentView: View {
    let path: String
    @Environment(Workspace.self) private var workspace
    @State private var model: DocumentModel?
    @State private var editor: EditorController?
    @State private var failure: String?

    var body: some View {
        Group {
            if let editor {
                SourceEditor(controller: editor)
            } else if let failure {
                LoadFailure(message: failure)
            } else {
                Loading()
            }
        }
        .task {
            let m = DocumentModel(path: path, workspace: workspace)
            do {
                let e = try await m.loadEditor()
                guard m.attach() else { return }
                model = m
                editor = e
            } catch {
                failure = error.localizedDescription
            }
        }
        .onDisappear { model?.detach() }
    }
}

struct ImageDocumentView: View {
    let path: String
    @Environment(Workspace.self) private var workspace

    var body: some View {
        ScrollView([.horizontal, .vertical]) {
            if let image = NSImage(contentsOf: workspace.url(path)) {
                Image(nsImage: image)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .frame(maxWidth: min(image.size.width, 1400))
                    .padding(30)
            } else {
                Text("This image cannot be read.").foregroundStyle(.secondary).padding(40)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.paper2)
    }
}

/// A file for a proof tool: checked by that tool, with its findings on the
/// lines they concern.
@MainActor
@Observable
final class FormalModel: DocumentModel {
    let tool: String
    var result: JSON?
    var failure: String?
    var running = false
    var installed: Bool?
    var toolInfo: JSON = .null

    init(path: String, workspace: Workspace, tool: String) {
        self.tool = tool
        super.init(path: path, workspace: workspace)
    }

    override var commands: [DocCommand] {
        [DocCommand(label: "Check with \(toolInfo["tool"]["name"].string ?? tool)", symbol: "play") { [weak self] in self?.primary() }]
    }

    override func primary() { Task { await run() } }

    func probe() async {
        let tools = await workspace.tools()
        toolInfo = tools.first { $0["tool"]["id"].string == tool } ?? .null
        installed = toolInfo["status"]["available"].isTrue
        updateToolbar()
    }

    func updateToolbar() {
        let check = ToolbarAction(id: "check", label: "Check", symbol: "play.fill", busy: running, help: "Check with \(toolInfo["tool"]["name"].string ?? tool)  ⌘↵") { [weak self] in self?.primary() }
        show(toolbar: installed == true ? [check] : [])
    }

    func run() async {
        guard let engine = workspace.engine, let editor else { return }
        running = true
        updateToolbar()
        defer {
            running = false
            updateToolbar()
        }
        do {
            let r = try await engine.post("/api/tools/run", ["path": .string(path), "text": .string(editor.text), "timeout_secs": 300])
            result = r
            failure = nil
            editor.setMarks(r["items"].array.compactMap { i in
                guard let line = i["line"].int, line > 0 else { return nil }
                return Mark(line: line, severity: i["status"].string == "warning" ? "warning" : "error", message: i["detail"].string ?? i["name"].str)
            })
        } catch {
            failure = error.localizedDescription
        }
    }
}

struct FormalDocumentView: View {
    let path: String
    let tool: String
    @Environment(Workspace.self) private var workspace
    @State private var model: FormalModel?
    @State private var editor: EditorController?
    @State private var failure: String?

    var body: some View {
        Group {
            if let editor, let model {
                VSplitView {
                    SourceEditor(controller: editor)
                        .frame(minHeight: 200)
                    if model.result != nil || model.failure != nil || model.installed == false {
                        FormalResultView(model: model)
                            .frame(minHeight: 90, idealHeight: 220)
                    }
                }
            } else if let failure {
                LoadFailure(message: failure)
            } else {
                Loading()
            }
        }
        .task {
            let m = FormalModel(path: path, workspace: workspace, tool: tool)
            do {
                let e = try await m.loadEditor()
                guard m.attach() else { return }
                model = m
                editor = e
                await m.probe()
            } catch {
                failure = error.localizedDescription
            }
        }
        .onDisappear { model?.detach() }
    }
}

struct FormalResultView: View {
    let model: FormalModel

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                if model.installed == false {
                    HStack(alignment: .firstTextBaseline) {
                        Image(systemName: "shippingbox").foregroundStyle(.secondary)
                        VStack(alignment: .leading, spacing: 4) {
                            Text("\(model.toolInfo["tool"]["name"].string ?? model.tool) is not installed.").font(.headline)
                            Text(model.toolInfo["tool"]["install"].str).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
                        }
                    }
                }
                if let f = model.failure {
                    Text(f).foregroundStyle(Color.bad).textSelection(.enabled)
                }
                if let r = model.result {
                    let verdict = r["verdict"].str
                    let cls = verdict == "verified" ? "ok" : ["falsified", "failed", "error"].contains(verdict) ? "bad" : "open"
                    HStack(spacing: 8) {
                        Badge(text: r["timed_out"].isTrue ? "timed out" : verdict, cls: cls)
                        Text("\(r["tool"].str) · \(r["duration_ms"].int ?? 0) ms").foregroundStyle(.secondary).font(.callout)
                    }
                    ForEach(Array(r["items"].array.enumerated()), id: \.offset) { _, i in
                        Button {
                            if let l = i["line"].int { model.goto(line: l) }
                        } label: {
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Badge(text: i["status"].str, cls: i["status"].str == "verified" || i["status"].str == "proved" ? "ok" : i["status"].str == "warning" ? "open" : "bad")
                                Text(i["name"].str).lineLimit(2)
                                if let l = i["line"].int { Text("line \(l)").foregroundStyle(.secondary).font(.caption) }
                            }
                        }
                        .buttonStyle(.plain)
                    }
                    let raw = (r["stdout"].str + r["stderr"].str).trimmingCharacters(in: .whitespacesAndNewlines)
                    if !raw.isEmpty {
                        Text(raw.count > 8000 ? String(raw.prefix(8000)) + "\n…" : raw)
                            .font(.system(size: 11.5, design: .monospaced))
                            .textSelection(.enabled)
                            .padding(10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(RoundedRectangle(cornerRadius: 6).fill(Color.paper2))
                    }
                }
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Color.paper)
    }
}
