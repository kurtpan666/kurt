import KurtKit
import XCTest

final class ReadingTests: XCTestCase {
    func testFootingInWords() {
        XCTAssertEqual(Footing.summary(["cited": 1, "proved": 2, "sketched": 1]), "2 with a proof, 1 taken from the literature and 1 only sketched")
        XCTAssertEqual(Footing.summary(["unproved": 3]), "3 without a proof")
        XCTAssertEqual(Footing.summary([:]), "")
        XCTAssertEqual(Footing(rawValue: "sketched")?.verdict, Verdict(cls: .open, word: "sketch only"))
    }

    func testBitsInWords() {
        XCTAssertEqual(Bits.text(127), "127")
        XCTAssertEqual(Bits.text(80.41503749927884), "80.4")
        XCTAssertEqual(Bits.count(1.02), "1 bit")
        XCTAssertEqual(Bits.power(-121.50814690367032), "2^−121.5")
        XCTAssertEqual(Bits.margin(-1, target: 128), "1 bit short of the target of 128")
        XCTAssertEqual(Bits.margin(0.01, target: 128), "meets the target of 128")
        XCTAssertEqual(Bits.margin(72.35, target: 128), "72.4 bits above the target of 128")
    }

    func testPlacesOfHypotheses() {
        let name = { (x: String) in x == "lemma-2.4" ? "Lemma 2.4" : x }
        XCTAssertEqual(ReadingText.place(["steps": [4, 6], "through": []], heading: name), "steps 5 and 7")
        XCTAssertEqual(ReadingText.place(["steps": [0], "through": ["lemma-2.4"]], heading: name), "step 1, and through Lemma 2.4")
        XCTAssertEqual(ReadingText.place(["steps": [], "through": ["lemma-2.4"]], heading: name), "only through Lemma 2.4")
        XCTAssertEqual(ReadingText.place(["steps": [], "through": []], heading: name), "not seen in the proof")
    }

    func testNeedles() {
        XCTAssertEqual(
            ReadingText.needles("In Game G_1 we replace G(s) by a uniform string u; by Lemma 2.4 and Definition 2.2, |Pr[G_0]| ≤ 1."),
            ["by a uniform string"]
        )
        XCTAssertEqual(
            ReadingText.needles("The claim follows by the triangle inequality. We use (as in the paper) nothing else."),
            ["The claim follows by the triangle inequality", "as in the paper"]
        )
        XCTAssertEqual(ReadingText.needles("x = y + z."), [])
    }

    func testLinesOfSentences() {
        let source = "\\begin{proof}\nWe argue. The claim\nfollows by~the triangle\ninequality.\n\\end{proof}\nThe claim follows by the triangle inequality."
        XCTAssertEqual(ReadingText.line(of: "The claim follows by the triangle inequality.", in: source, lines: 1...5), 2)
        XCTAssertEqual(ReadingText.line(of: "The claim follows by the triangle inequality.", in: source, lines: 5...40), 6)
        XCTAssertNil(ReadingText.line(of: "Nothing of this kind is here.", in: source, lines: 1...5))
        XCTAssertNil(ReadingText.line(of: "The claim follows by the triangle inequality.", in: source, lines: 9...12))
    }

    func testHeadingsOnAPage() {
        let page = "and by Theorem 3.2 this holds, as\nTheorem 3.2 says.\nTheorem 3.21. Another one.\n  Theorem\n3.2 (Hiding). Let G be\n4 Naor\u{2019}s commitment\nas the title Naor's commitment says"
        func found(_ heading: String) -> String? { ReadingText.heading(heading, in: page).map { String(page[$0.lowerBound...].prefix(24)) } }
        XCTAssertEqual(found("Theorem 3.2"), "  Theorem\n3.2 (Hiding). ")
        XCTAssertEqual(found("Theorem 3.21"), "Theorem 3.21. Another on")
        XCTAssertEqual(found("Naor's commitment"), "4 Naor\u{2019}s commitment\nas t")
        XCTAssertEqual(found("this holds"), "this holds, as\nTheorem 3")
        XCTAssertNil(found("Theorem 3"))
        XCTAssertNil(found("Lemma 1"))
        XCTAssertNil(found(""))
    }

    func testAssertedWords() {
        let p = ReadingText.parts(["text": "It is easy to see that f is one-way.", "asserted": "It is easy to see"])
        XCTAssertEqual(p.before, "")
        XCTAssertEqual(p.asserted, "It is easy to see")
        XCTAssertEqual(p.after, " that f is one-way.")
        XCTAssertEqual(ReadingText.parts(["text": "Done."]).before, "Done.")
    }
}
