import AppKit
import KurtKit
import SwiftUI

/// The library: its papers on the left, narrowed by words and filters, and
/// on the right the one that is open, or the library at a glance.
struct PapersScreen: View {
    let chosen: String?
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let papers = workspace.papers
        ListSplit {
            PaperList(papers: papers, chosen: chosen)
        } main: {
            if let chosen {
                ScrollView {
                    PaperPage(id: chosen)
                        .padding(.horizontal, 36)
                        .padding(.vertical, 30)
                        .frame(maxWidth: 820)
                        .frame(maxWidth: .infinity)
                }
                .id(chosen)
            } else {
                LibraryOverview(papers: papers)
            }
        }
        .background(Color.paper)
        .onAppear { workspace.document = papers }
        .onDisappear { if workspace.document === papers { workspace.document = nil } }
        .task { if !papers.loaded { await papers.load() } }
    }
}

/// A list beside what it opens, split where it was last dragged to.
private struct ListSplit<Side: View, Main: View>: View {
    @ViewBuilder let side: Side
    @ViewBuilder let main: Main
    @AppStorage("paperListWidth") private var width = 400.0
    @State private var before: Double?

    var body: some View {
        GeometryReader { g in
            let shown: Double = max(280, min(width, Double(g.size.width) - 340))
            HStack(spacing: 0) {
                side.frame(width: shown)
                Rectangle()
                    .fill(Color.rule)
                    .frame(width: 1)
                    .overlay {
                        Color.clear
                            .frame(width: 9)
                            .contentShape(Rectangle())
                            .onHover { inside in
                                if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
                            }
                            .gesture(
                                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                                    .onChanged { d in
                                        let from = before ?? shown
                                        before = from
                                        width = max(280, min(from + Double(d.translation.width), 620))
                                    }
                                    .onEnded { _ in before = nil }
                            )
                    }
                    .zIndex(1)
                main.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }
}

// MARK: - The list

private struct PaperList: View {
    let papers: PapersModel
    let chosen: String?
    @Environment(Workspace.self) private var workspace
    @FocusState private var searching: Bool

    var body: some View {
        VStack(spacing: 0) {
            search
            PaperFilters(papers: papers)
            order
            Divider()
            if papers.hits.isEmpty && papers.loaded {
                nothing
            } else {
                list
            }
        }
        .background(Color.paper)
        .onAppear { DispatchQueue.main.async { searching = true } }
        .onChange(of: papers.searches) { searching = true }
    }

    private var search: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField("Words, an author, a number or a link", text: Binding(get: { papers.filter.text }, set: { papers.type($0) }))
                .textFieldStyle(.plain)
                .font(.system(size: 14))
                .focused($searching)
                .onSubmit { workspace.choosePaper(papers.hits.contains { $0.id == chosen } ? chosen : papers.hits.first?.id) }
                .onKeyPress(.downArrow) { workspace.choosePaper(papers.step(1, from: chosen)); return .handled }
                .onKeyPress(.upArrow) { workspace.choosePaper(papers.step(-1, from: chosen)); return .handled }
                .onKeyPress(.escape) {
                    guard !papers.filter.text.isEmpty else { return .ignored }
                    papers.type("")
                    return .handled
                }
            if !papers.filter.text.isEmpty {
                Button { papers.type("") } label: { Image(systemName: "xmark.circle.fill") }
                    .buttonStyle(.plain)
                    .foregroundStyle(.tertiary)
                    .help("Clear the search")
            }
        }
        .padding(.horizontal, 14)
        .padding(.top, 12)
        .padding(.bottom, 9)
    }

