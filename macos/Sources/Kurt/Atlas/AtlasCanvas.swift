import AppKit
import KurtKit

/// The map's data: every concept with its place, and what relates them.
/// Places come from the engine, so the map looks the same every time.
struct AtlasGraph {
    struct Node {
        let id: String
        let name: String
        let kind: String
        let region: String
        let rank: Int?
        let group: Int
        let world: String?
        let weight: Double
        let x: CGFloat
        let y: CGFloat
        let r: CGFloat
        var adj: Set<Int> = []
    }

    struct Edge {
        let a: Int
        let b: Int
        let kind: String
        var gained = false
    }

    var nodes: [Node] = []
    var edges: [Edge] = []
    var index: [String: Int] = [:]

    init() {}

    init(base: JSON) {
        nodes = base["nodes"].array.map {
            Node(id: $0["id"].str, name: $0["name"].str, kind: $0["kind"].str, region: $0["region"].str, rank: $0["rank"].int,
                 group: $0["group"].int ?? 0, world: $0["world"].string, weight: $0["weight"].double ?? 0,
                 x: CGFloat($0["x"].double ?? 0), y: CGFloat($0["y"].double ?? 0), r: CGFloat($0["r"].double ?? 4))
        }
        for (i, n) in nodes.enumerated() { index[n.id] = i }
        for e in base["edges"].array { add(e["from"].str, e["to"].str, e["kind"].str) }
        for j in base["joints"].array {
            for i in j["inputs"].strings { add(i, j["output"].str, "joint") }
        }
    }

    mutating func add(_ from: String, _ to: String, _ kind: String, gained: Bool = false) {
        guard let a = index[from], let b = index[to], a != b else { return }
        edges.append(Edge(a: a, b: b, kind: kind, gained: gained))
        nodes[a].adj.insert(b)
        nodes[b].adj.insert(a)
    }

    static let strong: Set<String> = ["implies_bb", "implies", "subset", "notion_implies", "joint"]
    static let negative: Set<String> = ["bb_separated", "not_subset", "notion_separated"]
}

/// A number in [0, 1) that depends only on the text, for stable bends.
func stableHash(_ s: String) -> CGFloat {
    var x: UInt32 = 2166136261
    for c in s.utf16 { x = (x ^ UInt32(c)) &* 16777619 }
    return CGFloat(x % 100000) / 100000
}

/// The atlas drawn with Core Graphics. Height carries meaning: in
/// cryptography what is higher yields what is lower; among complexity
/// classes what is higher contains what is lower.
final class AtlasCanvas: NSView {
    var graph = AtlasGraph() {
        didSet { needsDisplay = true }
    }
    /// `holds`, `fails` or `conflict` under the assumptions.
    var status: [Int: String] = [:]
    /// Concepts that collapse into another under the assumptions.
    var merged: [Int: Int] = [:]
    var worlds: JSON = []
    var footprint: Set<Int>? { didSet { needsDisplay = true } }
    var path: Set<String> = [] { didSet { needsDisplay = true; animate() } }
    private(set) var focus = -1
    private(set) var second = -1
    private var hover = -1
    private var wave: [Int: Int] = [:]
    private var waveStart = Date.distantPast

    /// A backdrop: the map as a still picture behind the desk, enlarged and
    /// slowly wandering, with no controls.
    let backdrop: Bool
    var onSelect: ((Int) -> Void)?
    var onRelate: ((Int, Int) -> Void)?
    /// Space taken on the right (the inspector), kept clear when centring.
    var rightInset: CGFloat = 0

    /// Where the map's origin is, and how large the map is drawn.
    private(set) var view = (x: CGFloat(0), y: CGFloat(0), k: CGFloat(0.5))
    private var target: (x: CGFloat, y: CGFloat, k: CGFloat)?
    private var timer: Timer?
    private var dragStart: NSPoint?
    private var dragMoved = false
    private var fitted = false
    private var home = CGPoint.zero
    private var drift = (ox: CGFloat(0), oy: CGFloat(0), vx: CGFloat(0), vy: CGFloat(0), dragging: false, nextWave: Date.distantPast)
    private let started = Date()

