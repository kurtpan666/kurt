import Foundation
import Security

/// What the interface says about Claude: who pays, what is sent, how far an
/// explanation is and what came of it. The engine's answers are documented
/// in `api/claude.rs`.
public enum ClaudeText {
    /// On whose account Claude works; nil without access.
    public static func account(_ access: JSON) -> String? {
        switch access["kind"].string {
        case "key": return "Your API key"
        case "variable": return "The key in \(access["name"].str)"
        case "login": return "Your login with ant (\(access["name"].str))"
        default: return nil
        }
    }

    public static func dollars(_ amount: Double) -> String {
        amount > 0 && amount < 0.005 ? "less than $0.01" : String(format: "$%.2f", amount)
    }

    /// What an explanation will cost.
    public static func price(_ estimate: JSON) -> String {
        guard let usual = estimate["usual"].double, let most = estimate["most"].double else {
            return "Kurt does not know what this model costs"
        }
        return "Usually about \(dollars(usual)), at most \(dollars(most))"
    }

    /// What of a paper goes to Anthropic.
    public static func sent(_ sent: JSON) -> String {
        if sent["kind"].string == "pdf" { return counted(sent["pages"].int ?? 1, "page") }
        let files = sent["files"].int ?? 1
        return files > 1 ? "its LaTeX source, \(files) files" : "its LaTeX source"
    }

    /// How far it is, in one line.
    public static func progress(_ state: JSON) -> String {
        if state["stopping"].isTrue { return "Stopping" }
        switch state["phase"].string {
        case "writing":
            let words = state["words"].int ?? 0
            return "Claude writes the explanation" + (words > 0 ? ": \(counted(words, "word"))" : "")
        case "checking":
            let found = state["corrections"].int ?? 0
            return "Claude checks it against the paper" + (found > 0 ? ": \(counted(found, "correction"))" : "")
        default:
            return "Claude reads the paper"
        }
    }

    /// `0:42`, `12:05`.
    public static func time(_ seconds: Int) -> String {
        String(format: "%d:%02d", seconds / 60, seconds % 60)
    }

    /// What was written, once it is done.
    public static func outcome(_ state: JSON) -> String {
        var parts = [counted(state["words"].int ?? 0, "word"), "\(counted(state["corrections"].int ?? 0, "correction")) by a second reading"]
        if let cost = state["bill"]["dollars"].double { parts.append(dollars(cost)) }
        var text = parts.joined(separator: ", ") + "."
        let result = state["result"]
        if let why = result["cut"].string { text += " The end is missing: \(why)." }
        if let why = result["check"]["why"].string { text += " It was not checked to the end: \(why)." }
        let missing = result["missing"].strings
        if !missing.isEmpty { text += " It names places that Kurt did not find in the paper: \(missing.joined(separator: ", "))." }
        return text
    }

    /// Why nothing came of it, and what that cost.
    public static func failure(_ state: JSON) -> String {
        var text = sentence(state["error"].string ?? "nothing came of it")
        if let cost = state["bill"]["dollars"].double, cost > 0 { text += " (\(dollars(cost)) were spent)" }
        return text
    }

    /// The engine's messages begin in small letters.
    public static func sentence(_ text: String) -> String { text.prefix(1).uppercased() + String(text.dropFirst()) }

    static func counted(_ n: Int, _ what: String) -> String { "\(n.formatted()) \(what)\(n == 1 ? "" : "s")" }
}

/// For whom an explanation is written, as the engine names them.
public enum Audience: String, CaseIterable, Identifiable, Sendable {
    case undergraduate, graduate, researcher

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .undergraduate: return "An undergraduate student"
        case .graduate: return "A graduate student"
        case .researcher: return "A researcher in the field"
        }
    }
}

/// A language to have something written in.
public struct Tongue: Identifiable, Hashable, Sendable {
    /// Its name in English, as Claude is told.
    public let id: String
    /// Its own name for itself.
    public let name: String

    public static let english = Tongue(id: "English", name: "English")

    /// English, and those of `preferred` that LaTeX can set without further
    /// ado, in this order. They are given as the system does: `zh-Hant-TW`.
    public static func known(_ preferred: [String]) -> [Tongue] {
        let scripts: Set<String> = ["Latn", "Cyrl", "Hans", "Hant", "Jpan", "Kore"]
        var out = [english]
        for id in preferred {
            let whole = Locale.Language(identifier: id).maximalIdentifier.split(whereSeparator: { $0 == "-" || $0 == "_" }).map(String.init)
            // Vietnamese letters need an encoding of their own.
            guard let code = whole.first, code != "vi", let script = whole.first(where: { $0.count == 4 }), scripts.contains(script) else { continue }
            let short = code == "zh" ? "zh-\(script)" : code
            guard let own = Locale(identifier: short).localizedString(forIdentifier: short),
                  let english = Locale(identifier: "en").localizedString(forLanguageCode: code) else { continue }
            let kind = script == "Hant" ? "Traditional " : script == "Hans" ? "Simplified " : ""
            let tongue = Tongue(id: kind + english, name: own.prefix(1).uppercased() + String(own.dropFirst()))
            if !out.contains(where: { $0.id == tongue.id }) { out.append(tongue) }
        }
        return out
    }
}

