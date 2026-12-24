import Foundation
import XCTest

@testable import KurtKit

final class LibraryTests: XCTestCase {
    func testFiltersBecomeParameters() {
        var f = PaperFilter()
        XCTAssertEqual(Engine.uri("/s", f.parameters(limit: 10)), "/s?limit=10&sort=newest")
        XCTAssertFalse(f.narrowed)
        f.text = "  folding "
        f.venue = "CRYPTO 2025"
        f.year = "2025"
        XCTAssertTrue(f.narrowed)
        XCTAssertEqual(
            Engine.uri("/s", f.parameters(limit: 10, offset: 20, facets: true)),
            "/s?facets=true&limit=10&offset=20&q=folding&sort=relevance&venue=CRYPTO%202025&year_from=2025&year_to=2025"
        )
        f.order = .hot
        XCTAssertEqual(f.sorting, .hot)
    }

    func testWhatIsSaidOfAPaper() {
        let paper: JSON = [
            "authors": ["Ada Example", "Blaise Sample", "Carl Case"], "date": "2025-03-02", "eprint": "2025/123",
            "standing": "broken",
            "relations": [
                ["kind": "breaks", "direction": "out", "other_title": "Another"],
                ["kind": "breaks", "direction": "in", "other_title": "An attack"],
            ],
        ]
        XCTAssertEqual(PaperText.byline(paper), "Ada Example, Blaise Sample et al. · ePrint 2025/123")
        XCTAssertEqual(PaperText.authors(paper), "Ada Example, Blaise Sample, Carl Case")
        XCTAssertEqual(PaperText.place(paper.with("venue", "CRYPTO 2024")), "CRYPTO 2024")
        XCTAssertEqual(PaperText.place(paper.with("venue", "Journal of Examples")), "Journal of Examples, 2025")
        XCTAssertEqual(PaperText.place(["arxiv": "2301.01234", "date": "2023"]), "arXiv 2301.01234, 2023")
        XCTAssertEqual(PaperText.standing(paper)?.cls, .bad)
        XCTAssertNil(PaperText.standing(["title": "A paper"]))
        XCTAssertEqual(PaperText.reports(paper).map { $0["other_title"].str }, ["An attack"])
        XCTAssertEqual(paper["relations"].array.map(PaperText.relation), ["breaks", "broken by"])
    }

    func testDatesInWords() {
        let now = When.date("2025-03-12T12:00:00Z")!
        XCTAssertEqual(When.ago("2025-03-12T11:59:40Z", now: now), "just now")
        XCTAssertEqual(When.ago("2025-03-12T11:58:50.123Z", now: now), "1 minute ago")
        XCTAssertEqual(When.ago("2025-03-12T09:30:00Z", now: now), "2 hours ago")
        XCTAssertEqual(When.ago("2025-03-09T09:30:00Z", now: now), "3 days ago")
        XCTAssertEqual(When.ago("2024-12-24T09:30:00Z", now: now), "24 December 2024")
        XCTAssertEqual(When.day("2024-12-24"), "24 December 2024")
        XCTAssertEqual(When.day("2024"), "2024")
        XCTAssertEqual(When.day(""), "")
    }

    /// The source with K cited at the bar, and the bar where the cursor is then.
    private func cited(_ marked: String) -> String {
        let at = (marked as NSString).range(of: "|").location
        let source = marked.replacingOccurrences(of: "|", with: "")
        let c = Citing.insertion(of: "K", at: at, in: source)
        let s = NSMutableString(string: source)
        s.insert(c.text, at: c.at)
        s.insert("|", at: c.cursor)
        return s as String
    }

    func testACitationFitsWhereTheCursorIs() {
        XCTAssertEqual(cited("|"), "\\cite{K}|")
        XCTAssertEqual(cited("as shown| before"), "as shown~\\cite{K}| before")
        XCTAssertEqual(cited("as shown |"), "as shown \\cite{K}|")
        XCTAssertEqual(cited("a\nas shown~|"), "a\nas shown~\\cite{K}|")
        XCTAssertEqual(cited("héllo 𝔽| \\cite{A}"), "héllo 𝔽~\\cite{K}| \\cite{A}")
        // In a citation being typed.
        XCTAssertEqual(cited("\\cite{|}"), "\\cite{K|}")
        XCTAssertEqual(cited("\\cite{| and more"), "\\cite{K}| and more")
        XCTAssertEqual(cited("\\citep[p.~3]{A|}, so"), "\\citep[p.~3]{A,K|}, so")
        XCTAssertEqual(cited("\\parencite{A,|B}"), "\\parencite{A,K|,B}")
        XCTAssertEqual(cited("\\cite{A, |} and \\cite{B}"), "\\cite{A, K|} and \\cite{B}")
        // Behind one, as when several papers are cited in a row.
        XCTAssertEqual(cited("by \\cite{A}|."), "by \\cite{A,K}|.")
        // Once is enough.
        XCTAssertEqual(cited("\\cite{A, K}|"), "\\cite{A, K}|")
        XCTAssertEqual(cited("\\cite{A,|K}"), "\\cite{A,|K}")
    }

