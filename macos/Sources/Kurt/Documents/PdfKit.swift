import AppKit
import KurtKit
import PDFKit
import SwiftUI

/// A verdict beside a statement of a paper: a small disc in the margin.
final class BadgeAnnotation: PDFAnnotation {
    let elementId: String
    let cls: String

    init(at point: CGPoint, elementId: String, cls: String, title: String) {
        self.elementId = elementId
        self.cls = cls
        super.init(bounds: CGRect(x: point.x, y: point.y, width: 16, height: 16), forType: .square, withProperties: nil)
        contents = title
        shouldDisplay = true
        shouldPrint = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func draw(with box: PDFDisplayBox, in context: CGContext) {
        let colors = Palette.verdict(cls)
        let fill = cls == "bad" ? colors.fg : colors.bg
        context.saveGState()
        context.setFillColor(fill.cgColor)
        context.fillEllipse(in: bounds)
        let symbol = cls == "ok" ? "✓" : cls == "bad" ? "✗" : cls == "open" ? "?" : "·"
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 10, weight: .bold),
            .foregroundColor: cls == "bad" ? NSColor.white : colors.fg,
        ]
        let line = CTLineCreateWithAttributedString(NSAttributedString(string: symbol, attributes: attrs))
        let w = CTLineGetTypographicBounds(line, nil, nil, nil)
        context.textPosition = CGPoint(x: bounds.midX - w / 2, y: bounds.minY + 4.5)
        CTLineDraw(line, context)
        context.restoreGState()
    }
}

/// A passage linked to a formal source: its lines, tinted by status.
final class RegionAnnotation: PDFAnnotation {
    let linkId: String
    let rects: [CGRect]
    let cls: String

    init(rects: [CGRect], linkId: String, cls: String, title: String) {
        self.linkId = linkId
        self.rects = rects
        self.cls = cls
        let all = rects.dropFirst().reduce(rects.first ?? .zero) { $0.union($1) }
        super.init(bounds: all, forType: .highlight, withProperties: nil)
        contents = title
        shouldPrint = false
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func draw(with box: PDFDisplayBox, in context: CGContext) {
        let color = Palette.verdict(cls).fg
        context.saveGState()
        for r in rects {
            context.setFillColor(color.withAlphaComponent(0.12).cgColor)
            context.fill(r)
            context.setFillColor(color.withAlphaComponent(0.75).cgColor)
            context.fill(CGRect(x: r.minX, y: r.minY - 0.5, width: r.width, height: 1.2))
        }
        context.restoreGState()
    }

    func contains(_ p: CGPoint) -> Bool { rects.contains { $0.insetBy(dx: -1, dy: -2).contains(p) } }
}

extension PDFPage {
    /// The box of a stretch of the page's text.
    func box(of range: Range<String.Index>, in text: String) -> CGRect? {
        selection(for: NSRange(range, in: text))?.bounds(for: self)
    }
}

/// Takes the links of a PDF that lead out of it. An object of its own: a
/// view that is its own delegate asks itself without end.
@MainActor
private final class LinkFollower: NSObject, PDFViewDelegate {
    weak var view: KurtPDFView?

    /// A link to an address. Without a scheme it names a file: LaTeX writes
    /// links to files that are no PDFs this way.
    func pdfViewWillClick(onLink sender: PDFView, with url: URL) {
        if url.isFileURL || url.scheme == nil {
            let page = url.fragment.flatMap { $0.hasPrefix("page=") ? Int($0.dropFirst(5)) : nil }
            view?.onFile?(url, PaperPlace(name: view?.clicked ?? "", page: page))
        } else if let c = Address.concept(url) {
            Launcher.shared.openConcept(c)
        } else if let url = Address.web(url) {
            NSWorkspace.shared.open(url)
        }
    }

