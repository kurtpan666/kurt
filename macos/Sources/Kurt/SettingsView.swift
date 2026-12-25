import AppKit
import KurtKit
import SwiftUI

/// Kurt's settings: where it keeps its data, the site its papers come
/// from, the tools it found on this Mac, and what Claude may do for it.
struct SettingsView: View {
    var body: some View {
        TabView {
            GeneralSettings()
                .tabItem { Label("General", systemImage: "gearshape") }
            ToolsSettings()
                .tabItem { Label("Tools", systemImage: "hammer") }
            ClaudeSettings()
                .tabItem { Label("Claude", systemImage: "sparkles") }
        }
        .frame(width: 560, height: 480)
    }
}

private struct GeneralSettings: View {
    @AppStorage("corpusURL") private var corpusURL = ""
    @AppStorage("syncPapers") private var syncPapers = true
    @State private var forgotten = false

    /// The library is the same in every window; any of them can tell.
    private var papers: PapersModel? { Launcher.shared.workspaces.values.first { $0.engine != nil }?.papers }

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
                Text("Builds, analysis caches and the library of papers live here, so that your folders stay as they are. The `kurt` command uses the same place.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Section("Papers") {
                TextField("Site", text: $corpusURL, prompt: Text("https://news.snark.express"))
                Toggle("Look for new papers automatically", isOn: $syncPapers)
                if let papers {
                    LabeledContent("\(papers.count.formatted()) papers") { SyncButton(papers: papers) }
                }
                Text("Kurt asks the site for its list of papers when it is opened, at most every six hours, and for the comments on a paper when you open its page. It sends nothing about you or your files. Another site takes effect in new windows.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                LabeledContent("Sites visited for papers") {
                    Button("Forget Them") {
                        PaperBrowser.forgetSites()
                        forgotten = true
                    }
                    .disabled(forgotten)
                }
                Text("Some sites, such as ePrint, give papers to a person in a browser but not to a program. Kurt shows them in a window of its own, and like a browser remembers that they have seen you.")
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
