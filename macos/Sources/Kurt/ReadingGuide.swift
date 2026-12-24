import AppKit
import KurtKit
import SwiftUI

/// What a careful reader should look at: gaps first, then what deserves a
/// second look, then what is good to know.
struct ReadingNotes: View {
    let notes: [JSON]
    /// Names the statement a note is about, where it is not plain.
    var heading: ((String) -> String)?
    let open: (JSON) -> Void
    @State private var all = false

    var body: some View {
        let shown = all ? notes : Array(notes.prefix(7))
        VStack(alignment: .leading, spacing: 9) {
            ForEach(Array(shown.enumerated()), id: \.offset) { _, n in
                NoteRow(note: n, heading: heading?(n["element"].str)) { open(n) }
            }
            if notes.count > shown.count {
                Button("\(notes.count - shown.count) more") { all = true }.buttonStyle(.link).font(.callout)
            }
        }
    }
}

private struct NoteRow: View {
    let note: JSON
    let heading: String?
    let open: () -> Void
    @Environment(Workspace.self) private var workspace

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: symbol.name).font(.system(size: 11, weight: .semibold)).foregroundStyle(symbol.color).frame(width: 15)
            VStack(alignment: .leading, spacing: 4) {
                Button(action: open) {
                    (heading.map { Text($0 + "  ").fontWeight(.semibold) } ?? Text("")) + Text(note["text"].str)
                }
                .buttonStyle(.plain)
                .font(.callout)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                if let quote = note["quote"].string {
                    scripted("“\(quote)”", size: 13, prose: true) { Fonts.serif($0).italic() }
                        .foregroundStyle(.secondary)
                        .lineLimit(3)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let paper = note["paper"].string {
                    Button("Show in the library") { workspace.show(.paper(paper), push: true) }.buttonStyle(.link).font(.caption)
                }
                if !note["proof"].isNull {
                    DisclosureGroup("Derivation") { ProofView(proof: note["proof"], compact: true).padding(.top, 6) }.font(.caption)
                }
            }
        }
    }

    private var symbol: (name: String, color: Color) {
        switch note["weight"].str {
        case "gap": return ("exclamationmark.circle.fill", .warn)
        case "look": return ("eye", .warn)
        default: return ("info.circle", .muted)
        }
    }
}

/// A proof sentence by sentence: what each one does and what it uses. A
/// click shows it in the paper.
struct ProofSteps: View {
    let steps: [JSON]
    let heading: (String) -> String
    let cited: JSON
    let reveal: (JSON) -> Void
    let jump: (String) -> Void
    @State private var all = false

    var body: some View {
        let shown = all ? steps : Array(steps.prefix(12))
        VStack(alignment: .leading, spacing: 2) {
            ForEach(Array(shown.enumerated()), id: \.offset) { i, s in
                if let part = s["part"].string {
                    Text(part).font(.callout.weight(.semibold)).padding(.top, i == 0 ? 0 : 8).padding(.leading, 22)
                }
                StepRow(number: i + 1, step: s, heading: heading, cited: cited, reveal: { reveal(s) }, jump: jump)
            }
            if steps.count > shown.count {
                Button("All \(steps.count) steps") { all = true }.buttonStyle(.link).font(.callout).padding(.leading, 22).padding(.top, 4)
            }
        }
    }
}

private struct StepRow: View {
    let number: Int
    let step: JSON
    let heading: (String) -> String
    let cited: JSON
    let reveal: () -> Void
    let jump: (String) -> Void
    @Environment(Workspace.self) private var workspace
    @State private var hover = false

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text("\(number)")
                .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                .foregroundStyle(.tertiary)
                .frame(width: 14, alignment: .trailing)
            VStack(alignment: .leading, spacing: 3) {
                if let role = step["role"].string {
                    Text(role).font(.system(size: 11, weight: .medium)).foregroundStyle(Color.kurtAccent)
                }
                Button(action: reveal) {
                    sentence.lineLimit(hover ? 8 : 3).multilineTextAlignment(.leading).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Show it in the paper")
                uses
            }
        }
        .padding(.vertical, 5)
        .padding(.horizontal, 6)
        .background(RoundedRectangle(cornerRadius: 6).fill(hover ? Color.paper2 : .clear))
        .padding(.horizontal, -6)
        .onHover { hover = $0 }
    }

    /// The sentence, with the words that ask to be believed in amber.
    private var sentence: Text {
        let p = ReadingText.parts(step)
        return scripted(p.before, size: 13).foregroundColor(.ink)
            + scripted(p.asserted, size: 13).foregroundColor(.warn)
            + scripted(p.after, size: 13).foregroundColor(.ink)
    }

    @ViewBuilder
    private var uses: some View {
        let refs = step["refs"].strings
        let cites = step["cites"].strings
        let techniques = step["techniques"].strings
        if !(refs.isEmpty && cites.isEmpty && techniques.isEmpty) {
            FlowLayout(spacing: 7) {
                ForEach(refs, id: \.self) { r in Button(heading(r)) { jump(r) } }
                ForEach(cites, id: \.self) { c in WorkLink(key: c, work: cited[c]) }
                ForEach(techniques, id: \.self) { t in ConceptLink(id: t, name: t.replacingOccurrences(of: "_", with: " ")) }
            }
            .buttonStyle(.link)
            .font(.caption)
        }
    }
}

