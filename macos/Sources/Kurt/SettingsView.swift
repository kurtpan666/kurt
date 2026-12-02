import AppKit
import KurtKit
import SwiftUI

/// Kurt's settings: where it keeps its data, the corpus it syncs, and the
/// tools it found on this Mac.
struct SettingsView: View {
    var body: some View {
        TabView {
            GeneralSettings()
                .tabItem { Label("General", systemImage: "gearshape") }
            ToolsSettings()
                .tabItem { Label("Tools", systemImage: "hammer") }
        }
        .frame(width: 560, height: 440)
    }
}

private struct GeneralSettings: View {
    @AppStorage("corpusURL") private var corpusURL = ""

    var body: some View {
        Form {
            Section {
                LabeledContent("Version", value: "\(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? Engine.version) (engine \(Engine.version))")
                LabeledContent("Data") {
                    HStack {
                        Text(Engine.defaultDataDirectory.path.replacingOccurrences(of: NSHomeDirectory(), with: "~"))
                            .textSelection(.enabled)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Button("Show") { NSWorkspace.shared.activateFileViewerSelecting([Engine.defaultDataDirectory]) }
                    }
                }
                Text("Builds, analysis caches and the paper corpus live here, so that your folders stay as they are. The `kurt` command uses the same place.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Section("Corpus") {
                TextField("Paper site", text: $corpusURL, prompt: Text("https://news.snark.express"))
                Text("The site synced by Document › Sync the Corpus. Takes effect in new windows.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
    }
}

private struct ToolsSettings: View {
    @State private var tools: [JSON] = []
    @State private var loading = true

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if loading {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List {
                    ForEach(Array(tools.enumerated()), id: \.offset) { _, t in
                        HStack(alignment: .firstTextBaseline) {
                            Image(systemName: t["status"]["available"].isTrue ? "checkmark.circle.fill" : "circle")
                                .foregroundStyle(t["status"]["available"].isTrue ? Color.ok : Color.secondary)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(t["tool"]["name"].str).font(.headline)
                                if t["status"]["available"].isTrue {
                                    Text(t["status"]["version"].string ?? "installed").font(.caption).foregroundStyle(.secondary)
                                } else {
                                    Text(t["tool"]["install"].str).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                                }
                            }
                        }
                    }
                }
            }
            HStack {
                Text("Kurt looks for tools on the PATH of your login shell, in Homebrew, MacTeX and elan.")
                    .font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button("Look Again") { Task { await load(refresh: true) } }
            }
            .padding(12)
        }
        .task { await load(refresh: false) }
    }

    private func load(refresh: Bool) async {
        loading = true
        defer { loading = false }
        let any = Launcher.shared.workspaces.values.first { $0.engine != nil }
        if let w = any {
            tools = await w.tools(refresh: refresh)
        }
    }
}