    /// A link to a page of another PDF.
    func pdfViewOpenPDF(_ sender: PDFView, forRemoteGoToAction action: PDFActionRemoteGoTo) {
        // A link may name a place instead of a page.
        let index = action.pageIndex
        view?.onFile?(action.url, PaperPlace(name: view?.clicked ?? "", page: (0..<100_000).contains(index) ? index + 1 : nil))
    }
}

/// PDFKit's view with what Kurt adds: clicks on its marks, ⌘-click to go
/// to the source, a menu for selected passages, and concepts under the
/// pointer.
final class KurtPDFView: PDFView {
    var onBadge: ((String) -> Void)?
    var onRegion: ((String) -> Void)?
    /// ⌘-click: 1-based page, and the point from the page's top left, in points.
    var onSourceClick: ((Int, Double, Double) -> Void)?
    var onAsk: ((String) -> Void)?
    var onLink: (() -> Void)?
    var onHover: ((PDFPage, CGPoint) -> Void)?
    var onSelectionChange: ((String) -> Void)?
    /// A link to another file, and the place in it.
    var onFile: ((URL, PaperPlace) -> Void)?
    let search = PdfSearch()
    /// What the link says that was clicked last.
    fileprivate var clicked = ""
    private let links = LinkFollower()
    private var hoverTimer: Timer?
    private var hidesRegions = false
    /// What Kurt put on the pages.
    private var marks: [PDFAnnotation] = []
    /// What keeps its place while the view changes its size.
    private var held: Place?
    private var holdEnds: DispatchWorkItem?

