import KurtKit
import XCTest

final class PageTextTests: XCTestCase {
    private func found(_ words: String, on page: String) -> [String] {
        PageText(page).places(of: words).map { (page as NSString).substring(with: $0) }
    }

    func testWordsAsLinesBreakThem() {
        XCTAssertEqual(found("identification protocol", on: "the Schnorr iden-\ntification\nprotocol is"), ["iden-\ntification\nprotocol"])
        XCTAssertEqual(found("fiat shamir", on: "the Fiat\u{2013}Shamir transform"), ["Fiat\u{2013}Shamir"])
        let page = "Zero-knowledge, zero\nknowledge and zero-\nknowledge"
        let all = ["Zero-knowledge", "zero\nknowledge", "zero-\nknowledge"]
        XCTAssertEqual(found("zero knowledge", on: page), all)
        XCTAssertEqual(found("Zero-Knowledge", on: page), all)
        // As typed half, and as copied from a page that breaks it elsewhere.
        XCTAssertEqual(found("zero-", on: page), ["Zero", "zero", "zero"])
        XCTAssertEqual(found("com-\nmitment", on: "a commit-\nment"), ["commit-\nment"])
    }

    func testLetters() {
        XCTAssertEqual(found("finite field", on: "of \u{FB01}nite  \u{FB01}elds, a finite field"), ["\u{FB01}nite  \u{FB01}eld", "finite field"])
        XCTAssertEqual(found("hastad", on: "Johan Håstad, J. H\u{02DA}astad and Ha\u{030A}stad"), ["Håstad", "H\u{02DA}astad", "Ha\u{030A}stad"])
        XCTAssertEqual(found("Håstad", on: "by Hastad"), ["Hastad"])
        XCTAssertEqual(found("naor's", on: "Naor\u{2019}s commitment"), ["Naor\u{2019}s"])
        XCTAssertEqual(found("adv", on: "𝐀𝐝𝐯 and Adv"), ["𝐀𝐝𝐯", "Adv"])
        XCTAssertEqual(found("零知識", on: "關於零知\n識證明，零知識"), ["零知\n識", "零知識"])
    }

    func testSigns() {
        XCTAssertEqual(found("n-1", on: "n \u{2212} 1 or n-1, but not n 1"), ["n \u{2212} 1", "n-1"])
        XCTAssertEqual(found("Pr[G0 = 1]", on: "so |Pr[G0=1] is"), ["Pr[G0=1]"])
        XCTAssertEqual(found("lemma 2.4", on: "Lemma\n2.4. If"), ["Lemma\n2.4"])
        XCTAssertEqual(found("aa", on: "aaaaa"), ["aa", "aa"])
    }

    func testNothing() {
        for words in ["", "  ", "-", "\n"] { XCTAssertEqual(found(words, on: "a page - of words"), []) }
        XCTAssertEqual(found("page", on: ""), [])
        XCTAssertEqual(found("words that go on", on: "a page of words"), [])
        XCTAssertTrue(PageText(" - ").isEmpty)
    }
}
