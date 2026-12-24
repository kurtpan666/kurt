import KurtKit
import SwiftUI

/// The desk: one input, what came into the library lately, and the atlas
/// faint behind it.
struct Desk: View {
    @Environment(Workspace.self) private var workspace
    @State private var model = OmniModel(commandsOnEmpty: false)

    var body: some View {
        ZStack {
            Color.paper.ignoresSafeArea()
            AtlasBackdrop()
                .opacity(0.55)
                .ignoresSafeArea()
            LinearGradient(colors: [Color.paper.opacity(0.0), Color.paper.opacity(0.85)], startPoint: .top, endPoint: .bottom)
                .allowsHitTesting(false)
            VStack(spacing: 26) {
                Spacer(minLength: 40)
                KurtMark(size: 56, blink: true)
                    .foregroundStyle(Color.ink)
                OmniField(model: model, placeholder: "Open a paper, ask a question, or start writing", large: true)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 14))
                    .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(Color.primary.opacity(0.1)))
                    .shadow(color: .black.opacity(0.08), radius: 18, y: 6)
                    .frame(maxWidth: 640)
                if workspace.recent.filter({ p in workspace.files.contains { $0.path == p } }).isEmpty && model.query.isEmpty {
                    HStack(spacing: 14) {
                        Starter(title: "Papers", text: papersText, symbol: "books.vertical") {
                            workspace.showPapers()
                        }
                        Starter(title: "Open the example", text: "A short paper with a true theorem, a false one and a proof by games.", symbol: "doc.text.magnifyingglass") {
                            Task { await workspace.openExample() }
                        }
                        Starter(title: "New paper", text: "A LaTeX file with the usual theorem environments.", symbol: "square.and.pencil") {
                            Task { await workspace.createFile("paper.tex") }
                        }
                        Starter(title: "Atlas", text: "\(workspace.status["kb"]["concepts"].int.map(String.init) ?? "All the") concepts of cryptography and complexity on one map.", symbol: "point.3.connected.trianglepath.dotted") {
                            workspace.showAtlas()
                        }
                    }
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 860)
                } else if model.query.isEmpty {
                    LatestPapers()
                        .frame(maxWidth: 640)
                }
                Spacer(minLength: 60)
            }
            .padding(.horizontal, 40)
        }
    }

    private var papersText: String {
        let papers = workspace.papers
        return papers.fromSite > 0
            ? "\(papers.fromSite.formatted()) papers from SNARK Express to search, read and cite."
            : "The papers of SNARK Express, to search, read and cite."
    }
}

/// What came into the library lately.
private struct LatestPapers: View {
    @Environment(Workspace.self) private var workspace
    @State private var hits: [PaperHit] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            if !hits.isEmpty {
                HStack {
                    SectionTitle("New in the library")
                    Spacer()
                    Button("All papers") { workspace.showPapers(narrowed: PaperFilter(order: .added)) }
                        .buttonStyle(.link)
                        .font(.caption)
                }
                ForEach(hits) { PaperRow(hit: $0) }
            }
        }
        .task(id: [workspace.papers.revision, workspace.papers.fromSite]) {
            guard workspace.papers.fromSite > 0, let engine = workspace.engine else { return }
            let r = try? await engine.get("/api/corpus/search", PaperFilter(order: .added).parameters(limit: 4))
            hits = (r?["hits"].array ?? []).map { PaperHit($0) }
        }
    }
}

private struct Starter: View {
    let title: String
    let text: String
    let symbol: String
    let action: () -> Void
    @State private var hover = false

    var body: some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 8) {
                Image(systemName: symbol)
                    .font(.system(size: 18))
                    .foregroundStyle(Color.kurtAccent)
                Text(title).font(.headline)
                Text(text)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(16)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Color.primary.opacity(hover ? 0.18 : 0.08)))
            .offset(y: hover ? -1 : 0)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { h in withAnimation(.easeOut(duration: 0.15)) { hover = h } }
    }
}
