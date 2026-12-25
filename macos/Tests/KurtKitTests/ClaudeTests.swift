import Foundation
import XCTest

@testable import KurtKit

final class ClaudeTests: XCTestCase {
    func testWhoPaysAndHowMuch() {
        XCTAssertEqual(ClaudeText.account(["kind": "variable", "name": "ANTHROPIC_API_KEY"]), "The key in ANTHROPIC_API_KEY")
        XCTAssertEqual(ClaudeText.account(["kind": "login", "name": "default"]), "Your login with ant (default)")
        XCTAssertNil(ClaudeText.account(.null))
        XCTAssertEqual(ClaudeText.price(["usual": 0.954, "most": 3.78]), "Usually about $0.95, at most $3.78")
        XCTAssertEqual(ClaudeText.price(.null), "Kurt does not know what this model costs")
        XCTAssertEqual(ClaudeText.dollars(0.001), "less than $0.01")
        XCTAssertEqual(ClaudeText.sent(["kind": "pdf", "pages": 1]), "1 page")
        XCTAssertEqual(ClaudeText.sent(["kind": "latex", "files": 3]), "its LaTeX source, 3 files")
    }

    func testHowFarItIs() {
        XCTAssertEqual(ClaudeText.progress(["phase": "reading"]), "Claude reads the paper")
        XCTAssertEqual(ClaudeText.progress(["phase": "writing", "words": 1]), "Claude writes the explanation: 1 word")
        XCTAssertEqual(ClaudeText.progress(["phase": "checking", "words": 800, "corrections": 2]), "Claude checks it against the paper: 2 corrections")
        XCTAssertEqual(ClaudeText.progress(["phase": "writing", "stopping": true]), "Stopping")
        XCTAssertEqual(ClaudeText.time(5), "0:05")
        XCTAssertEqual(ClaudeText.time(725), "12:05")
    }

    func testWhatCameOfIt() {
        let done: JSON = ["words": 823, "corrections": 2, "bill": ["dollars": 0.34], "result": ["check": ["kind": "done"]]]
        XCTAssertEqual(ClaudeText.outcome(done), "823 words, 2 corrections by a second reading, $0.34.")
        let cut: JSON = ["words": 90, "corrections": 0, "result": ["cut": "it became too long", "check": ["kind": "missing", "why": "the network is gone"]]]
        XCTAssertEqual(ClaudeText.outcome(cut), "90 words, 0 corrections by a second reading. The end is missing: it became too long. It was not checked to the end: the network is gone.")
        let lost: JSON = ["words": 1, "corrections": 1, "result": ["check": ["kind": "done"], "missing": ["Lemma 9", "Section 7"]]]
        XCTAssertEqual(ClaudeText.outcome(lost), "1 word, 1 correction by a second reading. It names places that Kurt did not find in the paper: Lemma 9, Section 7.")
        XCTAssertEqual(ClaudeText.failure(["error": "the login has ended", "bill": ["dollars": 0]]), "The login has ended")
        XCTAssertEqual(ClaudeText.failure(["error": "stopped", "bill": ["dollars": 0.12]]), "Stopped ($0.12 were spent)")
    }

    func testLanguagesThatCanBeSet() {
        let ids = { (preferred: [String]) in Tongue.known(preferred).map(\.id) }
        XCTAssertEqual(ids(["en-GB"]), ["English"])
        XCTAssertEqual(ids(["zh-Hant-TW", "zh-HK", "zh-Hans-CN", "ja-JP", "ko", "ru", "de-AT", "fr"]), ["English", "Traditional Chinese", "Simplified Chinese", "Japanese", "Korean", "Russian", "German", "French"])
        XCTAssertEqual(ids(["vi-VN", "ar", "he", "th", "el"]), ["English"])
        XCTAssertEqual(Tongue.known(["de-DE"]).last?.name, "Deutsch")
    }

