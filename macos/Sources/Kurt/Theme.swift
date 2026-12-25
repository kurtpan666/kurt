import AppKit
import KurtKit
import SwiftUI

/// Kurt's colours: paper, ink and one accent, each with its dark twin, and
/// the colours of verdicts and of the kinds of concepts.
enum Palette {
    static func dynamic(_ light: UInt32, _ dark: UInt32) -> NSColor {
        NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? NSColor(hex: dark) : NSColor(hex: light)
        }
    }

    static let paper = dynamic(0xfbfaf7, 0x15161b)
    static let paper2 = dynamic(0xf4f2ec, 0x1b1c22)
    static let panel = dynamic(0xffffff, 0x1f2026)
    static let ink = dynamic(0x1b1b1f, 0xe9e6df)
    static let ink2 = dynamic(0x45454c, 0xbdbab2)
    static let muted = dynamic(0x77767d, 0x8b8982)
    static let faint = dynamic(0xb4b1aa, 0x55545a)
    static let rule = dynamic(0xe6e2d8, 0x2c2d34)
    static let accent = dynamic(0x3b4fc4, 0x9aa6ff)
    static let accentSoft = dynamic(0xe8ebfa, 0x262a4d)
    static let ok = dynamic(0x2f7a48, 0x7fca96)
    static let okSoft = dynamic(0xe3f1e6, 0x17291d)
    static let bad = dynamic(0xb8402f, 0xf08c7a)
    static let badSoft = dynamic(0xf8e6e2, 0x331c18)
    static let warn = dynamic(0x9a6a12, 0xe2bb62)
    static let warnSoft = dynamic(0xf6eeda, 0x2e2716)
    static let hyp = dynamic(0x7a4fb0, 0xc6a6f0)

    // Syntax.
    static let synCommand = dynamic(0x3b4fc4, 0x9aa6ff)
    static let synKeyword = dynamic(0x8a3f8f, 0xd59ad9)
    static let synMath = dynamic(0x9a5b12, 0xe2bb62)
    static let synRef = dynamic(0x2f7a48, 0x7fca96)
    static let synString = dynamic(0xa8442f, 0xf0a08f)
    static let synComment = dynamic(0x8e8c86, 0x6d6c68)

    // Kinds of concepts on the atlas.
    static let kindColors: [String: NSColor] = [
        "primitive": dynamic(0x2b3fb3, 0x9aa6ff),
        "assumption": dynamic(0xb8402f, 0xf08c7a),
        "construction": dynamic(0x77767d, 0x8b8982),
        "protocol": dynamic(0x77767d, 0x8b8982),
        "class": dynamic(0x1f7d7a, 0x6fd1cc),
        "problem": dynamic(0x1f7d7a, 0x6fd1cc),
        "notion": dynamic(0x7a4fb0, 0xc6a6f0),
        "model": dynamic(0x9a6a12, 0xe2bb62),
        "technique": dynamic(0x9a6a12, 0xe2bb62),
        "question": dynamic(0xb4b1aa, 0x55545a),
        "barrier": dynamic(0xb4b1aa, 0x55545a),
        "tool": dynamic(0xb4b1aa, 0x55545a),
    ]

    static func kind(_ k: String) -> NSColor { kindColors[k] ?? muted }

    static func verdict(_ cls: String) -> (fg: NSColor, bg: NSColor) {
        switch cls {
        case "ok": return (ok, okSoft)
        case "bad": return (bad, badSoft)
        case "open": return (warn, warnSoft)
        default: return (muted, paper2)
        }
    }
}

extension NSColor {
    convenience init(hex: UInt32, alpha: CGFloat = 1) {
        self.init(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255, blue: CGFloat(hex & 0xff) / 255, alpha: alpha)
    }
}

extension Color {
    static let paper = Color(nsColor: Palette.paper)
    static let paper2 = Color(nsColor: Palette.paper2)
    static let panel = Color(nsColor: Palette.panel)
    static let ink = Color(nsColor: Palette.ink)
    static let ink2 = Color(nsColor: Palette.ink2)
    static let muted = Color(nsColor: Palette.muted)
    static let faint = Color(nsColor: Palette.faint)
    static let rule = Color(nsColor: Palette.rule)
    static let kurtAccent = Color(nsColor: Palette.accent)
    static let accentSoft = Color(nsColor: Palette.accentSoft)
    static let ok = Color(nsColor: Palette.ok)
    static let bad = Color(nsColor: Palette.bad)
    static let warn = Color(nsColor: Palette.warn)
    static let hyp = Color(nsColor: Palette.hyp)
}

