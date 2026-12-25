import Foundation
import XCTest

@testable import KurtKit

final class EngineTests: XCTestCase {
    private func temporaryDirectory() throws -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("kurt-tests-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    func testJSONReadsWhatTheEngineSends() throws {
        let j = try JSON(data: Data(#"{"a": [1, true, "x", null], "b": {"c": 2.5}}"#.utf8))
        XCTAssertEqual(j["a"][0].int, 1)
        XCTAssertEqual(j["a"][1].bool, true)
        XCTAssertEqual(j["a"][2].string, "x")
        XCTAssertTrue(j["a"][3].isNull)
        XCTAssertTrue(j["missing"]["deeper"].isNull)
        XCTAssertEqual(j["b"]["c"].double, 2.5)
        XCTAssertEqual(try JSON(data: j.data()), j)
    }

    func testQueriesAreEncoded() {
        XCTAssertEqual(Engine.uri("/api/fs/read", ["path": "a b/c+d.tex", "base": nil]), "/api/fs/read?path=a%20b/c%2Bd.tex")
        XCTAssertEqual(Engine.uri("/api/status", [:]), "/api/status")
    }

    func testTheEngineAnswersInProcess() async throws {
        let dir = try temporaryDirectory()
        defer { try? FileManager.default.removeItem(at: dir) }
        let engine = try await Engine.open(workspace: dir.appendingPathComponent("papers"), dataDirectory: dir.appendingPathComponent("data"))
        let status = try await engine.get("/api/status")
        XCTAssertEqual(status["workspace"]["name"].string, "papers")
        XCTAssertGreaterThan(status["kb"]["concepts"].int ?? 0, 200)

        let answer = try await engine.post("/api/ask", ["question": "Does iO plus one-way functions give public-key encryption?"])
        XCTAssertEqual(answer["query"].string, "holds(pke)")
        XCTAssertTrue(answer["response"]["answers"][0]["proofs"][0]["verified"].isTrue)

        let version = try await engine.write("notes/a.tex", Data("\\section{A}".utf8), base: nil)
        XCTAssertFalse(version.isEmpty)
        let (data, read) = try await engine.read("notes/a.tex")
        XCTAssertEqual(String(decoding: data, as: UTF8.self), "\\section{A}")
        XCTAssertEqual(read, version)
        do {
            _ = try await engine.write("notes/a.tex", Data("x".utf8), base: "stale")
            XCTFail("a stale base is refused")
        } catch let e as EngineError {
            XCTAssertEqual(e.status, 409)
        }
        do {
            _ = try await engine.post("/api/games/check", ["source": "proof x {\n  nonsense\n}"])
            XCTFail("a bad source is refused")
        } catch let e as EngineError {
            XCTAssertEqual(e.status, 400)
            XCTAssertNotNil(e.body["line"].int)
        }

        // A name can be respelled, also where `A.tex` and `a.tex` are one file.
        _ = try await engine.post("/api/fs/rename", ["from": "notes/a.tex", "to": "notes/A.tex"])
        let names = try FileManager.default.contentsOfDirectory(atPath: dir.appendingPathComponent("papers/notes").path)
        XCTAssertEqual(names, ["A.tex"])

        // A PDF the person got in the browser window is named by its address.
        let pdf = Data("%PDF-1.5 as far as it goes".utf8)
        let paper = ["url": "https://eprint.iacr.org/2016/9260.pdf"]
        let kept = try await engine.post("/api/fs/received", data: pdf, query: paper)
        XCTAssertEqual(kept["path"].string, "papers/ePrint 2016-9260.pdf")
        let file = try await engine.read("papers/ePrint 2016-9260.pdf")
        XCTAssertEqual(file.data, pdf)
        do {
            _ = try await engine.post("/api/fs/received", data: Data("<html>".utf8), query: paper)
            XCTFail("a page is not a paper")
        } catch let e as EngineError {
            XCTAssertGreaterThanOrEqual(e.status, 400)
        }
    }

    func testThePathOfTheLoginShellIsMerged() {
        XCTAssertEqual(ShellEnvironment.merge(["/a:/b", "/b:/c", ""]), "/a:/b:/c")
    }
}
