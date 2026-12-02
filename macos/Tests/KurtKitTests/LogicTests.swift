import Foundation
import XCTest

@testable import KurtKit

final class LogicTests: XCTestCase {
    func testScriptsInStatementText() {
        XCTAssertEqual(scriptParts("Adv^{prg}_G(D_1) ≤ 2^{-n}"), [
            .text("Adv"),
            .script(sup: true, body: [.text("prg")]),
            .script(sup: false, body: [.text("G")]),
            .text("(D"),
            .script(sup: false, body: [.text("1")]),
            .text(") ≤ 2"),
            .script(sup: true, body: [.text("-n")]),
        ])
        XCTAssertEqual(scriptParts("Adv^prg_G and 2^-n"), [
            .text("Adv"), .script(sup: true, body: [.text("prg")]), .script(sup: false, body: [.text("G")]),
            .text(" and 2"), .script(sup: true, body: [.text("-n")]),
        ])
        XCTAssertEqual(scriptParts("{0,1}^{ℓ(n)}"), [.text("{0,1}"), .script(sup: true, body: [.text("ℓ(n)")])])
        // Not scripts: a lone caret, an empty group, snake_case at a space.
        XCTAssertEqual(scriptParts("x ^ y and a_"), [.text("x ^ y and a_")])
    }

    func testFilesAreKnownByTheirExtension() {
        XCTAssertEqual(Paths.kind("papers/a.pdf"), .pdf)
        XCTAssertEqual(Paths.kind("paper.TEX"), .tex)
        XCTAssertEqual(Paths.kind("proofs/Naor.lean"), .formal)
        XCTAssertEqual(Paths.kind("refs.bib"), .text)
        XCTAssertEqual(Paths.kind("Makefile"), .text)
        XCTAssertEqual(Paths.kind("movie.mov"), .other)
        XCTAssertEqual(Paths.dirname("a/b/c.tex"), "a/b")
        XCTAssertEqual(Paths.dirname("c.tex"), "")
        XCTAssertEqual(Paths.fresh("paper.tex", taken: ["paper.tex", "paper 2.tex"]), "paper 3.tex")
        XCTAssertEqual(Paths.fresh("notes", taken: ["notes"]), "notes 2")
    }

    func testTheInputTellsQuestionsFromFilesAndPapers() {
        XCTAssertTrue(Paths.looksLikeQuestion("Does OWF imply PKE?"))
        XCTAssertTrue(Paths.looksLikeQuestion("implies_bb(owf, X)"))
        XCTAssertFalse(Paths.looksLikeQuestion("paper"))
        XCTAssertTrue(Paths.isPaperReference("2024/1234"))
        XCTAssertTrue(Paths.isPaperReference("arXiv:2301.01234v2"))
        XCTAssertTrue(Paths.isPaperReference("https://eprint.iacr.org/2020/1"))
        XCTAssertFalse(Paths.isPaperReference("one-way functions"))
        XCTAssertEqual(Paths.newFileName("new notes.hop", existing: []), "notes.hop")
        XCTAssertEqual(Paths.newFileName("proof.v", existing: []), "proof.v")
        XCTAssertNil(Paths.newFileName("proof.v", existing: ["proof.v"]))
    }

    func testFuzzyMatchingPrefersNamesAndRuns() {
        XCTAssertGreaterThan(fuzzyScore("pap", "kurt-example/paper.tex"), fuzzyScore("pap", "kurt-example/a/p/a/p.tex"))
        XCTAssertGreaterThan(fuzzyScore("hid", "kurt-example/hiding.hop"), 0)
        XCTAssertEqual(fuzzyScore("zzz", "paper.tex"), -1)
    }

    func testVerdictsOfStatements() {
        let analysis: JSON = [
            "claims": [
                ["claim": ["element": "t1"], "checks": [["status": "separated"]]],
                ["claim": ["element": "t2"], "checks": [["status": "known"]]],
            ],
            "game_sketches": [["element": "t3", "check": ["claim_holds": false]]],
        ]
        XCTAssertEqual(Verdict.of(analysis, "t1").cls, .bad)
        XCTAssertEqual(Verdict.of(analysis, "t1").word, "ruled out")
        XCTAssertEqual(Verdict.of(analysis, "t2").cls, .ok)
        XCTAssertEqual(Verdict.of(analysis, "t3").word, "bound does not add up")
        XCTAssertEqual(Verdict.of(analysis, "t4"), .none)
    }

    func testLinksSurviveARoundTrip() {
        let link = PaperLink(
            id: "link-1", kind: "theorem", status: "partial", relation: "closeMatch",
            subject: .init(page: 3, rect: [0.1, 0.2, 0.5, 0.05], quads: [[0.1, 0.2, 0.6, 0.2, 0.6, 0.25, 0.1, 0.25]], text: "Theorem 3.2"),
            object: [.init(type: "lean", path: "proofs/Naor.lean", lines: 12...18, declaration: "naor_hiding")],
            note: "binding only"
        )
        let doc = PaperLink.document([link], source: "paper.pdf")
        XCTAssertEqual(doc["schema"].string, "kurt/links")
        let back = PaperLink.parse(try! JSON(data: doc.data()))
        XCTAssertEqual(back, [link])
    }

    func testOverlayBundlesAreRead() throws {
        let bundle = try JSON(data: Data("""
        {"annotations": [{"annotation": {
          "id": "a1", "status": "formalized",
          "subject": [{"type": "pdf", "location": {"page": 2, "rect": [0.1, 0.1, 0.3, 0.02]}, "text": "Lemma 2.4"}],
          "object": {"type": "lean", "destination": {"href": "https://github.com/x/y/blob/abc/N.lean", "fragment": "L10-L14"}, "declaration": {"id": "lemma_2_4"}}
        }}]}
        """.utf8))
        let links = PaperLink.parse(bundle)
        XCTAssertEqual(links.count, 1)
        XCTAssertEqual(links[0].subject.page, 2)
        XCTAssertEqual(links[0].object[0].lines, 10...14)
        XCTAssertEqual(links[0].object[0].declaration, "lemma_2_4")
        XCTAssertEqual(links[0].object[0].href, "https://github.com/x/y/blob/abc/N.lean")
    }
}