    private var list: some View {
        ScrollViewReader { proxy in
            List(selection: Binding(get: { chosen }, set: { workspace.choosePaper($0) })) {
                ForEach(papers.hits) { hit in
                    PaperLine(hit: hit, snippet: !papers.filter.query.isEmpty)
                        .onAppear { if hit.id == papers.hits.last?.id { Task { await papers.loadMore() } } }
                }
            }
            .listStyle(.inset)
            .scrollContentBackground(.hidden)
            .contextMenu(forSelectionType: String.self) { ids in
                if let hit = papers.hits.first(where: { ids.contains($0.id) }) { menu(hit) }
            } primaryAction: { ids in
                if let hit = papers.hits.first(where: { ids.contains($0.id) }) {
                    Task { await workspace.openPDF(of: hit.paper, file: hit.file) }
                }
            }
            .onAppear { if let chosen { proxy.scrollTo(chosen, anchor: .center) } }
            .onChange(of: chosen) { if let chosen { proxy.scrollTo(chosen) } }
        }
    }

    @ViewBuilder
    private func menu(_ hit: PaperHit) -> some View {
        Button(hit.file == nil ? "Download the PDF" : "Open the PDF") { Task { await workspace.openPDF(of: hit.paper, file: hit.file) } }
        if let path = workspace.citable {
            Button("Cite in \(Paths.basename(path))") { Task { await workspace.cite(hit.id, in: path) } }
        }
        Button("Copy BibTeX") { Task { await workspace.copyBibTeX(hit.id) } }
        Divider()
        Button("Open Its Page") { workspace.openPage(of: hit.paper) }
        if let file = hit.file {
            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([workspace.url(file)]) }
        }
    }

    private var nothing: some View {
        VStack(spacing: 12) {
            Spacer()
            if let failure = papers.failure {
                Text(failure).foregroundStyle(.secondary)
            } else if Paths.isPaperReference(papers.filter.query) {
                let q = papers.filter.query
                Text("This paper is not in the library.").foregroundStyle(.secondary)
                Button("Download \(q)") { Task { await workspace.fetchPaper(q) } }
            } else {
                Text(papers.count == 0 ? "The library is empty." : "No paper matches.").foregroundStyle(.secondary)
                if papers.filter.narrowed {
                    Button("Search all papers") { papers.narrow { $0 = PaperFilter(text: $0.text) } }
                }
            }
            Spacer()
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, 24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// How many papers the list has, and in what order.
    private var order: some View {
        let f = papers.filter
        let all = "\(papers.count.formatted()) papers"
        return HStack(spacing: 8) {
            Text(papers.total == papers.count || !papers.loaded ? all : "\(papers.total.formatted()) of \(all)").monospacedDigit()
            Spacer(minLength: 6)
            Menu {
                Picker("Order", selection: Binding(get: { f.sorting }, set: { order in papers.narrow { $0.order = order } })) {
                    ForEach(PaperFilter.Order.allCases.filter { $0 != .relevance || !f.query.isEmpty }) { Text($0.label).tag($0) }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            } label: {
                Text(f.sorting.label)
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .help("The order of the list")
        }
        .font(.callout)
        .foregroundStyle(.secondary)
        .padding(.horizontal, 14)
        .padding(.bottom, 8)
    }
}

/// When the library was last brought up to date; a click does it now.
struct SyncButton: View {
    let papers: PapersModel

    var body: some View {
        Button { Task { await papers.sync() } } label: {
            HStack(spacing: 5) {
                if papers.syncing {
                    ProgressView().controlSize(.mini)
                } else {
                    Image(systemName: papers.problem == nil ? "arrow.triangle.2.circlepath" : "exclamationmark.triangle")
                }
                Text(papers.standing).lineLimit(1)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(papers.syncing)
        .help(papers.problem ?? "Ask \(papers.site) for new papers")
    }
}

// MARK: - Filters

/// One way to narrow the list, with how many papers it would leave.
private struct Facet: Identifiable {
    let id: String
    let name: String
    var detail = ""
    var also: [String] = []
    let count: Int
}

private struct PaperFilters: View {
    let papers: PapersModel

    var body: some View {
        let f = papers.filter
        let counts = papers.facets
        FlowLayout(spacing: 6) {
            FacetButton(title: "Tag", value: f.tag, items: counts["tags"].array.map { t in
                Facet(id: t["name"].str, name: t["name"].str, detail: t["label"].str, also: t["aliases"].strings, count: t["count"].int ?? 0)
            }) { v in papers.narrow { $0.tag = v } }
            FacetButton(title: "Venue", value: f.venue, items: counts["venues"].array.map { v in
                Facet(id: v["name"].str, name: v["name"].str, count: v["count"].int ?? 0)
            }) { v in papers.narrow { $0.venue = v } }
            FacetButton(title: "Year", value: f.year, items: named(counts["years"])) { v in papers.narrow { $0.year = v } }
            FacetButton(title: "Show", value: f.show.map { id in named(counts["show"]).first { $0.id == id }?.name ?? id }, items: named(counts["show"])) { v in
                papers.narrow { $0.show = v }
            }
            if let author = f.author {
                FacetButton(title: author, value: author, items: []) { _ in papers.narrow { $0.author = nil } }
            }
            if let topic = f.topic {
                FacetButton(title: topic.name, value: topic.name, items: []) { _ in papers.narrow { $0.topic = nil } }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 14)
        .padding(.bottom, 9)
    }

    private func named(_ list: JSON) -> [Facet] {
        list.array.map { Facet(id: $0["id"].str, name: $0["name"].str, count: $0["count"].int ?? 0) }
    }
}

/// A filter: closed, it says what the list is narrowed to; open, it offers
/// what the list can be narrowed to.
private struct FacetButton: View {
    let title: String
    let value: String?
    let items: [Facet]
    let choose: (String?) -> Void
    @State private var open = false

    var body: some View {
        HStack(spacing: 5) {
            Button { if !items.isEmpty { open = true } } label: {
                HStack(spacing: 4) {
                    Text(value ?? title).lineLimit(1)
                    if value == nil { Image(systemName: "chevron.down").font(.system(size: 8, weight: .bold)).opacity(0.5) }
                }
                .contentShape(Rectangle())
            }
            if value != nil {
                Button { choose(nil) } label: { Image(systemName: "xmark").font(.system(size: 8.5, weight: .bold)).contentShape(Rectangle()) }
                    .help("Do not narrow to this")
            }
        }
        .buttonStyle(.plain)
        .font(.callout)
        .fixedSize()
        .foregroundStyle(value == nil ? Color.ink2 : Color.kurtAccent)
        .padding(.horizontal, 9)
        .padding(.vertical, 3)
        .background(Capsule().fill(value == nil ? Color.paper2 : Color.accentSoft))
        .overlay(Capsule().strokeBorder(value == nil ? Color.rule : Color.kurtAccent.opacity(0.3)))
        .popover(isPresented: $open, arrowEdge: .bottom) {
            FacetPicker(title: title, value: value, items: items) { v in
                open = false
                choose(v)
            }
        }
    }
}

private struct FacetPicker: View {
    let title: String
    let value: String?
    let items: [Facet]
    let choose: (String?) -> Void
    @State private var typed = ""
    @FocusState private var typing: Bool

    var body: some View {
        let list = matching
        VStack(spacing: 0) {
            if items.count > 12 {
                TextField("\(title)…", text: $typed)
                    .textFieldStyle(.plain)
                    .focused($typing)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    .onSubmit { if let first = list.first { choose(first.id) } }
                    .onAppear { typing = true }
                Divider()
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(list) { item in FacetRow(item: item, chosen: item.name == value) { choose(item.name == value ? nil : item.id) } }
                }
                .padding(5)
            }
            .frame(height: min(340, CGFloat(list.reduce(0) { $0 + ($1.detail.isEmpty ? 26 : 41) }) + 10))
            if list.isEmpty { Text("None").foregroundStyle(.secondary).padding(.bottom, 10) }
        }
        .frame(width: 280)
    }

    private var matching: [Facet] {
        let q = typed.trimmingCharacters(in: .whitespaces).lowercased()
        guard !q.isEmpty else { return items }
        let starts = items.filter { $0.name.lowercased().hasPrefix(q) }
        let rest = items.filter { x in
            !x.name.lowercased().hasPrefix(q) && ([x.name, x.detail] + x.also).contains { $0.lowercased().contains(q) }
        }
        return starts + rest
    }
}

private struct FacetRow: View {
    let item: Facet
    let chosen: Bool
    let action: () -> Void
    @State private var hover = false

    var body: some View {
        Button(action: action) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Image(systemName: "checkmark").font(.system(size: 9, weight: .bold)).opacity(chosen ? 1 : 0)
                VStack(alignment: .leading, spacing: 1) {
                    Text(item.name).lineLimit(1)
                    if !item.detail.isEmpty { Text(item.detail).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
                }
                Spacer(minLength: 6)
                Text("\(item.count)").font(.caption).monospacedDigit().foregroundStyle(.secondary)
            }
            .padding(.horizontal, 6)
            .padding(.vertical, 4)
            .background(RoundedRectangle(cornerRadius: 5).fill(hover ? Color.accentSoft : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .help(item.detail)
    }
}

// MARK: - At a glance

/// The library when no paper is open: what is broken, what nobody has
/// answered, and the fields its papers are about.
private struct LibraryOverview: View {
    let papers: PapersModel
    @Environment(Workspace.self) private var workspace
    @State private var problems: JSON = .null

    var body: some View {
        let broken = problems["broken"].array
        let questions = problems["concerns"].array
        ScrollView {
            VStack(alignment: .leading, spacing: 26) {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(alignment: .firstTextBaseline) {
                        Text(papers.filter.tag ?? "Papers").font(Fonts.serif(30, weight: .semibold)).foregroundStyle(Color.ink)
                        Spacer(minLength: 12)
                        SyncButton(papers: papers).font(.callout).foregroundStyle(.secondary)
                    }
                    Text(about).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    if let problem = papers.problem {
                        Label(problem, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(Color.warn).textSelection(.enabled)
                    }
                }
                if !broken.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        SectionTitle("Broken, not repaired")
                        ForEach(broken.prefix(6).map { PaperHit(paper: $0) }) { PaperRow(hit: $0) }
                        if broken.count > 6 {
                            Button("All \(broken.count)") { papers.narrow { $0.show = "broken" } }.buttonStyle(.link)
                        }
                    }
                }
                if !questions.isEmpty {
                    VStack(alignment: .leading, spacing: 12) {
                        SectionTitle("Questions nobody has answered")
                        ForEach(Array(questions.prefix(8).enumerated()), id: \.offset) { _, x in
                            ConcernRow(concern: x["concern"], paper: x["paper"])
                        }
                        if questions.count > 8 {
                            Button("All papers with open questions") { papers.narrow { $0.show = "questioned" } }.buttonStyle(.link)
                        }
                    }
                }
                counted("What they are about", papers.facets["tags"].array.filter { $0["name"].string != papers.filter.tag }.prefix(28)) { tag in
                    papers.narrow { $0.tag = tag }
                }
                counted("Where they appeared", papers.facets["venues"].array.filter { $0["name"].string != papers.filter.venue }.prefix(16)) { venue in
                    papers.narrow { $0.venue = venue }
                }
            }
            .padding(.horizontal, 36)
            .padding(.vertical, 30)
            .frame(maxWidth: 820, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .task(id: "\(papers.revision) \(papers.filter.tag ?? "")") {
            if let r = try? await workspace.engine?.get("/api/corpus/open", ["tag": papers.filter.tag]) { problems = r }
        }
    }

    private var about: String {
        if papers.fromSite == 0 {
            return "The \(papers.count.formatted()) publications of Kurt's knowledge base. Those of \(papers.site) come with the first sync."
        }
        let others = papers.count - papers.fromSite
        return "\(papers.fromSite.formatted()) papers from \(URL(string: papers.site)?.host() ?? papers.site)"
            + (others > 0 ? ", and \(others.formatted()) publications of Kurt's knowledge base." : ".")
    }

    @ViewBuilder
    private func counted(_ title: String, _ list: ArraySlice<JSON>, choose: @escaping (String) -> Void) -> some View {
        if !list.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                SectionTitle(title)
                Chips(items: list.map { ChipItem(id: $0["name"].str, label: "\($0["name"].str)  \($0["count"].int ?? 0)", help: $0["label"].str) }, action: choose)
            }
        }
    }
}
