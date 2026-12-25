import Foundation

/// The text of a typeset page as it is searched: small letters without
/// accents, joined letters taken apart, one space between two words whether
/// a gap, a hyphen or the end of a line stands there, and none around signs.
/// Of everything in it, it knows where that stands on the page.
public struct PageText: Sendable {
    /// In UTF-16.
    private var units: [UInt16] = []
    /// The stretch of the page that each unit comes from.
    private var from: [Int32] = []
    private var to: [Int32] = []

    private static let space: UInt16 = 0x20
    private static let hyphen: UInt16 = 0x2D
    /// Stands where a line ends in a hyphen. It divides a word there, or the
    /// two parts of a compound, and nobody can tell which.
    private static let division: UInt16 = 0xE000

    public var isEmpty: Bool { units.isEmpty }

    public init(_ page: String) {
        var page = page
        page.makeContiguousUTF8()
        units.reserveCapacity(page.utf8.count)
        from.reserveCapacity(page.utf8.count)
        to.reserveCapacity(page.utf8.count)
        var known: [Unicode.Scalar: Sort] = [:]
        var gap = Gap()
        var before = Word.sign
        var at: Int32 = 0
        for scalar in page.unicodeScalars {
            let start = at
            at += scalar.value > 0xFFFF ? 2 : 1
            let sort: Sort
            if scalar.isASCII {
                sort = Self.ascii[Int(scalar.value)]
            } else if let seen = known[scalar] {
                sort = seen
            } else {
                sort = Sort(scalar)
                known[scalar] = sort
            }
            switch sort {
            case .nothing:
                break
            case .space(let ends):
                gap.any = true
                if gap.hyphen != nil, ends { gap.divides = true }
            case .hyphen(let soft):
                if gap.hyphen == nil {
                    gap.hyphen = start
                    gap.apart = gap.any
                    gap.soft = soft
                }
                gap.any = true
            case .text(let plain, let first, let last):
                if gap.any {
                    if !units.isEmpty, let unit = gap.unit(between: before, and: first) { add(unit, gap.hyphen ?? start, start) }
                    gap = Gap()
                }
                for unit in plain { add(unit, start, at) }
                before = last
            }
        }
    }

    private mutating func add(_ unit: UInt16, _ start: Int32, _ end: Int32) {
        units.append(unit)
        from.append(start)
        to.append(end)
    }

    /// Where `words` stand on the page, in UTF-16 units of its text. Neither
    /// lines nor capitals nor accents matter.
    public func places(of words: String) -> [NSRange] {
        let wanted = PageText(words).units.filter { $0 != Self.division }
        guard let first = wanted.first else { return [] }
        var found: [NSRange] = []
        var i = 0
        while i < units.count {
            if units[i] == first, let next = end(of: wanted, from: i) {
                found.append(NSRange(location: Int(from[i]), length: Int(to[next - 1] - from[i])))
                i = next
            } else {
                i += 1
            }
        }
        return found
    }

    /// Behind `wanted`, if it stands at `start`.
    private func end(of wanted: [UInt16], from start: Int) -> Int? {
        var i = start
        for unit in wanted {
            guard i < units.count else { return nil }
            if units[i] == Self.division {
                i += 1
                if unit == Self.space { continue }
                guard i < units.count else { return nil }
            }
            guard units[i] == unit else { return nil }
            i += 1
        }
        return i
    }

    /// What stands between two letters or signs.
    private struct Gap {
        var any = false
        /// Where a hyphen is, whether a space comes before it, and whether
        /// the line ends after it.
        var hyphen: Int32?
        var apart = false
        var divides = false
        var soft = false

        func unit(between a: Word, and b: Word) -> UInt16? {
            guard hyphen != nil else { return a.spaced && b.spaced ? PageText.space : nil }
            if soft, !divides { return nil }
            guard a == .letter, b == .letter else { return soft ? nil : PageText.hyphen }
            return divides && !apart ? PageText.division : PageText.space
        }
    }

    private enum Word {
        case letter, digit, ideograph, sign

        /// Whether a space beside it says something.
        var spaced: Bool { self == .letter || self == .digit }

        init(_ scalar: Unicode.Scalar) {
            switch scalar.value {
            case 0x2E80...0x9FFF, 0xAC00...0xD7AF, 0xF900...0xFAFF, 0x20000...0x3FFFF: self = .ideograph
            default:
                let p = scalar.properties
                self = p.isAlphabetic ? .letter : p.numericType != nil ? .digit : .sign
            }
        }
    }

    /// What a character of the page is to the search.
    private enum Sort {
        case nothing
        case space(ends: Bool)
        case hyphen(soft: Bool)
        case text([UInt16], first: Word, last: Word)

        init(ascii c: UInt16) {
            switch c {
            case 0x0A...0x0D: self = .space(ends: true)
            case 0x09, 0x20: self = .space(ends: false)
            // The grave accent stands before its letter in old fonts.
            case 0x00...0x1F, 0x60, 0x7F: self = .nothing
            case 0x2D: self = .hyphen(soft: false)
            case 0x30...0x39: self = .text([c], first: .digit, last: .digit)
            case 0x41...0x5A: self = .text([c + 0x20], first: .letter, last: .letter)
            case 0x61...0x7A: self = .text([c], first: .letter, last: .letter)
            default: self = .text([c], first: .sign, last: .sign)
            }
        }

        init(_ scalar: Unicode.Scalar) {
            switch scalar.value {
            case 0xAD:
                self = .hyphen(soft: true)
                return
            case 0x2010...0x2015, 0x2212, 0xFE58, 0xFE63, 0xFF0D:
                self = .hyphen(soft: false)
                return
            case 0x2018...0x201B, 0x2032, 0x02B9, 0x02BC:
                self = .text([0x27], first: .sign, last: .sign)
                return
            case 0x201C...0x201F, 0x2033, 0xAB, 0xBB:
                self = .text([0x22], first: .sign, last: .sign)
                return
            // Accents that a font sets as signs of their own.
            case 0xA8, 0xAF, 0xB4, 0xB8, 0x02C6...0x02C9, 0x02D8...0x02DD:
                self = .nothing
                return
            default:
                break
            }
            let p = scalar.properties
            if p.isWhitespace {
                self = .space(ends: [0x85, 0x2028, 0x2029].contains(scalar.value))
                return
            }
            switch p.generalCategory {
            case .nonspacingMark, .enclosingMark, .format, .control:
                self = .nothing
                return
            default:
                break
            }
            guard p.isAlphabetic || p.numericType != nil else {
                self = .text(Array(String(scalar).utf16), first: .sign, last: .sign)
                return
            }
            var plain = ""
            for s in String(scalar).decomposedStringWithCompatibilityMapping.lowercased().unicodeScalars where s.properties.generalCategory != .nonspacingMark {
                if let letters = PageText.letters[s] { plain += letters } else { plain.unicodeScalars.append(s) }
            }
            guard let first = plain.unicodeScalars.first, let last = plain.unicodeScalars.last else {
                self = .nothing
                return
            }
            self = .text(Array(plain.utf16), first: Word(first), last: Word(last))
        }
    }

    private static let ascii: [Sort] = (0..<128).map { Sort(ascii: $0) }

    /// Letters that Unicode does not take apart.
    private static let letters: [Unicode.Scalar: String] = [
        "ø": "o", "ł": "l", "đ": "d", "ð": "d", "ħ": "h", "ı": "i", "ȷ": "j", "ß": "ss", "æ": "ae", "œ": "oe", "þ": "th",
    ]
}