/// A work of the bibliography by its key: opens its record in the library.
struct WorkLink: View {
    let key: String
    let work: JSON
    @Environment(Workspace.self) private var workspace

    var body: some View {
        let broken = work["standing"].string == "broken"
        Button("[\(key)]") {
            if let id = work["id"].string { workspace.show(.paper(id), push: true) }
        }
        .buttonStyle(.link)
        .foregroundStyle(broken ? Color.bad : work["id"].isNull ? Color.secondary : Color.kurtAccent)
        .disabled(work["id"].isNull)
        .help(broken ? "Reported broken: \(work["title"].str)" : work["title"].string ?? "Not in the library")
    }
}

/// What a statement rests on: what it names, then what that names, each
/// with how the paper establishes it.
struct RestsOn: View {
    let supports: [JSON]
    let jump: (String) -> Void
    @State private var all = false

    var body: some View {
        let direct = supports.filter { $0["direct"].isTrue }
        let through = supports.filter { !$0["direct"].isTrue }
        VStack(alignment: .leading, spacing: 3) {
            ForEach(Array(direct.enumerated()), id: \.offset) { _, s in row(s) }
            if !through.isEmpty {
                if all || direct.isEmpty {
                    Text("Through these").font(.caption).foregroundStyle(.secondary).padding(.top, 4)
                    ForEach(Array(through.enumerated()), id: \.offset) { _, s in row(s) }
                } else {
                    Button("and \(through.count) through \(direct.count == 1 ? "it" : "them")") { all = true }
                        .buttonStyle(.link)
                        .font(.callout)
                }
            }
        }
    }

    private func row(_ s: JSON) -> some View {
        Button { jump(s["element"].str) } label: {
            HStack(spacing: 8) {
                Text(s["heading"].str).font(.callout).lineLimit(1)
                Spacer(minLength: 6)
                FootingMark(name: s["footing"].str)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// How a statement is established in the paper, in a word.
struct FootingMark: View {
    let name: String

    var body: some View {
        if let v = Footing(rawValue: name)?.verdict { Badge(text: v.word, cls: v.cls.rawValue) }
    }
}

/// Where each hypothesis of a statement enters its proof.
struct HypothesisPlaces: View {
    let places: [JSON]
    let heading: (String) -> String
    let reveal: (Int) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            ForEach(Array(places.enumerated()), id: \.offset) { _, h in
                FlowLayout(spacing: 5) {
                    ConceptLink(id: h["concept"].str, name: h["name"].string).font(.callout)
                    if let first = h["steps"][0].int {
                        Button(ReadingText.place(h, heading: heading)) { reveal(first) }
                            .buttonStyle(.plain)
                            .font(.callout)
                            .foregroundStyle(.secondary)
                    } else {
                        Text(ReadingText.place(h, heading: heading)).font(.callout).foregroundStyle(.secondary)
                    }
                }
            }
        }
    }
}

/// The works that proofs of a paper take results from.
struct ImportedWorks: View {
    let keys: [String]
    let analysis: JSON

    var body: some View {
        let texts = Dictionary(analysis["reading"]["imports"].array.map { ($0["key"].str, $0["text"].str) }, uniquingKeysWith: { a, _ in a })
        VStack(alignment: .leading, spacing: 8) {
            ForEach(keys, id: \.self) { key in
                let work = analysis["cited"][key]
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        WorkLink(key: key, work: work).font(.system(size: 11.5, design: .monospaced))
                        if let v = PaperText.standing(work) { Badge(text: v.word, cls: v.cls.rawValue) }
                    }
                    if let text = texts[key], !text.isEmpty {
                        Text(text).font(.caption).foregroundStyle(.secondary).lineLimit(3).fixedSize(horizontal: false, vertical: true)
                    }
                    ForEach(work["reported"].strings, id: \.self) { r in
                        Text(r).font(.caption).foregroundStyle(Color.bad).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
    }
}
