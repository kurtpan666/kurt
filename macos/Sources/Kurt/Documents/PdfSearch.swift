import AppKit
import KurtKit
import PDFKit
import SwiftUI

/// Looking for words in a PDF: every place on the pages in sight is marked,
/// and one after the other is gone to.
@MainActor
@Observable
final class PdfSearch {
    private(set) var shown = false
    /// Raised to put the cursor into the field.
    private(set) var calls = 0
    var words = "" {
        didSet {
            guard words != oldValue else { return }
            if current == nil { start = view?.top }
            look()
        }
    }
    private(set) var count = 0
    /// The place that was gone to, counted from 0.
    private(set) var current: Int?
    private(set) var looking = false

    @ObservationIgnored weak var view: KurtPDFView?
    @ObservationIgnored private var places: [(page: Int, range: NSRange)] = []
    /// Those of each page, by its number.
    @ObservationIgnored private var onPage: [Int: Range<Int>] = [:]
    @ObservationIgnored private var texts: [Int: PageText] = [:]
    @ObservationIgnored private var task: Task<Void, Never>?
    /// What was read when the search began. The first place to go to is the
    /// next one from there.
    @ObservationIgnored private var start: KurtPDFView.Place?

    /// "3 of 12", or what there is to say instead.
    var standing: String {
        if let current { return "\(current + 1) of \(count.formatted())\(looking ? "…" : "")" }
        if looking || words.isEmpty { return "" }
        return count == 0 ? "Not found" : "\(count.formatted()) place\(count == 1 ? "" : "s")"
    }

    /// Shows the field, with the words that were looked for last.
    func open() {
        if !shown {
            shown = true
            start = view?.top
            look(going: false)
        }
        calls += 1
    }

    /// Puts it away. What it had gone to is selected.
    func close() {
        guard shown else { return }
        let last = current.flatMap { selection(of: $0) }
        shown = false
        look()
        if let last { view?.setCurrentSelection(last, animate: false) }
        view?.takeKeys()
    }

    /// Goes to the next place, or to the one before.
    func step(_ by: Int) {
        guard count > 0 else { return }
        if let current {
            go(to: (current + by + count) % count)
        } else {
            let next = places.indices.first { isAhead($0) } ?? 0
            go(to: by > 0 ? next : (next + count - 1) % count)
        }
        start = view?.top
    }

    /// There is another document in the view.
    func renew() {
        texts = [:]
        look(going: false)
    }

    /// Looks through the page after page, so that a long paper can be read
    /// meanwhile.
    private func look(going: Bool = true) {
        task?.cancel()
        places = []
        onPage = [:]
        count = 0
        current = nil
        looking = false
        paint()
        guard shown, let document = view?.document, !PageText(words).isEmpty else { return }
        looking = true
        let wanted = words
        task = Task { [weak self] in
            // Whoever types fast is not kept waiting.
            try? await Task.sleep(nanoseconds: 60_000_000)
            var since = ContinuousClock.now
            for index in 0..<document.pageCount {
                guard let self, !Task.isCancelled else { return }
                self.add(self.text(of: index, in: document).places(of: wanted), on: index + 1, going: going)
                if since.duration(to: .now) > .milliseconds(8) {
                    await Task.yield()
                    since = .now
                }
            }
            guard let self, !Task.isCancelled else { return }
            self.looking = false
            if going, self.current == nil, !self.places.isEmpty { self.go(to: 0) }
            self.paint()
        }
    }

    private func text(of index: Int, in document: PDFDocument) -> PageText {
        if let text = texts[index] { return text }
        let text = PageText(document.page(at: index)?.string ?? "")
        texts[index] = text
        return text
    }

    private func add(_ ranges: [NSRange], on page: Int, going: Bool) {
        guard !ranges.isEmpty else { return }
        let new = places.count..<(places.count + ranges.count)
        places += ranges.map { (page, $0) }
        onPage[page] = new
        count = places.count
        if going, current == nil, let next = new.first(where: { isAhead($0) }) { go(to: next) }
    }

    /// Whether a place comes after what was read when the search began.
    private func isAhead(_ i: Int) -> Bool {
        guard let view, let start else { return true }
        guard places[i].page == start.page else { return places[i].page > start.page }
        guard let page = view.page(start.page), let box = selection(of: i)?.bounds(for: page) else { return true }
        let all = page.bounds(for: view.displayBox)
        return Double((all.maxY - box.midY) / all.height) >= start.part
    }

    private func selection(of i: Int) -> PDFSelection? {
        view?.page(places[i].page)?.selection(for: places[i].range)
    }

    private func go(to i: Int) {
        current = i
        if let found = selection(of: i) { view?.bring(found) }
        paint()
    }

    /// Marks the places on the pages in sight.
    func paint() {
        guard let view else { return }
        guard !places.isEmpty, let document = view.document else {
            if view.highlightedSelections != nil { view.highlightedSelections = nil }
            return
        }
        var marks: [PDFSelection] = []
        for page in view.visiblePages {
            for i in onPage[document.index(for: page) + 1] ?? 0..<0 {
                guard let mark = page.selection(for: places[i].range) else { continue }
                mark.color = i == current ? NSColor.systemOrange.withAlphaComponent(0.65) : NSColor.systemYellow.withAlphaComponent(0.45)
                marks.append(mark)
            }
        }
        view.highlightedSelections = marks
    }
}

/// The field for it, over the upper right corner of the PDF.
struct FindBar: View {
    @Bindable var search: PdfSearch
    @FocusState private var typing: Bool

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField("Find in the paper", text: $search.words)
                .textFieldStyle(.plain)
                .font(.system(size: 13))
                .frame(width: 170)
                .focused($typing)
                .onKeyPress(keys: [.return], phases: .down) { key in
                    search.step(key.modifiers.contains(.shift) ? -1 : 1)
                    return .handled
                }
                .onKeyPress(.escape) {
                    search.close()
                    return .handled
                }
            Text(search.standing)
                .font(.system(size: 11.5).monospacedDigit())
                .foregroundStyle(search.standing == "Not found" ? Color.bad : Color.muted)
                .fixedSize()
            // While the field is there, ⌘G is not the atlas.
            Button { search.step(-1) } label: { Image(systemName: "chevron.up") }
                .keyboardShortcut("g", modifiers: [.command, .shift])
                .help("The place before  ⇧⌘G")
                .accessibilityLabel("Previous Place")
            Button { search.step(1) } label: { Image(systemName: "chevron.down") }
                .keyboardShortcut("g")
                .help("The next place  ⌘G")
                .accessibilityLabel("Next Place")
            Button { search.close() } label: { Image(systemName: "xmark") }
                .keyboardShortcut(.cancelAction)
                .help("Done  ⎋")
                .accessibilityLabel("Done")
        }
        .buttonStyle(.borderless)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Color.primary.opacity(0.1)))
        .shadow(color: .black.opacity(0.14), radius: 10, y: 3)
        .padding(.top, 10)
        .padding(.trailing, 22)
        .onAppear { DispatchQueue.main.async { typing = true } }
        .onChange(of: search.calls) {
            typing = true
            // Typing takes the place of the words that are there.
            DispatchQueue.main.async {
                if let field = NSApp.keyWindow?.firstResponder as? NSTextView, field.isFieldEditor { field.selectAll(nil) }
            }
        }
    }
}
