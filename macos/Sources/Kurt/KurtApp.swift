import KurtKit
import SwiftUI

@main
struct KurtApp: App {
    @State private var status = "Opening…"

    var body: some Scene {
        WindowGroup {
            Text(status)
                .font(.system(.body, design: .monospaced))
                .padding(40)
                .frame(minWidth: 600, minHeight: 400)
                .task {
                    ShellEnvironment.adoptLoginPath()
                    do {
                        let engine = try await Engine.open(workspace: Engine.defaultDataDirectory.appendingPathComponent("desk"))
                        let s = try await engine.get("/api/status")
                        status = s.text(pretty: true)
                    } catch {
                        status = error.localizedDescription
                    }
                }
        }
    }
}