    func testAPlaceForACitationIsInsideTheDocument() {
        let source = "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n"
        func at(_ needle: String) -> Int { (source as NSString).range(of: needle).location }
        XCTAssertFalse(Citing.accepts(0, in: source))
        XCTAssertFalse(Citing.accepts(at("{article}"), in: source))
        XCTAssertTrue(Citing.accepts(at("Hello"), in: source))
        XCTAssertTrue(Citing.accepts(at("\\end{document}"), in: source))
        XCTAssertFalse(Citing.accepts((source as NSString).length, in: source))
        // A chapter has no beginning of its own.
        XCTAssertTrue(Citing.accepts(3, in: "A chapter."))
        XCTAssertFalse(Citing.accepts(0, in: "A chapter."))
    }

    func testLinesArePutInFromTheEnd() {
        let answer: JSON = ["inserts": [
            ["file": "a.tex", "line": 2, "text": "\\addbibresource{refs.bib}\n"],
            ["file": "a.tex", "line": 4, "text": "\\printbibliography\n"],
        ]]
        let source = "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n"
        XCTAssertEqual(
            Citing.put(Citing.lines(answer), into: source),
            "\\documentclass{article}\n\\addbibresource{refs.bib}\n\\begin{document}\nHello.\n\\printbibliography\n\\end{document}\n"
        )
        XCTAssertEqual(Citing.put([Citing.Line(file: "", line: 9, text: "end")], into: "a"), "a\nend")
        // A name that joins a list stands inside the line.
        let list: JSON = ["inserts": [["file": "a.tex", "line": 2, "column": 17, "text": ",refs"]]]
        XCTAssertEqual(Citing.put(Citing.lines(list), into: "é\n\\bibliography{𝔽}\n"), "é\n\\bibliography{𝔽,refs}\n")
    }

    func testCompletionsBeginWithWhatWasTyped() {
        let keys = ["C:KotSet24", "STOC:GolMicWig87", "GMW91", "JACM:GolMicWig91", "Goldreich"]
        XCTAssertEqual(Citing.completions(of: "gol", in: keys), ["Goldreich", "STOC:GolMicWig87", "JACM:GolMicWig91"])
        XCTAssertEqual(Citing.completions(of: "wig91", in: keys), ["JACM:GolMicWig91"])
        XCTAssertEqual(Citing.completions(of: "", in: keys, limit: 2), ["C:KotSet24", "STOC:GolMicWig87"])
        XCTAssertEqual(Citing.completions(of: "longer than any of the keys", in: keys), [])
    }

    func testTheSearchForAPaperToCite() {
        XCTAssertEqual(Citing.search("cite lattice signatures "), "lattice signatures")
        XCTAssertEqual(Citing.search("cite "), "")
        XCTAssertNil(Citing.search("cited works"))
    }

    func testNamesInProseAreNotSubscripts() {
        XCTAssertEqual(scriptParts("the some_name crate", prose: true), [.text("the some_name crate")])
        XCTAssertEqual(scriptParts("over F_p", prose: true), [.text("over F"), .script(sup: false, body: [.text("p")])])
        XCTAssertEqual(scriptParts("some_name"), [.text("some"), .script(sup: false, body: [.text("name")])])
    }

    func testRaisedCharactersAreScripts() {
        XCTAssertEqual(scriptParts("Σ₂ᵖ = 2⁻¹⁰"), [
            .text("Σ"), .script(sup: false, body: [.text("2")]), .script(sup: true, body: [.text("p")]),
            .text(" = 2"), .script(sup: true, body: [.text("-10")]),
        ])
        XCTAssertEqual(scriptParts("a note ¹² here"), [.text("a note ¹² here")])
        // In what Kurt says, `_` belongs to a name.
        XCTAssertEqual(scriptParts("implies_bb(P^#P, Σ₂ᵖ)", names: true), [
            .text("implies_bb(P"), .script(sup: true, body: [.text("#P")]), .text(", Σ"),
            .script(sup: false, body: [.text("2")]), .script(sup: true, body: [.text("p")]), .text(")"),
        ])
    }

    func testBracketsAroundExponents() {
        XCTAssertEqual(scriptParts("g^(ab), 2^O(n) and x^(i)", prose: true), [
            .text("g"), .script(sup: true, body: [.text("ab")]), .text(", 2"), .script(sup: true, body: [.text("O(n)")]),
            .text(" and x"), .script(sup: true, body: [.text("(i)")]),
        ])
        XCTAssertEqual(scriptParts("Adv^prg(A) ≤ 2^{-n}"), [
            .text("Adv"), .script(sup: true, body: [.text("prg")]), .text("(A) ≤ 2"), .script(sup: true, body: [.text("-n")]),
        ])
    }

    func testAddressesInProseAreLinks() throws {
        let video = try XCTUnwrap(URL(string: "https://youtu.be/a_b1"))
        XCTAssertEqual(scriptParts("[Video](https://youtu.be/a_b1) (Chinese)", prose: true), [.link("Video", video), .text(" (Chinese)")])
        XCTAssertEqual(scriptParts("See https://youtu.be/a_b1, over F_p.", prose: true), [
            .text("See "), .link("https://youtu.be/a_b1", video), .text(", over F"), .script(sup: false, body: [.text("p")]), .text("."),
        ])
        let page = try XCTUnwrap(URL(string: "https://en.wikipedia.org/wiki/Group_(mathematics)"))
        XCTAssertEqual(scriptParts("(https://en.wikipedia.org/wiki/Group_(mathematics))", prose: true).dropFirst().first, .link(page.absoluteString, page))
        XCTAssertEqual(scriptParts("[1] is not a link", prose: true), [.text("[1] is not a link")])
    }
}