    func testPlacesInAPaper() {
        let analysis: JSON = [
            "elements": [["id": "a", "heading": "Definition 2.3 (Commitment)"], ["id": "b", "heading": "Theorem 3.2"]],
            "sections": [["number": "3", "title": "The construction"], ["number": "A.1", "title": "Proofs"]],
        ]
        XCTAssertEqual(PaperPlace(name: "Theorem 3.2.").statement(in: analysis)?["id"].string, "b")
        XCTAssertEqual(PaperPlace(name: "definition  2.3").statement(in: analysis)?["id"].string, "a")
        XCTAssertNil(PaperPlace(name: "Theorem 3").statement(in: analysis))
        XCTAssertNil(PaperPlace(page: 4).statement(in: analysis))
        XCTAssertEqual(PaperPlace(name: "Section 3").section(in: analysis)?["title"].string, "The construction")
        XCTAssertEqual(PaperPlace(name: "Appendix A.1").section(in: analysis)?["title"].string, "Proofs")
        XCTAssertNil(PaperPlace(name: "Theorem 3").section(in: analysis))
    }

    func testLinksToFiles() {
        XCTAssertEqual(Paths.resolve("paper.pdf", from: "notes/new"), "notes/new/paper.pdf")
        XCTAssertEqual(Paths.resolve("../../papers/./x.pdf", from: "notes/new"), "papers/x.pdf")
        XCTAssertNil(Paths.resolve("../x.pdf", from: ""))
        XCTAssertNil(Paths.resolve("/etc/passwd", from: "notes"))
        XCTAssertNil(Paths.resolve("..", from: "notes"))
        let paths: Set<String> = ["a/100%25.pdf", "a/two words.pdf", "a/x.pdf"]
        let file = { (link: String) in PaperPlace.file(link, from: "a") { paths.contains($0) } }
        XCTAssertEqual(file("100%25.pdf"), "a/100%25.pdf")
        XCTAssertEqual(file("two%20words.pdf"), "a/two words.pdf")
        XCTAssertNil(file("gone.pdf"))
        XCTAssertNil(file("../../x.pdf"))
    }

    func testAKeyIsKeptInTheKeychain() throws {
        let secret = Secret(service: "expert.kurt.tests", account: UUID().uuidString)
        defer { secret.forget() }
        XCTAssertNil(secret.read())
        do { try secret.write("one") } catch { throw XCTSkip("no keychain here: \(error.localizedDescription)") }
        XCTAssertEqual(secret.read(), "one")
        try secret.write("two")
        XCTAssertEqual(secret.read(), "two")
        secret.forget()
        XCTAssertNil(secret.read())
    }

    func testAddressesThatMayBeFollowed() {
        XCTAssertNotNil(Address.web("https://eprint.iacr.org/2020/1"))
        XCTAssertNotNil(Address.web(" mailto:someone@example.org "))
        for bad in ["file:///etc/passwd", "javascript:alert(1)", "x-apple.systempreferences:", "paper.pdf", ""] {
            XCTAssertNil(Address.web(bad), bad)
        }
        XCTAssertNil(Address.web(nil as String?))
    }

    func testLinksToConcepts() {
        XCTAssertEqual(Address.concept(URL(string: "kurt://concept/7VZBEH")), "7VZBEH")
        XCTAssertEqual(Address.concept(URL(string: "KURT://Concept/7vzbeh/")), "7vzbeh")
        XCTAssertEqual(Address.concept(URL(string: "kurt://concept/7VZBEH?from=paper#top")), "7VZBEH")
        XCTAssertEqual(Address.concept(URL(string: "kurt:concept/one-way%20function")), "one-way function")
        for bad in ["https://kurt.expert/concept/7VZBEH", "kurt://paper/2020/1", "kurt://concept/", "kurt://concept/a/b", "kurt:"] {
            XCTAssertNil(Address.concept(URL(string: bad)), bad)
        }
        XCTAssertNil(Address.concept(nil))
    }
}