enum Fonts {
    /// The serif of statements and summaries: New York, Apple's own.
    static func serif(_ size: CGFloat, weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .serif)
    }

    static func mono(_ size: CGFloat) -> NSFont {
        NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
    }
}

enum Zoom { case larger, smaller, usual }

/// How large sources and typeset pages are set, as a multiple of the usual
/// size. The same for all documents, and kept.
@MainActor
enum TextSize {
    static let changed = Notification.Name("KurtTextSizeChanged")
    private static let steps: [Double] = [0.7, 0.8, 0.9, 1, 1.1, 1.25, 1.4, 1.6, 1.8, 2, 2.5]
    private(set) static var scale = steps.first { $0 == UserDefaults.standard.double(forKey: "textSize") } ?? 1

    static func change(_ way: Zoom) {
        let next: Double?
        switch way {
        case .larger: next = steps.first { $0 > scale }
        case .smaller: next = steps.last { $0 < scale }
        case .usual: next = 1
        }
        guard let next, next != scale else { return }
        scale = next
        UserDefaults.standard.set(next, forKey: "textSize")
        NotificationCenter.default.post(name: changed, object: nil)
    }
}

/// A small coloured label: `known`, `ruled out`, `open`, `p. 3`.
struct Badge: View {
    let text: String
    var cls: String = "none"

    var body: some View {
        let c = Palette.verdict(cls)
        Text(text)
            .font(.system(size: 11, weight: .semibold))
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .foregroundStyle(Color(nsColor: c.fg))
            .background(Capsule().fill(Color(nsColor: c.bg)))
            .fixedSize()
    }
}

/// Kurt's mark: a fixed stem whose right side is the bar of the turnstile ⊢
/// or the two diagonals of a K. With `blink`, it alternates like a cursor.
struct KurtMark: View {
    var size: CGFloat = 18
    var blink = false
    @State private var bar = true

    var body: some View {
        Canvas { ctx, s in
            let g = s.width / 32
            var stem = Path()
            stem.move(to: CGPoint(x: 8.5 * g, y: 5 * g))
            stem.addLine(to: CGPoint(x: 8.5 * g, y: 26 * g))
            var right = Path()
            if bar {
                right.move(to: CGPoint(x: 10 * g, y: 15.5 * g))
                right.addLine(to: CGPoint(x: 24 * g, y: 15.5 * g))
            } else {
                right.move(to: CGPoint(x: 23 * g, y: 5 * g))
                right.addLine(to: CGPoint(x: 10 * g, y: 15.5 * g))
                right.addLine(to: CGPoint(x: 23 * g, y: 26 * g))
            }
            let style = StrokeStyle(lineWidth: 3 * g, lineCap: .butt, lineJoin: .miter, miterLimit: 8)
            ctx.stroke(stem, with: .foreground, style: style)
            ctx.stroke(right, with: .foreground, style: style)
        }
        .frame(width: size, height: size)
        .task(id: blink) {
            guard blink else { return }
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 530_000_000)
                bar.toggle()
            }
        }
        .accessibilityLabel("Kurt")
    }
}

/// Text with the sub- and superscripts of a statement set as such; with
/// `prose`, those of a title, an abstract or a comment, and its links; with
/// `names`, those of the names in what Kurt says.
func scripted(_ s: String, size: CGFloat = 15, prose: Bool = false, names: Bool = false, font: @escaping (CGFloat) -> Font = { Fonts.serif($0) }) -> Text {
    func build(_ parts: [ScriptPart], level: Int) -> Text {
        parts.reduce(Text("")) { acc, p in
            switch p {
            case .text(let t):
                return acc + Text(t).font(font(level == 0 ? size : size * 0.72))
            case .script(let sup, let body):
                return acc + build(body, level: level + 1).baselineOffset(sup ? size * 0.32 : -size * 0.13)
            case .link(let words, let url):
                var link = AttributedString(words)
                link.link = url
                return acc + Text(link).font(font(size))
            }
        }
    }
    return build(scriptParts(s, prose: prose, names: names), level: 0)
}
