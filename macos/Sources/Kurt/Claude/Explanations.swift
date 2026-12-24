import AppKit
import KurtKit
import SwiftUI

/// The explanation of a paper's main proof that Claude is writing. The
/// person asked for it and pays for it, so it goes on when its window is
/// closed: this keeps the engine that works on it.
@MainActor
@Observable
final class Explanation {
    /// What the person wishes.
    struct Wish {
        let audience: Audience
        let language: String
        let focus: String
        /// The most that they agreed to pay, in US dollars.
        var most: Double?
    }

    let folder: URL
    /// The paper, by its path in the folder.
    let paper: String
    let wish: Wish
    @ObservationIgnored fileprivate let engine: Engine
    fileprivate(set) var state: JSON

    fileprivate init(folder: URL, paper: String, wish: Wish, engine: Engine, state: JSON) {
        self.folder = folder
        self.paper = paper
        self.wish = wish
        self.engine = engine
        self.state = state
    }

    var name: String { Paths.basename(paper) }
    var goesOn: Bool { state["running"].isTrue }
    var stopping: Bool { state["stopping"].isTrue }
    var seconds: Int { state["seconds"].int ?? 0 }

    /// Ends it as soon as possible. What Claude did until then is paid for.
    func stop() {
        Task { if let s = try? await engine.post("/api/explain/stop") { state = s } }
    }
}

/// The explanations that Claude is writing, at most one for each folder.
@MainActor
@Observable
final class Explanations {
    static let shared = Explanations()

    private(set) var running: [Explanation] = []
    /// Those that came to an end while no window showed their folder.
    @ObservationIgnored private var untold: [Explanation] = []

    func running(in folder: URL) -> Explanation? { running.first { $0.folder == folder } }

    /// A folder whose window has something to tell, once there is one.
    var folder: URL? { untold.first?.folder }

    func begin(_ paper: String, _ wish: Explanation.Wish, in w: Workspace) async throws {
        guard let engine = w.engine else { return }
        if let other = running(in: w.folder) { throw EngineError(status: 0, message: "Claude is still explaining “\(other.name)”.") }
        let state = try await engine.post("/api/explain/start", [
            "path": .string(paper),
            "level": .string(wish.audience.rawValue),
            "language": .string(wish.language),
            "focus": .string(wish.focus),
            "most": wish.most.map(JSON.number) ?? .null,
        ])
        let e = Explanation(folder: w.folder, paper: paper, wish: wish, engine: engine, state: state)
        running.append(e)
        Task { await follow(e) }
    }

    private func follow(_ e: Explanation) async {
        while e.goesOn {
            try? await Task.sleep(nanoseconds: 500_000_000)
            if let s = try? await e.engine.get("/api/explain/state"), s != e.state { e.state = s }
        }
        running.removeAll { $0 === e }
        if !NSApp.isActive { NSApp.requestUserAttention(.informationalRequest) }
        if let w = Launcher.shared.window(of: e.folder) { await tell(e, in: w) } else { untold.append(e) }
    }

    /// Tells in a new window what came to an end before there was one.
    func tellRest(in w: Workspace) async {
        let mine = untold.filter { $0.folder == w.folder }
        untold.removeAll { $0.folder == w.folder }
        for e in mine { await tell(e, in: w) }
    }

    private func tell(_ e: Explanation, in w: Workspace) async {
        let s = e.state
        if let path = s["result"]["path"].string {
            await w.refreshFiles()
            let beside: Goal? = Paths.kind(e.paper) == .pdf ? .beside(e.paper) : nil
            w.announce("“\(e.name)” is explained: \(ClaudeText.outcome(s))", choices: [Toast.Choice(label: "Open") { [weak w] in w?.open(path, at: beside) }])
        } else if let most = s["dearer"]["most"].double {
            _ = w.offer("“\(e.name)” is longer than Kurt thought: explaining it can cost up to \(ClaudeText.dollars(most)). Nothing is spent yet.", [
                Toast.Choice(label: "Go On") { [weak w] in Task { if let w { await self.again(e, most: most, in: w) } } },
                Toast.Choice(label: "Leave It") {},
            ])
        } else if s["stopped"].isTrue {
            w.toast(ClaudeText.failure(["error": "the explanation was stopped", "bill": s["bill"]]))
        } else {
            w.announce(ClaudeText.failure(s), .error)
        }
    }

    private func again(_ e: Explanation, most: Double, in w: Workspace) async {
        var wish = e.wish
        wish.most = most
        do { try await begin(e.paper, wish, in: w) } catch { w.fail(error) }
    }

    /// Whether Kurt may quit, which ends what Claude is doing.
    func mayQuit() -> Bool {
        guard let e = running.first else { return true }
        let alert = NSAlert()
        alert.messageText = "Claude is still explaining “\(e.name)”."
        alert.informativeText = "If you quit now, there will be no explanation, and what Claude did so far is paid for all the same."
        alert.addButton(withTitle: "Keep Kurt Open")
        alert.addButton(withTitle: "Quit")
        return alert.runModal() == .alertSecondButtonReturn
    }
}

/// A paper to be explained, if the person agrees.
struct ExplanationRequest: Identifiable {
    let id = UUID()
    let paper: String
}