    override init(frame: NSRect) {
        super.init(frame: frame)
        links.view = self
        delegate = links
        search.view = self
        NotificationCenter.default.addObserver(self, selector: #selector(selectionChanged), name: .PDFViewSelectionChanged, object: self)
        NotificationCenter.default.addObserver(self, selector: #selector(pagesChanged), name: .PDFViewVisiblePagesChanged, object: self)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override var document: PDFDocument? {
        didSet { search.renew() }
    }

    @objc private func selectionChanged() {
        onSelectionChange?(selectedText)
    }

    @objc private func pagesChanged() { search.paint() }

    /// Whether what is typed goes to it.
    var hasKeys: Bool { (window?.firstResponder as? NSView)?.isDescendant(of: self) ?? false }

    func takeKeys() { window?.makeFirstResponder(documentView ?? self) }

    var selectedText: String { plain(currentSelection) }

    private func plain(_ s: PDFSelection?) -> String {
        (s?.string ?? "").replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression).trimmingCharacters(in: .whitespaces)
    }

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        clicked = ""
        if let page = page(for: point, nearest: false) {
            let p = convert(point, to: page)
            if let link = page.annotation(at: p), link.type == "Link" { clicked = plain(page.selection(for: link.bounds)) }
            if event.modifierFlags.contains(.command) || event.clickCount == 2, let onSourceClick, let doc = document {
                let h = page.bounds(for: displayBox).height
                onSourceClick(doc.index(for: page) + 1, Double(p.x), Double(h - p.y))
                if event.modifierFlags.contains(.command) { return }
            }
            for a in page.annotations.reversed() {
                if let b = a as? BadgeAnnotation, b.bounds.insetBy(dx: -3, dy: -3).contains(p) {
                    onBadge?(b.elementId)
                    return
                }
                if !hidesRegions, let r = a as? RegionAnnotation, r.contains(p), event.clickCount == 1 {
                    // A click on a linked passage shows the link; a drag still selects.
                    super.mouseDown(with: event)
                    if selectedText.isEmpty { onRegion?(r.linkId) }
                    return
                }
            }
        }
        super.mouseDown(with: event)
    }

    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        hoverTimer?.invalidate()
        guard onHover != nil else { return }
        let point = convert(event.locationInWindow, from: nil)
        hoverTimer = Timer.scheduledTimer(withTimeInterval: 0.4, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, let page = self.page(for: point, nearest: false) else { return }
                self.onHover?(page, self.convert(point, to: page))
            }
        }
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = super.menu(for: event) ?? NSMenu()
        if !selectedText.isEmpty {
            menu.insertItem(.separator(), at: 0)
            let link = NSMenuItem(title: "Link to Formal Source…", action: #selector(linkSelection), keyEquivalent: "")
            link.target = self
            menu.insertItem(link, at: 0)
            let ask = NSMenuItem(title: "Ask Kurt About “\(selectedText.prefix(28))\(selectedText.count > 28 ? "…" : "")”", action: #selector(askSelection), keyEquivalent: "")
            ask.target = self
            menu.insertItem(ask, at: 0)
        }
        return menu
    }

    @objc private func askSelection() { onAsk?(selectedText) }
    @objc private func linkSelection() { onLink?() }

    /// The selection as the links file records it: page, box and one quad
    /// per line, as fractions of the page from its top left.
    func selectionRegion() -> PaperLink.Subject? {
        guard let sel = currentSelection, let page = sel.pages.first, let doc = document else { return nil }
        let pb = page.bounds(for: displayBox)
        let lines = sel.selectionsByLine().filter { $0.pages.first == page }.map { $0.bounds(for: page) }.filter { $0.width > 0.5 }
        guard !lines.isEmpty else { return nil }
        func f(_ v: CGFloat) -> Double { (Double(v) * 1e6).rounded() / 1e6 }
        let nx = { (x: CGFloat) in f((x - pb.minX) / pb.width) }
        let ny = { (y: CGFloat) in f((pb.maxY - y) / pb.height) }
        let quads = lines.map { r in [nx(r.minX), ny(r.maxY), nx(r.maxX), ny(r.maxY), nx(r.maxX), ny(r.minY), nx(r.minX), ny(r.minY)] }
        let all = lines.dropFirst().reduce(lines[0]) { $0.union($1) }
        return PaperLink.Subject(page: doc.index(for: page) + 1, rect: [nx(all.minX), ny(all.maxY), f(all.width / pb.width), f(all.height / pb.height)], quads: quads, text: selectedText)
    }

    func mark(_ a: PDFAnnotation, on page: PDFPage) {
        page.addAnnotation(a)
        marks.append(a)
    }

    func clearMarks<T: PDFAnnotation>(_ type: T.Type) {
        for a in marks where a is T { a.page?.removeAnnotation(a) }
        marks.removeAll { $0 is T }
    }

    func showRegions(_ links: [PaperLink]) {
        clearMarks(RegionAnnotation.self)
        guard !hidesRegions else { return }
        for l in links {
            guard let page = page(l.subject.page) else { continue }
            let pb = page.bounds(for: displayBox)
            let quads = l.subject.quads.isEmpty ? [[l.subject.rect[0], l.subject.rect[1], l.subject.rect[0] + l.subject.rect[2], l.subject.rect[1], 0, 0, 0, l.subject.rect[1] + l.subject.rect[3]]] : l.subject.quads
            let rects = quads.compactMap { q -> CGRect? in
                guard q.count == 8 else { return nil }
                let x = pb.minX + CGFloat(q[0]) * pb.width
                let top = pb.maxY - CGFloat(q[1]) * pb.height
                let w = CGFloat(q[2] - q[0]) * pb.width
                let h = CGFloat(q[7] - q[1]) * pb.height
                return CGRect(x: x, y: top - h, width: w, height: h)
            }
            guard !rects.isEmpty else { continue }
            let title = l.statusWord + (l.object.first?.declaration.map { " · \($0)" } ?? "")
            mark(RegionAnnotation(rects: rects, linkId: l.id, cls: l.verdictClass.rawValue, title: title), on: page)
        }
    }

    func setRegionsHidden(_ hidden: Bool, _ links: [PaperLink]) {
        hidesRegions = hidden
        showRegions(links)
    }

    var regionsHidden: Bool { hidesRegions }

    // MARK: - What is read

    /// A point of the document: how far down a page it is, and how far down
    /// the view it stands, in parts of their heights.
    struct Place: Equatable {
        let page: Int
        let part: Double
        let down: Double
    }

    /// What is read, two fifths down the view. For whoever is at the top of
    /// the document, the top.
    var place: Place? {
        if let top = place(down: 0), top.page == 1, top.part < 0.002 { return top }
        return place(down: 0.4)
    }

    /// What stands at the upper edge.
    var top: Place? { place(down: 0) }

    private func place(down: Double) -> Place? {
        guard bounds.height > 20, let doc = document, let page = page(for: point(down: down), nearest: true) else { return nil }
        let box = page.bounds(for: displayBox)
        let p = convert(point(down: down), to: page)
        return Place(page: doc.index(for: page) + 1, part: Double((box.maxY - p.y) / box.height), down: down)
    }

    private func point(down: Double) -> NSPoint {
        let y = CGFloat(down) * bounds.height
        return NSPoint(x: bounds.midX, y: isFlipped ? bounds.minY + y : bounds.maxY - y)
    }

    /// Goes back to what was read.
    func turn(to place: Place) {
        letGo()
        hold(place)
    }

    /// Scrolls until that point stands there.
    private func hold(_ place: Place) {
        guard let way = way(to: place), let scroll = documentView?.enclosingScrollView else { return }
        let clip = scroll.contentView
        var seen = clip.bounds
        seen.origin.y += way
        clip.scroll(to: clip.constrainBoundsRect(seen).origin)
        scroll.reflectScrolledClipView(clip)
    }

    /// How far that is, as the scroll view counts.
    func way(to place: Place) -> CGFloat? {
        guard let page = page(place.page), let clip = documentView?.enclosingScrollView?.contentView else { return nil }
        let box = page.bounds(for: displayBox)
        let there = convert(NSPoint(x: box.midX, y: box.maxY - CGFloat(place.part) * box.height), from: page)
        return convert(there, to: clip).y - convert(point(down: place.down), to: clip).y
    }

    /// A page that fits the view gets smaller with it, as when the inspector
    /// comes. What is read stays where it is.
    override func setFrameSize(_ size: NSSize) {
        if autoScales, window != nil, size.width != frame.width, held == nil { held = place }
        super.setFrameSize(size)
        guard let held else { return }
        hold(held)
        holdEnds?.cancel()
        let work = DispatchWorkItem { [weak self] in
            self?.hold(held)
            self?.held = nil
        }
        holdEnds = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15, execute: work)
    }

