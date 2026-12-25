import AppKit
import KurtKit
import SwiftUI

/// Kurt's access to Claude, the same in all windows. The engine keeps a key
/// in memory only. It lies in the keychain, which may ask the person before
/// it gives it out: nothing is fetched from there until Claude is needed.
@MainActor
@Observable
final class ClaudeAccount {
    static let shared = ClaudeAccount()

    /// What the engine has: `access`, `explains`, `reads` and `questions`.
    private(set) var state: JSON = .null
    /// Whether the person gave Kurt a key to keep.
    private(set) var hasKey = UserDefaults.standard.bool(forKey: "claudeKey")
    @ObservationIgnored private var handing: Task<Void, Never>?

    var account: String? { ClaudeText.account(state["access"]) }
    var ready: Bool { account != nil }
    private var usesKey: Bool { state["access"]["kind"].string == "key" }
    /// The keychain did not give out the key that was kept.
    var keyIsLocked: Bool { hasKey && !state.isNull && !usesKey }

    /// Any window's engine will do.
    private var engine: Engine? {
        for w in Launcher.shared.workspaces.values {
            if let engine = w.engine { return engine }
        }
        return nil
    }

    /// Looks for access: a login may have been made since, or have ended.
    func refresh() async {
        guard let engine else { return }
        await handOver(to: engine)
        if let s = try? await engine.get("/api/claude") { state = s }
    }

    /// Tells the engine, once, what the person settled before.
    private func handOver(to engine: Engine) async {
        if let handing { return await handing.value }
        let kept = hasKey
        let asks = asked
        let task = Task {
            var body: [String: JSON] = [:]
            if kept, let key = await Task.detached(operation: { Secret.claude.read() }).value { body["key"] = .string(key) }
            if let asks { body["questions"] = .bool(asks) }
            if !body.isEmpty { _ = try? await engine.json("PUT", "/api/claude", body: .object(body)) }
        }
        handing = task
        await task.value
    }

    /// Asks the keychain once more.
    func unlock() async {
        handing = nil
        await refresh()
    }

    /// Whether Anthropic accepts what Kurt has. Costs nothing.
    func check() async throws {
        guard let engine else { return }
        _ = try await engine.post("/api/claude/check")
    }

    /// Takes a key, if Anthropic accepts it, and keeps it.
    func use(key: String) async throws {
        guard let engine else { return }
        let key = key.trimmingCharacters(in: .whitespacesAndNewlines)
        try await put(["key": .string(key)], into: engine)
        do {
            try await check()
            try await Task.detached { try Secret.claude.write(key) }.value
            keep(true)
        } catch {
            try? await put(["key": ""], into: engine)
            throw error
        }
    }

    func forgetKey() async {
        await Task.detached { Secret.claude.forget() }.value
        keep(false)
        if let engine { try? await put(["key": ""], into: engine) }
    }

    private func put(_ body: JSON, into engine: Engine) async throws {
        state = try await engine.json("PUT", "/api/claude", body: body)
    }

    private func keep(_ kept: Bool) {
        hasKey = kept
        UserDefaults.standard.set(kept, forKey: "claudeKey")
    }

    // MARK: - Questions that Kurt cannot read

    /// Whether the person lets Claude read them; nil if they did not say.
    private var asked: Bool? { UserDefaults.standard.object(forKey: "claudeQuestions") as? Bool }

    /// Whether they go to Claude, as far as is known now.
    var asksQuestions: Bool { state["questions"].isTrue }

    func letAsk(_ allowed: Bool) async {
        UserDefaults.standard.set(allowed, forKey: "claudeQuestions")
        if let engine { try? await put(["questions": .bool(allowed)], into: engine) }
    }

    /// Whether a question may go to Claude. A key that was kept for
    /// explanations is not taken out for that, unless the person said so.
    func readsQuestions() async -> Bool {
        guard asked ?? !hasKey else { return false }
        await refresh()
        return asksQuestions
    }
}

/// How to give Kurt access to Claude: with the login that Anthropic's own
/// tool makes, or with a key.
struct ClaudeAccessForm: View {
    @State private var busy = false
    @State private var problem: String?
    private let claude = ClaudeAccount.shared

    private static let tool = URL(string: "https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart")!