extension Workspace {
    /// Has the main proof of a paper explained by Claude, once the person has
    /// seen what is sent for that and what it costs.
    func explainProof(of paper: String) {
        if let other = Explanations.shared.running(in: folder) {
            toast("Claude is still explaining “\(other.name)”.")
            return
        }
        // One sheet has to go before the next one comes.
        let wait = paletteShown
        paletteShown = false
        Task {
            // What is sent is what is on disk.
            if let open = document as? DocumentModel, open.path == paper { await open.buffer?.save() }
            if wait { try? await Task.sleep(nanoseconds: 400_000_000) }
            request = ExplanationRequest(paper: paper)
        }
    }
}

/// Before Claude explains a proof: for whom and in what language, what is
/// sent, on whose account, and what it costs.
struct ExplanationSheet: View {
    let paper: String
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @AppStorage("explainFor") private var audience = Audience.graduate
    @AppStorage("explainIn") private var language = Tongue.english.id
    @State private var focus = ""
    @State private var plan: JSON = .null
    @State private var problem: String?
    @State private var asking = false
    private let claude = ClaudeAccount.shared
    private let tongues = Tongue.known(Locale.preferredLanguages)

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 6) {
                Text("Explain the main proof").font(Fonts.serif(24, weight: .semibold))
                Text("Claude reads “\(name)” and writes out how its main proof goes and why, with links back to the paper. Then it checks its own text against the paper.")
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 24)
            .padding(.top, 22)
            Form {
                wishes
                if claude.ready {
                    terms
                } else if !claude.state.isNull {
                    Section("Kurt has no access to Claude yet") { ClaudeAccessForm() }
                }
            }
            .formStyle(.grouped)
            .scrollDisabled(true)
            .scrollContentBackground(.hidden)
            .fixedSize(horizontal: false, vertical: true)
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                if let trouble {
                    Label(trouble, systemImage: "exclamationmark.triangle").foregroundStyle(Color.bad)
                } else {
                    Text("A model writes it and nobody checks it: where it differs from the paper, trust the paper.").foregroundStyle(.secondary)
                }
                Spacer(minLength: 12)
                Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Explain", action: begin)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!claude.ready || plan.isNull || trouble != nil || asking)
            }
            .font(.callout)
            .padding(.horizontal, 24)
            .padding(.bottom, 20)
        }
        .frame(width: 580)
        .task {
            await claude.refresh()
            do { plan = try await workspace.engine?.post("/api/explain/plan", ["path": .string(paper)]) ?? .null } catch { problem = error.localizedDescription }
        }
    }

    /// The main file of the document, when another one of its files is open.
    private var name: String { Paths.basename(plan["path"].string ?? paper) }

    private var trouble: String? { (problem ?? plan["problem"].string).map(ClaudeText.sentence) }

    private var wishes: some View {
        Section {
            Picker("Written for", selection: $audience) {
                ForEach(Audience.allCases) { Text($0.label).tag($0) }
            }
            if tongues.count > 1 {
                Picker("Language", selection: tongue) {
                    ForEach(tongues) { Text($0.name).tag($0.id) }
                }
            }
            TextField("Dwell on", text: $focus, prompt: Text("a step, a lemma or an idea, if you like"))
        }
    }

    /// What was chosen last may be gone from the languages of this Mac.
    private var tongue: Binding<String> {
        Binding(get: { tongues.contains { $0.id == language } ? language : Tongue.english.id }, set: { language = $0 })
    }

    private var terms: some View {
        Section {
            LabeledContent {
                Text(plan.isNull ? "" : ClaudeText.sent(plan["sent"]))
            } label: {
                Text("Goes to Anthropic, twice")
                Text("To be explained, and to check the explanation. They keep what they receive for 30 days.").font(.caption)
            }
            LabeledContent("Paid by", value: claude.account ?? "")
            LabeledContent {
                Text(plan.isNull ? "" : ClaudeText.price(plan["estimate"]))
            } label: {
                Text("Cost")
                Text("More only if a safeguard stops the model halfway, and another one of Anthropic's does that part again.").font(.caption)
            }
        }
    }

    private func begin() {
        asking = true
        let wish = Explanation.Wish(audience: audience, language: tongue.wrappedValue, focus: focus, most: plan["estimate"]["most"].double)
        Task {
            do {
                try await Explanations.shared.begin(paper, wish, in: workspace)
                dismiss()
            } catch {
                problem = error.localizedDescription
            }
            asking = false
        }
    }
}

/// In the toolbar: that Claude is at work, and how far it is.
struct ExplanationActivity: View {
    let explanation: Explanation
    @State private var shown = false

    var body: some View {
        Button { shown.toggle() } label: {
            Label { Text("Explaining") } icon: { ProgressView().controlSize(.small) }
        }
        .help("Explaining “\(explanation.name)”: \(ClaudeText.progress(explanation.state))")
        .popover(isPresented: $shown, arrowEdge: .bottom) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Explaining “\(explanation.name)”").font(.headline).lineLimit(2)
                HStack(alignment: .firstTextBaseline) {
                    Text(ClaudeText.progress(explanation.state))
                    Spacer()
                    Text(ClaudeText.time(explanation.seconds)).monospacedDigit()
                }
                .foregroundStyle(.secondary)
                Text("This takes some minutes. You can go on with your work, and even close the window.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button("Stop") { explanation.stop() }.disabled(explanation.stopping)
                }
            }
            .padding(16)
            .frame(width: 340)
        }
        .task {
            // It opens once by itself, to show where to look.
            guard explanation.seconds < 3 else { return }
            try? await Task.sleep(nanoseconds: 700_000_000)
            shown = true
        }
    }
}