    override func layout() {
        super.layout()
        if let held { hold(held) }
    }

    /// It goes somewhere else.
    func letGo() {
        holdEnds?.cancel()
        held = nil
    }

    /// Larger and smaller, or as wide as the view. What is read stays where
    /// it is.
    func zoom(_ way: Zoom) {
        let there = place
        switch way {
        case .larger: zoomIn(nil)
        case .smaller: zoomOut(nil)
        case .usual: autoScales = true
        }
        layoutDocumentView()
        if let there { turn(to: there) }
    }

    /// Goes to the next place, or to the one before, while the field to
    /// search the paper is there. Whether it is.
    func step(_ by: Int) -> Bool {
        guard search.shown else { return false }
        search.step(by)
        return true
    }

    /// Scrolls to a passage, unless it is in sight.
    func bring(_ passage: PDFSelection) {
        guard let page = passage.pages.first, let doc = document else { return }
        let box = passage.bounds(for: page)
        // Not so near to the edge that the field of the search covers it.
        if bounds.insetBy(dx: 0, dy: 56).contains(convert(box, from: page)) { return }
        let all = page.bounds(for: displayBox)
        turn(to: Place(page: doc.index(for: page) + 1, part: Double((all.maxY - box.midY) / all.height), down: 0.35))
        // A page may be wider than the view.
        if !bounds.contains(convert(box, from: page)) { go(to: passage) }
    }

    /// The page with this number, if there is one.
    func page(_ number: Int) -> PDFPage? {
        guard let document, number >= 1, number <= document.pageCount else { return nil }
        return document.page(at: number - 1)
    }

    /// Waits until the view has its place in a window: before that, it goes
    /// nowhere.
    func settled() async {
        for _ in 0..<60 {
            if window != nil, bounds.width > 20, bounds.height > 20 { break }
            try? await Task.sleep(nanoseconds: 30_000_000)
        }
        layoutDocumentView()
    }

    /// Scrolls to a place given from the page's top left, as a fraction of its height.
    func scroll(toPage number: Int, fraction: Double = 0) {
        guard let page = page(number) else { return }
        let pb = page.bounds(for: displayBox)
        letGo()
        go(to: PDFDestination(page: page, at: CGPoint(x: pb.minX, y: pb.maxY - CGFloat(fraction) * pb.height + 30)))
    }

