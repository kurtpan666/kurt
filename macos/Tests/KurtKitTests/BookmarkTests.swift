import Foundation
import XCTest

@testable import KurtKit

final class BookmarkTests: XCTestCase {
    func testTheLastOnesAreKept() throws {
        var marks = Bookmarks()
        XCTAssertNil(marks["/desk/a.pdf"])
        marks["/desk/a.pdf"] = Bookmark(at: 7, part: 0.25)
        for i in 0..<(Bookmarks.most - 1) { marks["/desk/\(i).tex"] = Bookmark(cursor: i) }
        XCTAssertEqual(marks["/desk/a.pdf"], Bookmark(at: 7, part: 0.25))
        // What is left again is the last one again.
        marks["/desk/a.pdf"] = Bookmark(at: 8, part: 0)
        marks["/desk/new.tex"] = Bookmark(cursor: 3, at: 12, part: 0.5, beside: "a.pdf")
        XCTAssertEqual(marks["/desk/a.pdf"]?.at, 8)
        XCTAssertNil(marks["/desk/0.tex"])
        XCTAssertEqual(marks["/desk/1.tex"]?.cursor, 1)
        let kept = try JSONDecoder().decode(Bookmarks.self, from: JSONEncoder().encode(marks))
        XCTAssertEqual(kept, marks)
        marks["/desk/a.pdf"] = nil
        XCTAssertNil(marks["/desk/a.pdf"])
    }

    func testTheyFollowARenamedFile() {
        var marks = Bookmarks()
        marks["/desk/notes/a.tex"] = Bookmark(cursor: 1)
        marks["/desk/notes/more/b.tex"] = Bookmark(cursor: 2)
        marks["/desk/notes2/c.tex"] = Bookmark(cursor: 3)
        marks.move(from: "/desk/notes", to: "/desk/drafts")
        XCTAssertEqual(marks["/desk/drafts/a.tex"]?.cursor, 1)
        XCTAssertEqual(marks["/desk/drafts/more/b.tex"]?.cursor, 2)
        XCTAssertEqual(marks["/desk/notes2/c.tex"]?.cursor, 3)
        XCTAssertNil(marks["/desk/notes/a.tex"])
        marks.move(from: "/desk/drafts/a.tex", to: "/desk/drafts/z.tex")
        XCTAssertEqual(marks["/desk/drafts/z.tex"]?.cursor, 1)
    }
}
