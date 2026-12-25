import KurtKit
import SwiftUI

/// How much security a proof leaves: the work at which its bound reaches 1,
/// against the target, the terms that decide it, and what would have to
/// grow.
struct MarginsView: View {
    let margins: JSON

    var body: some View {
        let target = margins["target"].double ?? 128
        VStack(alignment: .leading, spacing: 12) {
            SectionTitle("Security")
            figure(target)
            if !margins["terms"].array.isEmpty { TermBars(terms: margins["terms"].array, target: target) }
            VStack(alignment: .leading, spacing: 5) {
                ForEach(Array(remarks(target).enumerated()), id: \.offset) { _, line in
                    Text(line).font(.callout).fixedSize(horizontal: false, vertical: true)
                }
                scripted(margins["premise"].str, size: 10, prose: true) { .system(size: $0) }
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    @ViewBuilder
    private func figure(_ target: Double) -> some View {
        if let level = margins["level"].double {
            let d = margins["margin"].double ?? level - target
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(Bits.text(level)).font(.system(size: 34, weight: .semibold)).foregroundStyle(Color.ink)
                Text(Bits.text(level) == "1" ? "bit" : "bits").foregroundStyle(.secondary)
                Badge(text: Bits.margin(d, target: target), cls: d > -0.05 ? "ok" : "open").padding(.leading, 6)
            }
        } else {
            Text("No amount of work helps the attacker: no term of the bound grows with it.").font(.callout)
        }
    }

    private func remarks(_ target: Double) -> [String] {
        var out: [String] = []
        if let e = margins["online"].double {
            let from = margins["online_terms"].array.map { $0[0].str }.joined(separator: " + ")
            out.append("Besides, the attacker succeeds with probability \(Bits.power(e)) however little it computes: \(from).")
        }
        if let l = margins["claim_level"].double { out.append("The claimed bound on its own gives \(Bits.count(l)).") }
        let needs = margins["needs"].array.map { n in
            let (now, needed) = (Bits.text(n["now"].double ?? 0), Bits.text(n["needed"].double ?? 0))
            return n["problem"].isTrue ? "\(n["name"].str) at \(needed) bits instead of \(now)" : "\(n["name"].str) = \(needed) instead of \(now)"
        }
        if !needs.isEmpty { out.append("\(Bits.text(target)) bits take \(listed(needs)).") }
        let stuck = margins["stuck"].strings
        if !stuck.isEmpty { out.append("No parameter of the proof makes \(listed(stuck)) small enough.") }
        return out
    }
}

/// The terms of a bound on one scale of bits, the deciding one in colour,
/// each against the target.
private struct TermBars: View {
    let terms: [JSON]
    let target: Double

    var body: some View {
        let top = max(target, terms.compactMap { $0["level"].double }.max() ?? 0) * 1.03
        VStack(alignment: .leading, spacing: 11) {
            ForEach(Array(terms.enumerated()), id: \.offset) { _, t in row(t, top) }
            HStack(spacing: 5) {
                Rectangle().fill(Color.ink2).frame(width: 1.5, height: 10)
                Text("target, \(Bits.text(target)) bits").font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private func row(_ t: JSON, _ top: Double) -> some View {
        let level = t["level"].double ?? 0
        return VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(t["term"].str).font(.system(size: 12, design: .monospaced)).lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                Spacer(minLength: 8)
                Text(Bits.text(level)).font(.callout.monospacedDigit().weight(t["binds"].isTrue ? .semibold : .regular))
            }
            GeometryReader { g in
                ZStack(alignment: .leading) {
                    UnevenRoundedRectangle(bottomTrailingRadius: 3.5, topTrailingRadius: 3.5)
                        .fill(t["binds"].isTrue ? Color.kurtAccent : Color.faint)
                        .frame(width: max(2, g.size.width * min(1, max(0, level / top))), height: 7)
                    Rectangle().fill(Color.ink2).frame(width: 1.5, height: 13).offset(x: g.size.width * target / top)
                }
                .frame(height: 13)
            }
            .frame(height: 13)
            Text(detail(t, level)).font(.caption).foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
    }

    private func detail(_ t: JSON, _ level: Double) -> String {
        let on = listed(t["problems"].strings)
        let loss = t["loss"].double ?? 0
        let price = on.isEmpty ? "found by search" : loss > 0.05
            ? "\(on) at \(Bits.text(level + loss)) bits, less \(Bits.text(loss)) lost in the reduction" : "\(on) at \(Bits.text(level)) bits"
        return price + (t["binds"].isTrue ? "; decides the level" : "; \(Bits.count(t["reserve"].double ?? 0)) to spare")
    }
}

/// What the check of a proof takes on trust: the argument of each hop.
struct ProofObligations: View {
    let steps: [JSON]
    let goto: (Int) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            SectionTitle("Left to prove")
            ForEach(Array(steps.enumerated()), id: \.offset) { _, s in
                Button { if let l = s["line"].int { goto(l) } } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Text("\(s["from"].str) → \(s["to"].str)")
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(.secondary)
                            .frame(minWidth: 62, alignment: .leading)
                        Text(s["lemma"].str).font(.callout).multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Line \(s["line"].int ?? 0)")
            }
        }
    }
}

/// Whether the check of a proof notices errors put into it on purpose.
struct PlantedErrors: View {
    let planted: [JSON]
    let goto: (Int) -> Void
    @State private var open = false

    var body: some View {
        let missed = planted.filter { !$0["noticed"].isTrue }
        DisclosureGroup(isExpanded: $open) {
            VStack(alignment: .leading, spacing: 7) {
                Text("Kurt breaks the proof on purpose, one place at a time, to see whether its check still tells right from wrong.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                ForEach(Array((missed + planted.filter { $0["noticed"].isTrue }).enumerated()), id: \.offset) { _, p in
                    Button { if let l = p["line"].int { goto(l) } } label: { row(p) }.buttonStyle(.plain).help("Line \(p["line"].int ?? 0)")
                }
            }
            .padding(.top, 6)
        } label: {
            Label {
                Text(missed.isEmpty
                    ? (planted.count == 1 ? "The error planted in the proof was noticed" : "All \(planted.count) errors planted in the proof were noticed")
                    : "\(missed.count) of \(planted.count) errors planted in the proof went unnoticed")
            } icon: {
                Image(systemName: missed.isEmpty ? "checkmark.shield" : "exclamationmark.shield")
            }
            .font(.callout)
            .foregroundStyle(missed.isEmpty ? Color.ok : Color.warn)
        }
    }

    private func row(_ p: JSON) -> some View {
        let noticed = p["noticed"].isTrue
        return HStack(alignment: .firstTextBaseline, spacing: 7) {
            Image(systemName: noticed ? "checkmark" : "questionmark").font(.system(size: 9, weight: .bold)).foregroundStyle(noticed ? Color.ok : Color.warn).frame(width: 12)
            VStack(alignment: .leading, spacing: 2) {
                Text(p["error"].str).font(.callout).multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
                if let m = p["meaning"].string { Text(m).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
            }
        }
        .contentShape(Rectangle())
    }
}