/// Where a document sends its reader in another file: `Lemma 5`, on page 4.
public struct PaperPlace: Equatable, Sendable {
    public let name: String
    public let page: Int?

    public init(name: String = "", page: Int? = nil) {
        self.name = name
        self.page = page
    }

    /// The statement of an analysed paper that has this name.
    public func statement(in analysis: JSON) -> JSON? {
        let wanted = PaperPlace.plain(name)
        guard !wanted.isEmpty else { return nil }
        return analysis["elements"].array.first { e in
            PaperPlace.plain(e["heading"].str.components(separatedBy: " (")[0]) == wanted
        }
    }

    /// The section of an analysed paper that has this name.
    public func section(in analysis: JSON) -> JSON? {
        let words = PaperPlace.plain(name).split(separator: " ")
        guard words.count == 2, ["section", "appendix", "sec", "§"].contains(String(words[0])) else { return nil }
        return analysis["sections"].array.first { $0["number"].str.lowercased() == words[1] }
    }

    /// Small letters, single blanks, and no full stop at the end.
    private static func plain(_ s: String) -> String {
        s.lowercased().split(whereSeparator: \.isWhitespace).joined(separator: " ").trimmingCharacters(in: CharacterSet(charactersIn: ".:, "))
    }

    /// The file of the workspace that a link in a document of the folder
    /// `dir` leads to: as it stands, or with `%20` for a blank. Nil when
    /// there is none, or when the link leads out of the workspace.
    public static func file(_ link: String, from dir: String, exists: (String) -> Bool) -> String? {
        [link, link.removingPercentEncoding ?? link].compactMap { Paths.resolve($0, from: dir) }.first(where: exists)
    }
}

/// Addresses that a document gives. Whoever wrote it chose them, so only
/// those that a browser or a mail program opens are followed.
public enum Address {
    public static func web(_ url: URL?) -> URL? {
        guard let url, let scheme = url.scheme?.lowercased(), ["http", "https", "mailto"].contains(scheme) else { return nil }
        return url
    }

    public static func web(_ text: String?) -> URL? {
        web(text.flatMap { URL(string: $0.trimmingCharacters(in: .whitespacesAndNewlines)) })
    }

    /// What a link to a concept names: `kurt://concept/7VZBEH` gives
    /// `7VZBEH`, an ID, or a symbol or a name as written. Nil for any other
    /// address.
    public static func concept(_ url: URL?) -> String? {
        guard let url, url.scheme?.lowercased() == "kurt" else { return nil }
        var rest = Substring(url.absoluteString.dropFirst("kurt:".count))
        if rest.hasPrefix("//") { rest = rest.dropFirst(2) }
        guard rest.lowercased().hasPrefix("concept/") else { return nil }
        rest = rest.dropFirst("concept/".count)
        if let end = rest.firstIndex(where: { $0 == "?" || $0 == "#" }) { rest = rest[..<end] }
        while rest.hasSuffix("/") { rest = rest.dropLast() }
        let name = (String(rest).removingPercentEncoding ?? String(rest)).trimmingCharacters(in: .whitespaces)
        return name.isEmpty || name.contains("/") ? nil : name
    }
}

/// A secret in the login keychain, where other programs cannot read it
/// without asking.
public struct Secret: Sendable {
    let service: String
    let account: String

    public static let claude = Secret(service: "expert.kurt.Kurt", account: "Anthropic API key")

    private var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: account]
    }

    public struct Refused: LocalizedError {
        let status: OSStatus
        public var errorDescription: String? {
            "The keychain did not take the key: \(SecCopyErrorMessageString(status, nil) as String? ?? "error \(status)")"
        }
    }

    /// The secret, or nil when there is none or the person did not let Kurt
    /// have it. May ask, and waits for the answer: not for the main thread.
    public func read() -> String? {
        var q = query
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var found: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &found) == errSecSuccess, let data = found as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    public func write(_ value: String) throws {
        let data = [kSecValueData as String: Data(value.utf8)]
        var status = SecItemUpdate(query as CFDictionary, data as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(query.merging(data) { _, new in new } as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw Refused(status: status) }
    }

    public func forget() { SecItemDelete(query as CFDictionary) }
}
