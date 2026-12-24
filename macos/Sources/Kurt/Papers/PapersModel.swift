import AppKit
import KurtKit
import Observation
import SwiftUI

/// A paper of a list: the engine's record of it, where the search words
/// occur, and its PDF when the folder has it.
struct PaperHit: Identifiable, Equatable {
    let id: String
    let paper: JSON
    let snippet: String
    var file: String?

    init(_ hit: JSON) {
        let p = hit["paper"]
        id = p["id"].str
        paper = p
        snippet = hit["snippet"].str
        file = hit["file"].string
    }

    init(paper: JSON) { self.init(["paper": paper]) }
}

/// The library: the papers of SNARK Express and of other sources, narrowed
/// by a filter and read a page at a time. Each window has one, so that a
/// search is still there on the way back from a paper.
@MainActor
@Observable
final class PapersModel {
    @ObservationIgnored weak var workspace: Workspace?

    // MARK: The list

    private(set) var filter = PaperFilter()
    private(set) var hits: [PaperHit] = []
    private(set) var total = 0
    /// How many papers each further filter would leave.
    private(set) var facets: JSON = .null
    private(set) var loading = false
    private(set) var loaded = false
    private(set) var failure: String?
    /// The paper open last, to come back to.
    @ObservationIgnored var last: String?
    /// Raised to put the cursor into the search field.
    var searches = 0

    // MARK: The library as a whole

    private(set) var stats: JSON = .null
    private(set) var syncing = false
    /// What went wrong the last time the site was asked.
    private(set) var problem: String?
    /// Raised when papers change, so that what shows them is read again.
    private(set) var revision = 0

    @ObservationIgnored private var details: [String: JSON] = [:]
    @ObservationIgnored private var turn = 0
    /// The filter that the list was read for.
    @ObservationIgnored private var answered: PaperFilter?
    @ObservationIgnored private let soon = Debouncer(milliseconds: 90)
    private static let page = 100

    var count: Int { stats["stats"]["papers"].int ?? 0 }
    /// How many of them come from SNARK Express.
    var fromSite: Int { stats["from_site"].int ?? 0 }
    var site: String { stats["default_url"].str }

    /// "Synced 3 hours ago", or what is the matter.
    var standing: String {
        if syncing { return "Asking for new papers…" }
        if problem != nil { return "The last sync failed" }
        return stats["last_good"].string.map { "Synced \(When.ago($0))" } ?? "Not synced yet"
    }

    // MARK: - Narrowing

    func narrow(_ change: (inout PaperFilter) -> Void) {
        var next = filter
        change(&next)
        guard next != filter else { return }
        filter = next
        Task { await load() }
    }

    /// What is typed in the search field: read once the typing pauses.
    func type(_ text: String) {
        guard text != filter.text else { return }
        filter.text = text
        soon.call { [weak self] in await self?.load() }
    }

    func load() async {
        guard let engine = workspace?.engine else { return }
        turn += 1
        let mine = turn
        let asked = filter
        // Read again, the list stays as long as it was.
        let limit = asked == answered ? min(max(Self.page, hits.count), 500) : Self.page
        loading = true
        do {
            let r = try await engine.get("/api/corpus/search", asked.parameters(limit: limit, facets: true))
            guard mine == turn else { return }
            answered = asked
            hits = r["hits"].array.map { PaperHit($0) }
            total = r["total"].int ?? hits.count
            facets = r["facets"]
            failure = nil
        } catch {
            guard mine == turn else { return }
            failure = error.localizedDescription
        }
        loaded = true
        loading = false
    }

    func loadMore() async {
        guard let engine = workspace?.engine, !loading, hits.count < total else { return }
        let mine = turn
        loading = true
        let r = try? await engine.get("/api/corpus/search", filter.parameters(limit: Self.page, offset: hits.count))
        guard mine == turn else { return }
        let known = Set(hits.map { $0.id })
        hits += (r?["hits"].array ?? []).map { PaperHit($0) }.filter { !known.contains($0.id) }
        loading = false
    }

    /// The paper `by` places further down the list than the one open.
    func step(_ by: Int, from id: String?) -> String? {
        guard !hits.isEmpty else { return nil }
        guard let id, let i = hits.firstIndex(where: { $0.id == id }) else { return hits[0].id }
        return hits[min(max(0, i + by), hits.count - 1)].id
    }

    // MARK: - One paper