    /// The first of `phrases` that stands on `pages`, in this order, below
    /// `heading` on the page where that is. Lines may break within a phrase.
    func passage(_ phrases: [String], pages: ClosedRange<Int>, after heading: String) -> PDFSelection? {
        let texts = pages.compactMap { n -> (page: PDFPage, text: String, from: String.Index)? in
            guard let page = page(n), let text = page.string else { return nil }
            let from = n == pages.lowerBound ? ReadingText.heading(heading, in: text)?.upperBound : nil
            return (page, text, from ?? text.startIndex)
        }
        for phrase in phrases {
            let pattern = ReadingText.pattern(phrase)
            for t in texts {
                if let r = t.text.range(of: pattern, options: [.regularExpression, .caseInsensitive], range: t.from..<t.text.endIndex) {
                    return t.page.selection(for: NSRange(r, in: t.text))
                }
            }
        }
        return nil
    }

    /// Briefly marks a box given in points from the page's top left.
    func flash(page number: Int, x: Double, y: Double, width: Double, height: Double) {
        guard let page = page(number) else { return }
        let pb = page.bounds(for: displayBox)
        flash(CGRect(x: pb.minX + x, y: pb.maxY - y - height, width: max(width, 40), height: max(height, 10)), on: page)
    }

    /// Goes to a box of a page, and briefly marks it.
    func flash(_ r: CGRect, on page: PDFPage) {
        let pb = page.bounds(for: displayBox)
        let a = PDFAnnotation(bounds: r, forType: .highlight, withProperties: nil)
        a.color = Palette.accent.withAlphaComponent(0.35)
        page.addAnnotation(a)
        letGo()
        go(to: PDFDestination(page: page, at: CGPoint(x: pb.minX, y: min(pb.maxY, r.maxY + 120))))
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) { page.removeAnnotation(a) }
    }
}

/// A PDF, and over it the field to search it.
struct PDFPane: View {
    let view: KurtPDFView

    var body: some View {
        Pages(view: view)
            .overlay(alignment: .topTrailing) {
                if view.search.shown {
                    FindBar(search: view.search).transition(.opacity.combined(with: .offset(y: -6)))
                }
            }
            .animation(.easeOut(duration: 0.12), value: view.search.shown)
    }

    private struct Pages: NSViewRepresentable {
        let view: KurtPDFView
        func makeNSView(context: Context) -> KurtPDFView { view }
        func updateNSView(_ nsView: KurtPDFView, context: Context) {}
    }
}

/// Finds a concept named by the words under a point of a page: the
/// longest phrase of up to six words around it that the lexicon knows.
func conceptAt(_ page: PDFPage, _ point: CGPoint, lexicon: JSON) -> (id: String, range: NSRange)? {
    let index = page.characterIndex(at: point)
    guard index >= 0, let text = page.string else { return nil }
    let ns = text as NSString
    guard index < ns.length else { return nil }
    // Words of the surrounding stretch.
    let start = max(0, index - 120)
    let stretch = NSRange(location: start, length: min(ns.length - start, 240))
    let regex = try? NSRegularExpression(pattern: #"[\p{L}\p{N}][\p{L}\p{N}'’-]*"#)
    let words = regex?.matches(in: text, range: stretch).map(\.range) ?? []
    guard let at = words.firstIndex(where: { index >= $0.location && index <= NSMaxRange($0) }) else { return nil }
    var best: (Int, Int, String)?
    for i in max(0, at - 5)...at {
        for j in stride(from: min(words.count - 1, i + 5), through: at, by: -1) {
            let r = NSRange(location: words[i].location, length: NSMaxRange(words[j]) - words[i].location)
            let phrase = ns.substring(with: r)
                .replacingOccurrences(of: #"[‐-—]"#, with: "-", options: .regularExpression)
                .replacingOccurrences(of: "’", with: "'")
                .replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression)
            let id = lexicon["exact"][phrase].string ?? lexicon["folded"][phrase.lowercased()].string
            if let id, best == nil || r.length > best!.1 - best!.0 {
                best = (r.location, NSMaxRange(r), id)
            }
        }
    }
    guard let best else { return nil }
    return (best.2, NSRange(location: best.0, length: best.1 - best.0))
}