    init(backdrop: Bool) {
        self.backdrop = backdrop
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { !backdrop }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            timer?.invalidate()
            timer = nil
        } else if backdrop {
            startDrift()
        }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        if !fitted && !graph.nodes.isEmpty && newSize.width > 10 { fitAll() }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        if !backdrop {
            addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
        }
    }

    // MARK: - Data

    func setGraph(_ g: AtlasGraph) {
        graph = g
        fitted = false
        if bounds.width > 10 { fitAll() }
    }

    /// Applies what follows from the assumptions; what changed lights up
    /// in order of distance from them.
    func apply(state: JSON, hypotheses: [String], animate animated: Bool) {
        let before = status
        status = [:]
        for (id, st) in state["status"].object {
            if let i = graph.index[id], let s = st.string { status[i] = s }
        }
        merged = [:]
        for (id, rep) in state["merged"].object {
            if let i = graph.index[id], let j = graph.index[rep.str] { merged[i] = j }
        }
        graph.edges.removeAll { $0.gained }
        for g in state["gained"].array { graph.add(g["from"].str, g["to"].str, g["kind"].str, gained: true) }
        worlds = state["worlds"]
        if animated {
            var seeds: [Int] = []
            let rx = try? NSRegularExpression(pattern: "[a-z_][a-z0-9_]*")
            for h in hypotheses {
                for m in rx?.matches(in: h, range: NSRange(h.startIndex..., in: h)) ?? [] {
                    if let r = Range(m.range, in: h), let i = graph.index[String(h[r])] { seeds.append(i) }
                }
            }
            var dist: [Int: Int] = [:]
            var queue = seeds
            for s in seeds { dist[s] = 0 }
            while !queue.isEmpty {
                let v = queue.removeFirst()
                for w in graph.nodes[v].adj where dist[w] == nil {
                    dist[w] = dist[v]! + 1
                    queue.append(w)
                }
            }
            wave = [:]
            for (i, st) in status where before[i] != st { wave[i] = dist[i] ?? 4 }
            waveStart = Date()
            animate()
        }
        needsDisplay = true
    }

    func select(_ i: Int) {
        focus = i
        second = -1
        path = []
        needsDisplay = true
    }

    func setSecond(_ i: Int) {
        second = i
        needsDisplay = true
    }

    // MARK: - Moving about

    private func pos(_ i: Int) -> CGPoint {
        let n = graph.nodes[merged[i] ?? i]
        return CGPoint(x: n.x, y: n.y)
    }

    func fly(to p: CGPoint, k: CGFloat) {
        target = (bounds.width / 2 - p.x * k - rightInset / 2, bounds.height / 2 - p.y * k, k)
        animate()
    }

    func focusOn(_ id: String) -> Int? {
        guard let i = graph.index[id] else { return nil }
        fly(to: pos(i), k: max(view.k, 1.25))
        select(i)
        return i
    }

    func fit(_ ids: [Int], animated: Bool = true) {
        guard !ids.isEmpty, bounds.width > 10 else { return }
        var x0 = CGFloat.infinity, x1 = -CGFloat.infinity, y0 = CGFloat.infinity, y1 = -CGFloat.infinity
        for i in ids {
            let p = pos(i)
            x0 = min(x0, p.x); x1 = max(x1, p.x); y0 = min(y0, p.y); y1 = max(y1, p.y)
        }
        let w = bounds.width - rightInset
        let h = bounds.height
        let k = max(0.2, min(1.7, min(w / (x1 - x0 + 420), h / (y1 - y0 + 320))))
        let t = (w / 2 - (x0 + x1) / 2 * k, h / 2 - (y0 + y1) / 2 * k, k)
        if animated {
            target = t
            animate()
        } else {
            view = t
            needsDisplay = true
        }
    }

    /// What the map is mostly about.
    private var middle: [Int] { graph.nodes.indices.filter { graph.nodes[$0].region == "crypto" } }

    private func fitAll() {
        fit(middle, animated: false)
        fitted = true
        if backdrop {
            // Enlarged about the middle: a part of the map, not all of it.
            let zoom: CGFloat = 2.4
            let cx = bounds.width / 2
            let cy = bounds.height * 0.42
            view = (cx - (cx - view.x) * zoom, cy - (cy - view.y) * zoom, view.k * zoom)
            home = CGPoint(x: view.x, y: view.y)
        }
    }

    func fitPath(_ extra: [Int]) {
        var ids = extra
        for p in path {
            if let id = p.split(separator: ">").first, let i = graph.index[String(id)] { ids.append(i) }
        }
        fit(ids)
    }

    private func animate() {
        guard timer == nil, window != nil, !backdrop else { return }
        timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 60, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
    }

    private func tick() {
        var busy = false
        if let g = target {
            view.x += (g.x - view.x) * 0.16
            view.y += (g.y - view.y) * 0.16
            view.k += (g.k - view.k) * 0.16
            if abs(g.x - view.x) + abs(g.y - view.y) < 0.5 && abs(g.k - view.k) < 0.002 {
                view = g
                target = nil
            }
            busy = true
        }
        if !path.isEmpty || (!wave.isEmpty && Date().timeIntervalSince(waveStart) < 2.6) { busy = true }
        needsDisplay = true
        if !busy {
            timer?.invalidate()
            timer = nil
        }
    }

    private func startDrift() {
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.driftFrame() }
        }
    }

    /// A backdrop wanders slowly about where it was put (a figure of eight
    /// of incommensurate periods), keeps the momentum of a drag, and now
    /// and then a ripple spreads from a concept along what relates to it.
    private func driftFrame() {
        guard fitted else { return }
        let still = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        if !drift.dragging {
            drift.ox += drift.vx
            drift.oy += drift.vy
            drift.vx *= 0.93
            drift.vy *= 0.93
        }
        let lim = max(bounds.width, bounds.height)
        drift.ox = max(-lim, min(lim, drift.ox))
        drift.oy = max(-lim, min(lim, drift.oy))
        let t = Date().timeIntervalSince(started) * .pi * 2
        let wx = still ? 0 : 70 * sin(t / 26)
        let wy = still ? 0 : 42 * sin(t / 33)
        view.x = home.x + drift.ox + wx
        view.y = home.y + drift.oy + wy
        if !still && !graph.nodes.isEmpty && Date() >= drift.nextWave {
            ripple()
            drift.nextWave = Date().addingTimeInterval(4.2 + Double.random(in: 0...2.8))
        }
        needsDisplay = true
    }

    private func ripple() {
        let onScreen = graph.nodes.indices.filter { i in
            let n = graph.nodes[i]
            guard n.rank != nil, n.adj.count > 1 else { return false }
            let x = n.x * view.k + view.x
            let y = n.y * view.k + view.y
            return x > bounds.width * 0.1 && x < bounds.width * 0.9 && y > bounds.height * 0.1 && y < bounds.height * 0.9
        }
        guard let seed = onScreen.randomElement() else { return }
        var dist = [seed: 0]
        var queue = [seed]
        while !queue.isEmpty {
            let v = queue.removeFirst()
            let d = dist[v]!
            if d >= 3 { continue }
            for u in graph.nodes[v].adj where dist[u] == nil {
                dist[u] = d + 1
                queue.append(u)
            }
        }
        wave = dist
        waveStart = Date()
    }

    // MARK: - Events

    private func pick(_ p: NSPoint) -> Int {
        let x = (p.x - view.x) / view.k
        let y = (p.y - view.y) / view.k
        var best = -1
        var bd = CGFloat.infinity
        for i in graph.nodes.indices {
            let q = pos(i)
            let d = hypot(q.x - x, q.y - y)
            let reach = max(graph.nodes[i].r + 4, 11 / view.k)
            if d < reach && d < bd {
                best = i
                bd = d
            }
        }
        return best
    }

    override func scrollWheel(with event: NSEvent) {
        if backdrop { return super.scrollWheel(with: event) }
        let p = convert(event.locationInWindow, from: nil)
        if event.hasPreciseScrollingDeltas && !event.modifierFlags.contains(.command) {
            // Two fingers on a trackpad move the map.
            view.x += event.scrollingDeltaX
            view.y += event.scrollingDeltaY
        } else {
            zoom(by: exp(event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 0.01 : 0.06)), at: p)
        }
        target = nil
        needsDisplay = true
    }

    override func magnify(with event: NSEvent) {
        guard !backdrop else { return }
        zoom(by: 1 + event.magnification, at: convert(event.locationInWindow, from: nil))
        target = nil
        needsDisplay = true
    }

    private func zoom(by f: CGFloat, at p: NSPoint) {
        let k = max(0.12, min(4.5, view.k * f))
        view.x = p.x - (p.x - view.x) * k / view.k
        view.y = p.y - (p.y - view.y) * k / view.k
        view.k = k
    }

    override func mouseDown(with event: NSEvent) {
        dragStart = convert(event.locationInWindow, from: nil)
        dragMoved = false
        target = nil
        if backdrop {
            drift.dragging = true
            drift.vx = 0
            drift.vy = 0
        }
        if !backdrop && event.clickCount == 2 {
            let hit = pick(dragStart!)
            if hit >= 0 { fly(to: pos(hit), k: max(1.5, view.k)) }
        }
    }

    override func mouseDragged(with event: NSEvent) {
        guard let start = dragStart else { return }
        let p = convert(event.locationInWindow, from: nil)
        let dx = p.x - start.x
        let dy = p.y - start.y
        if abs(dx) + abs(dy) > 3 { dragMoved = true }
        if backdrop {
            drift.ox += dx
            drift.oy += dy
            drift.vx = dx * 0.6 + drift.vx * 0.4
            drift.vy = dy * 0.6 + drift.vy * 0.4
        } else {
            view.x += dx
            view.y += dy
            NSCursor.closedHand.set()
        }
        dragStart = p
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        defer { dragStart = nil }
        if backdrop {
            drift.dragging = false
            return
        }
        NSCursor.arrow.set()
        guard !dragMoved, event.clickCount == 1 else { return }
        let hit = pick(convert(event.locationInWindow, from: nil))
        if hit < 0 {
            select(-1)
            onSelect?(-1)
        } else if event.modifierFlags.contains(.shift) && focus >= 0 && hit != focus {
            setSecond(hit)
            onRelate?(focus, hit)
        } else {
            select(hit)
            onSelect?(hit)
        }
    }

    override func mouseMoved(with event: NSEvent) {
        let hit = pick(convert(event.locationInWindow, from: nil))
        if hit != hover {
            hover = hit
            (hit >= 0 ? NSCursor.pointingHand : NSCursor.arrow).set()
            needsDisplay = true
        }
    }

    override func mouseExited(with event: NSEvent) {
        if hover >= 0 {
            hover = -1
            needsDisplay = true
        }
    }

    // MARK: - Drawing

    override func draw(_ dirtyRect: NSRect) {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            self.paint()
        }
    }

    private func paint() {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let W = bounds.width
        let H = bounds.height
        let ns = graph.nodes
        guard !ns.isEmpty else { return }
        let k = view.k
        let now = Date()
        let active = hover >= 0 ? hover : focus
        let near = active >= 0 ? ns[active].adj : []
        func lit(_ i: Int) -> Bool { active < 0 || i == active || i == second || near.contains(i) }
        func sx(_ p: CGPoint) -> CGFloat { p.x * k + view.x }
        func sy(_ p: CGPoint) -> CGFloat { p.y * k + view.y }
        let ink = Palette.ink
        let muted = Palette.muted
        let accent = Palette.accent

        // Region and world names, like the lettering of a chart.
        func lettering(_ text: String, _ x: CGFloat, _ y: CGFloat, _ size: CGFloat, _ alpha: CGFloat) {
            let font = NSFont(name: "NewYork-Medium", size: size * max(0.55, min(1.5, k * 1.5))) ?? NSFont.systemFont(ofSize: size, weight: .medium)
            let s = NSAttributedString(string: text.uppercased(), attributes: [.font: font, .foregroundColor: muted.withAlphaComponent(alpha), .kern: font.pointSize * 0.32])
            let size = s.size()
            s.draw(at: NSPoint(x: x * k + view.x - size.width / 2, y: y * k + view.y - size.height / 2))
        }
        func centroid(_ pred: (AtlasGraph.Node) -> Bool) -> (x: CGFloat, y: CGFloat, top: CGFloat)? {
            var x: CGFloat = 0, y: CGFloat = 0, c: CGFloat = 0, top = CGFloat.infinity
            for n in ns where pred(n) {
                x += n.x; y += n.y; c += 1; top = min(top, n.y)
            }
            return c > 0 ? (x / c, y / c, top) : nil
        }
        for (region, label) in [("crypto", "Cryptography"), ("complexity", "Complexity"), ("notions", "Security notions")] {
            if let c = centroid({ $0.region == region && $0.rank != nil }) { lettering(label, c.x, c.top - 120, 21, 0.5) }
        }
        if k > 0.3 {
            for w in ["minicrypt", "cryptomania", "obfustopia"] {
                let excluded = worlds.array.first { $0["id"].string == w }.map { !$0["excluded"].isNull } ?? false
                if let c = centroid({ $0.world == w }) { lettering(w, c.x - 560, c.y, 12, excluded ? 0.16 : 0.42) }
            }
        }

        // Edges.
        ctx.setLineCap(.round)
        let pathPhase = now.timeIntervalSince(started) / 1.4
        for e in graph.edges {
            let a = pos(e.a), b = pos(e.b)
            let x1 = sx(a), y1 = sy(a), x2 = sx(b), y2 = sy(b)
            if (x1 < -50 && x2 < -50) || (x1 > W + 50 && x2 > W + 50) || (y1 < -50 && y2 < -50) || (y1 > H + 50 && y2 > H + 50) { continue }
            let onPath = path.contains("\(ns[e.a].id)>\(ns[e.b].id)")
            let touches = active >= 0 && (e.a == active || e.b == active)
            let neg = AtlasGraph.negative.contains(e.kind)
            let strong = AtlasGraph.strong.contains(e.kind)
            var alpha: CGFloat = strong ? 0.2 : neg ? 0.3 : 0.09
            if active >= 0 { alpha = touches ? 0.85 : 0.035 }
            if let fp = footprint, !(fp.contains(e.a) && fp.contains(e.b)) && !touches { alpha *= 0.3 }
            if onPath { alpha = 1 }
            if k < 0.45 && !strong && !neg && !touches && !onPath { continue }
            let color: NSColor = onPath ? accent : neg ? Palette.bad : e.gained ? Palette.hyp : strong ? ink : muted
            ctx.setStrokeColor(color.withAlphaComponent(alpha).cgColor)
            ctx.setLineWidth(onPath ? 2.2 : touches ? 1.3 : strong ? 0.9 : 0.7)
            ctx.setLineDash(phase: 0, lengths: neg ? [4, 4] : e.kind == "joint" ? [1, 3] : e.gained ? [6, 3] : [])
            let mx = (x1 + x2) / 2
            let bend = min(60, abs(x2 - x1) * 0.18) * (stableHash(ns[e.a].id + ns[e.b].id) > 0.5 ? 1 : -1)
            let cp = CGPoint(x: mx + bend * 0.3, y: (y1 + y2) / 2 + bend)
            ctx.beginPath()
            ctx.move(to: CGPoint(x: x1, y: y1))
            ctx.addQuadCurve(to: CGPoint(x: x2, y: y2), control: cp)
            ctx.strokePath()
            if onPath {
                // A point of light travels along the derivation.
                let t = CGFloat((pathPhase + Double(stableHash(ns[e.a].id))).truncatingRemainder(dividingBy: 1))
                let px = (1 - t) * (1 - t) * x1 + 2 * (1 - t) * t * cp.x + t * t * x2
                let py = (1 - t) * (1 - t) * y1 + 2 * (1 - t) * t * cp.y + t * t * y2
                ctx.setFillColor(accent.cgColor)
                ctx.fillEllipse(in: CGRect(x: px - 2.6, y: py - 2.6, width: 5.2, height: 5.2))
            }
        }
        ctx.setLineDash(phase: 0, lengths: [])

        // Nodes.
        struct Label { let i: Int; let x: CGFloat; var y: CGFloat; let pri: Double; let strong: Bool }
        var labels: [Label] = []
        let sinceWave = now.timeIntervalSince(waveStart)
        for i in ns.indices where merged[i] == nil {
            let n = ns[i]
            let p = pos(i)
            let x = sx(p), y = sy(p)
            if x < -80 || x > W + 80 || y < -40 || y > H + 40 { continue }
            let on = lit(i)
            let inFp = footprint?.contains(i) ?? true
            let st = status[i]
            let r = max(1.6, n.r * max(0.5, min(1.35, k * 1.15)))
            var alpha: CGFloat = on ? 1 : 0.14
            if !inFp && active < 0 { alpha = 0.22 }
            var pulse: CGFloat = 0
            if let delay = wave[i] {
                let t = (sinceWave - Double(delay) * 0.13) / 0.7
                if t < 0 { alpha *= 0.4 } else if t < 1 { pulse = CGFloat(1 - t) }
            }
            let col: NSColor = st == "fails" ? Palette.bad : st == "conflict" ? Palette.warn : Palette.kind(n.kind)
            if st == "holds" || pulse > 0 || ((footprint?.contains(i) ?? false) && active < 0) {
                let halo = st == "holds" ? Palette.ok : accent
                ctx.setFillColor(halo.withAlphaComponent(alpha * (0.16 + pulse * 0.5)).cgColor)
                let rr = r + 5 + pulse * 14
                ctx.fillEllipse(in: CGRect(x: x - rr, y: y - rr, width: rr * 2, height: rr * 2))
            }
            let fill = st == "holds" ? Palette.ok : col
            if n.rank == nil && n.kind != "class" {
                // Satellites are drawn hollow.
                ctx.setStrokeColor(col.withAlphaComponent(alpha).cgColor)
                ctx.setLineWidth(1.2)
                let rr = r * 0.8
                ctx.strokeEllipse(in: CGRect(x: x - rr, y: y - rr, width: rr * 2, height: rr * 2))
            } else {
                ctx.setFillColor(fill.withAlphaComponent(alpha).cgColor)
                ctx.fillEllipse(in: CGRect(x: x - r, y: y - r, width: r * 2, height: r * 2))
            }
            if i == focus || i == second {
                ctx.setStrokeColor(accent.cgColor)
                ctx.setLineWidth(1.6)
                let rr = r + 4.5
                ctx.strokeEllipse(in: CGRect(x: x - rr, y: y - rr, width: rr * 2, height: rr * 2))
            }
            let strongLabel = i == active || i == focus || i == second || (active >= 0 && near.contains(i))
            let pri = (strongLabel ? 1000 : 0) + ((footprint?.contains(i) ?? false) ? 300 : 0) + n.weight + (n.rank != nil ? 6 : 0)
            let visible = !backdrop || k > 0.5
            if visible && (strongLabel || (on && inFp && (k > 0.95 || n.weight * Double(k) > 5.2 || (footprint?.contains(i) ?? false)))) {
                labels.append(Label(i: i, x: x, y: y + r + 9, pri: pri, strong: strongLabel))
            }
        }

        // Labels, most important first, skipping those that would overlap.
        labels.sort { $0.pri > $1.pri }
        var taken: [CGRect] = []
        let paper = Palette.paper
        for var l in labels {
            let n = ns[l.i]
            let members = merged.filter { $0.value == l.i }.map { ns[$0.key].name }
            let text = members.isEmpty ? n.name : ([n.name] + members).joined(separator: " = ")
            let font = NSFont.systemFont(ofSize: l.strong ? 12.5 : 11.5, weight: l.strong ? .semibold : .regular)
            let w = (text as NSString).size(withAttributes: [.font: font]).width
            var box = CGRect(x: l.x - w / 2 - 3, y: l.y - 8, width: w + 6, height: 16)
            if taken.contains(where: { $0.intersects(box) }) {
                // Try above the node before giving up.
                let up = l.y - 2 * (n.r * max(0.5, min(1.35, k * 1.15)) + 9)
                let alt = CGRect(x: box.minX, y: up - 8, width: box.width, height: 16)
                let must = l.i == active || l.i == focus || l.i == second
                if !l.strong || (taken.contains(where: { $0.intersects(alt) }) && !must) { continue }
                if !taken.contains(where: { $0.intersects(alt) }) {
                    box = alt
                    l.y = up
                }
            }
            taken.append(box)
            let color = status[l.i] == "fails" ? Palette.bad : ink
            let alpha: CGFloat = l.strong ? 1 : 0.86
            let origin = NSPoint(x: l.x - w / 2, y: l.y - font.ascender / 2 - 4)
            NSAttributedString(string: text, attributes: [.font: font, .strokeColor: paper, .strokeWidth: 5, .foregroundColor: paper])
                .draw(at: origin)
            NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: color.withAlphaComponent(alpha)])
                .draw(at: origin)
        }
    }
}

/// The menus zoom the map as they do a document. A concept is found in the
/// palette, and the map goes there.
extension AtlasCanvas: DocumentCommands {
    var commands: [DocCommand] { [] }
    func save() {}
    func find(replacing: Bool) -> Bool { false }
    func goto(line: Int) {}
    var usualSize: String? { "Zoom to Fit" }

    func zoom(_ way: Zoom) {
        guard way != .usual else { return fit(middle) }
        let now = target ?? view
        let k = max(0.12, min(4.5, way == .larger ? now.k * 1.4 : now.k / 1.4))
        let center = CGPoint(x: (bounds.width - rightInset) / 2, y: bounds.height / 2)
        target = (center.x - (center.x - now.x) * k / now.k, center.y - (center.y - now.y) * k / now.k, k)
        animate()
    }
}