    /// What is at hand about a paper, to show while the rest is read.
    func known(_ id: String) -> JSON? {
        if let d = details[id] { return d }
        guard let h = hits.first(where: { $0.id == id }) else { return nil }
        return ["paper": h.paper, "file": .from(h.file)]
    }

    /// Everything about a paper: its record, what the knowledge base takes
    /// from it, the questions about it, the papers near it.
    func detail(_ id: String) async throws -> JSON {
        guard let engine = workspace?.engine else { return .null }
        let r = try await engine.get("/api/corpus/paper", ["id": id])
        if details.count > 200 { details = [:] }
        details[id] = r
        return r
    }

    /// Notes the PDF of a paper once it is in the folder.
    func got(_ id: String, file: String) {
        details[id] = nil
        if let i = hits.firstIndex(where: { $0.id == id }) { hits[i].file = file }
        revision += 1
    }

    // MARK: - Keeping up with the site

    func refresh() async {
        guard let engine = workspace?.engine else { return }
        if let r = try? await engine.get("/api/corpus/stats") { stats = r }
    }

    /// Asks the site for its papers. Quietly, that happens only when the
    /// last time was hours ago, and only new papers are worth a message.
    func sync(quietly: Bool = false) async {
        guard let workspace, let engine = workspace.engine, !syncing else { return }
        syncing = true
        defer { syncing = false }
        do {
            let r = try await engine.post("/api/corpus/sync", quietly ? ["max_age": .number(Self.interval)] : [:])
            // Another window or the `kurt` command may have asked just now.
            if r["skipped"].isTrue {
                problem = r["last_sync"]["error"].string
                let before = stats
                await refresh()
                if stats != before { await self.changed() }
                return
            }
            problem = r["problem"].string
            let added = r["merge"]["added"].int ?? 0
            let changed = (r["merge"]["updated"].int ?? 0) + (r["merge"]["removed"].int ?? 0)
            await refresh()
            await workspace.refreshStatus()
            if added + changed > 0 { await self.changed() }
            if added > 0 {
                workspace.toast("\(added.formatted()) new paper\(added == 1 ? "" : "s") in the library", action: ("Show", { [weak workspace] in
                    workspace?.showPapers(narrowed: PaperFilter(order: .added))
                }))
            } else if !quietly {
                if let problem {
                    workspace.toast(problem, .error)
                } else {
                    workspace.toast(changed > 0 ? "No new papers; \(changed.formatted()) changed" : "The library is up to date")
                }
            }
        } catch {
            problem = error.localizedDescription
            if !quietly { workspace.fail(error) }
        }
    }

    /// Reads again what is shown of the library.
    private func changed() async {
        details = [:]
        revision += 1
        if loaded { await load() }
    }

    /// How old a sync may be before Kurt asks again by itself: six hours.
    private static let interval = 21_600.0

    /// Asks for new papers if it is time to, unless Settings say not to.
    func syncIfDue() async {
        guard UserDefaults.standard.object(forKey: "syncPapers") as? Bool ?? true else { return }
        await sync(quietly: true)
    }
}

// MARK: - The Document menu while the library is open

extension PapersModel: DocumentCommands {
    private var chosen: String? {
        if case .papers(let id) = workspace?.route { return id }
        return nil
    }

    var commands: [DocCommand] {
        var list: [DocCommand] = []
        if let id = chosen, let workspace {
            if let p = known(id) {
                list.append(DocCommand(label: "Open the PDF", symbol: "doc.richtext") { [weak workspace] in
                    Task { await workspace?.openPDF(of: p["paper"], file: p["file"].string) }
                })
            }
            if let path = workspace.citable {
                list.append(DocCommand(label: "Cite in \(Paths.basename(path))", symbol: "quote.opening") { [weak workspace] in
                    Task { await workspace?.cite(id, in: path) }
                })
            }
            list.append(DocCommand(label: "Copy the BibTeX entry", symbol: "doc.on.doc") { [weak workspace] in
                Task { await workspace?.copyBibTeX(id) }
            })
        }
        if filter != PaperFilter() {
            list.append(DocCommand(label: "Show all papers", symbol: "books.vertical") { [weak self] in self?.narrow { $0 = PaperFilter() } })
        }
        return list
    }

    func primary() {
        guard let id = chosen, let p = known(id) else { return }
        Task { await workspace?.openPDF(of: p["paper"], file: p["file"].string) }
    }

    func save() {}
    func goto(line: Int) {}
}