    var body: some View {
        if claude.keyIsLocked {
            LabeledContent("The keychain did not give Kurt your key") {
                Button("Ask It Again") { Task { await claude.unlock() } }
            }
        }
        LabeledContent {
            HStack(spacing: 6) {
                Text("ant auth login").font(.system(.body, design: .monospaced)).textSelection(.enabled)
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString("ant auth login", forType: .string)
                } label: { Image(systemName: "doc.on.doc") }
                    .buttonStyle(.borderless)
                    .help("Copy")
                Button("Look Again", action: look).disabled(busy)
            }
        } label: {
            Text("Sign in, in Terminal")
            HStack(spacing: 4) {
                Text("with Anthropic's own tool.")
                Link("How to get it", destination: Self.tool)
            }
            .font(.caption)
        }
        if let problem { Text(problem).font(.callout).foregroundStyle(Color.bad) }
        ClaudeKeyField(label: "Or give Kurt an API key")
    }

    private func look() {
        busy = true
        problem = nil
        Task {
            await claude.refresh()
            if !claude.ready { problem = "Kurt finds no login yet." }
            busy = false
        }
    }
}

/// Takes an API key. It is tried before it is kept.
struct ClaudeKeyField: View {
    let label: String
    @State private var key = ""
    @State private var busy = false
    @State private var problem: String?

    private static let keys = URL(string: "https://platform.claude.com/keys/api-keys")!

    var body: some View {
        LabeledContent {
            HStack(spacing: 6) {
                SecureField("API key", text: $key, prompt: Text("sk-ant-…"))
                    .labelsHidden()
                    .textFieldStyle(.roundedBorder)
                    .onSubmit { use() }
                if busy { ProgressView().controlSize(.small) }
                Button("Use", action: use).disabled(busy || key.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            .frame(width: 250)
        } label: {
            Text(label)
            HStack(spacing: 4) {
                Text("It stays in your keychain.")
                Link("Where to get one", destination: Self.keys)
            }
            .font(.caption)
        }
        if let problem { Text(problem).font(.callout).foregroundStyle(Color.bad) }
    }

    private func use() {
        guard !busy, !key.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        busy = true
        problem = nil
        Task {
            do {
                try await ClaudeAccount.shared.use(key: key)
                key = ""
            } catch {
                problem = ClaudeText.sentence(error.localizedDescription)
            }
            busy = false
        }
    }
}

/// Settings: what Claude may do for Kurt, and on whose account.
struct ClaudeSettings: View {
    @State private var checking = false
    @State private var answer: (works: Bool, text: String)?
    private let claude = ClaudeAccount.shared

    var body: some View {
        Form {
            Section {
                Text("Kurt works without Claude, and sends nothing to Anthropic by itself. Claude can write out the main proof of a paper: with the paper open, choose Document › Explain the main proof with Claude. Kurt then says what is sent and what it costs, and asks before it does so.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            Section("Account at Anthropic") {
                if let account = claude.account {
                    LabeledContent("Paid by") {
                        HStack(spacing: 8) {
                            Text(account)
                            Button("Check", action: check).disabled(checking)
                        }
                    }
                    if let answer { Text(answer.text).font(.callout).foregroundStyle(answer.works ? Color.ok : Color.bad).textSelection(.enabled) }
                    if claude.hasKey {
                        LabeledContent("The key in your keychain") { Button("Remove") { Task { await claude.forgetKey() } } }
                    } else {
                        ClaudeKeyField(label: "Use an API key instead")
                    }
                } else {
                    ClaudeAccessForm()
                }
            }
            Section("Questions") {
                Toggle("Let Claude read questions that Kurt cannot", isOn: asks).disabled(!claude.ready)
                Text("Only the question goes to Anthropic. Claude puts it into Kurt's terms; the answer is derived and checked by Kurt as always.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .task { await claude.refresh() }
        .onChange(of: claude.account) { answer = nil }
    }

    private var asks: Binding<Bool> {
        Binding(get: { claude.asksQuestions }, set: { on in Task { await claude.letAsk(on) } })
    }

    private func check() {
        checking = true
        answer = nil
        Task {
            do {
                try await claude.check()
                answer = (true, "Anthropic accepts it.")
            } catch {
                answer = (false, ClaudeText.sentence(error.localizedDescription))
            }
            checking = false
        }
    }
}
