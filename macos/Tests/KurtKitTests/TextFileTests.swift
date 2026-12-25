import Foundation
import XCTest

@testable import KurtKit

final class TextFileTests: XCTestCase {
    /// An engine over an empty folder, and the folder.
    private func desk() async throws -> (engine: Engine, folder: URL) {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("kurt-text-\(UUID().uuidString)")
        addTeardownBlock { try? FileManager.default.removeItem(at: dir) }
        let folder = dir.appendingPathComponent("papers")
        return (try await Engine.open(workspace: folder, dataDirectory: dir.appendingPathComponent("data")), folder)
    }

    func testChangesKeepTheCursorInItsPlace() {
        let text = "𝔽é\nb\nc\n"
        let edits = [TextEdit(at: 0, text: "new\n"), TextEdit(at: 4, length: 2, text: "B B\n"), TextEdit(at: 6, length: 2, text: "")]
        XCTAssertEqual(TextEdit.apply(edits, to: text), "new\n𝔽é\nB B\n")
        // On a line that stays, before and in one that changes, after one
        // that is gone.
        XCTAssertEqual([0, 2, 4, 5, 6, 8].map { TextEdit.moved($0, by: edits) }, [4, 6, 8, 9, 12, 12])
        XCTAssertEqual(TextEdit.moved(3, by: []), 3)
        XCTAssertEqual(Paths.moved("a/b/c.tex", from: "a/b", to: "x"), "x/c.tex")
        XCTAssertEqual(Paths.moved("a/b", from: "a/b", to: "x"), "x")
        XCTAssertNil(Paths.moved("a/bc.tex", from: "a/b", to: "x"))
    }

    @MainActor
    func testWhatIsTypedAndWhatOthersWriteGoTogether() async throws {
        let (engine, folder) = try await desk()
        let url = folder.appendingPathComponent("a.tex")
        func disk() throws -> String { try String(contentsOf: url, encoding: .utf8) }
        try Data("One.\n\nTwo.\n\nThree.\n".utf8).write(to: url)
        let file = TextFile(path: "a.tex", engine: engine)
        var made: [[TextEdit]] = []
        file.onEdits = { made.append($0) }
        let text = try await file.load()
        XCTAssertEqual(text, "One.\n\nTwo.\n\nThree.\n")
        XCTAssertFalse(file.unsaved)

        // Different lines: both changes count, here and in the file.
        file.typed("One.\n\n2.\n\nThree.\n")
        try Data("Zero.\nOne.\n\nTwo.\n\nThree.\n".utf8).write(to: url)
        var outcome = try await file.save()
        XCTAssertEqual(outcome, .settled)
        XCTAssertEqual(made, [[TextEdit(at: 0, text: "Zero.\n")]])
        XCTAssertEqual(file.text, "Zero.\nOne.\n\n2.\n\nThree.\n")
        XCTAssertEqual(try disk(), file.text)
        XCTAssertFalse(file.unsaved)

        // Only others changed it.
        try Data("Zero.\nOne.\n\n2.\n".utf8).write(to: url)
        outcome = try await file.refresh()
        XCTAssertEqual(outcome, .settled)
        XCTAssertEqual(file.text, "Zero.\nOne.\n\n2.\n")
        XCTAssertEqual(made.count, 2)
        try await file.refresh()
        XCTAssertEqual(made.count, 2, "nothing new")

        // The same line: nothing is written until somebody chooses.
        file.typed("Zero.\nOne.\n\ndeux.\nMore.\n")
        try Data("Zero.\nOne.\n\nzwei.\n".utf8).write(to: url)
        outcome = try await file.save()
        XCTAssertEqual(outcome, .clash)
        outcome = try await file.refresh()
        XCTAssertEqual(outcome, .clash)
        XCTAssertEqual(try disk(), "Zero.\nOne.\n\nzwei.\n")
        XCTAssertTrue(file.unsaved)
        outcome = try await file.save(.mine)
        XCTAssertEqual(outcome, .settled)
        XCTAssertEqual(try disk(), "Zero.\nOne.\n\ndeux.\nMore.\n")

        // Or the text gets a file of its own.
        file.typed("Zero.\nOne.\n\ntrois.\nMore.\n")
        try Data("Zero.\nOne.\n\ndrei.\nMore.\n".utf8).write(to: url)
        outcome = try await file.save(.aside)
        XCTAssertEqual(outcome, .aside("a 2.tex"))
        XCTAssertEqual(try disk(), "Zero.\nOne.\n\ndrei.\nMore.\n")
        XCTAssertEqual(try String(contentsOf: folder.appendingPathComponent("a 2.tex"), encoding: .utf8), "Zero.\nOne.\n\ntrois.\nMore.\n")
        XCTAssertFalse(file.unsaved)
    }

    @MainActor
    func testWritesFollowEachOther() async throws {
        let (engine, folder) = try await desk()
        let url = folder.appendingPathComponent("notes/a.tex")
        _ = try await engine.write("notes/a.tex", Data("0\n".utf8), base: nil)
        let file = TextFile(path: "notes/a.tex", engine: engine)
        _ = try await file.load()
        // Saved again before the last write has come back.
        var saves: [Task<TextFile.Outcome, Error>] = []
        for n in 1...6 {
            file.typed("\(n)\n")
            saves.append(Task { try await file.save() })
            await Task.yield()
        }
        for s in saves {
            let outcome = try await s.value
            XCTAssertEqual(outcome, .settled)
        }
        XCTAssertEqual(try String(contentsOf: url, encoding: .utf8), "6\n")

        // Renamed with its folder, with something still to write.
        file.typed("7\n")
        try await file.follow(to: "drafts/a.tex") {
            _ = try await engine.post("/api/fs/rename", ["from": "notes", "to": "drafts"])
        }
        try file.saveNow()
        let moved = folder.appendingPathComponent("drafts/a.tex")
        XCTAssertEqual(try String(contentsOf: moved, encoding: .utf8), "7\n")
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))

        // The application ends while a write is on its way.
        for n in 0..<8 {
            file.typed("7\n\(n)\n")
            let save = Task { try await file.save() }
            for _ in 0..<n { await Task.yield() }
            file.typed("7\n\(n)\nlast\n")
            try file.saveNow()
            XCTAssertEqual(try String(contentsOf: moved, encoding: .utf8), "7\n\(n)\nlast\n")
            // Should it go on, the answer that comes now is out of date.
            _ = try await save.value
            XCTAssertFalse(file.unsaved)
        }
        // What is on its way was taken back.
        let kept = file.text
        for n in 0..<8 {
            file.typed(kept + "\(n)\n")
            let save = Task { try await file.save() }
            for _ in 0..<n { await Task.yield() }
            file.typed(kept)
            try file.saveNow()
            _ = try await save.value
            XCTAssertEqual(try String(contentsOf: moved, encoding: .utf8), kept)
            XCTAssertFalse(file.unsaved)
        }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: moved.deletingLastPathComponent().path), ["a.tex"])

        // Text that cannot go where it belongs is not lost.
        file.typed("8\n")
        let rescued = try file.rescue()
        XCTAssertEqual(try String(contentsOf: rescued, encoding: .utf8), "8\n")
        XCTAssertFalse(file.unsaved)

        // What was thrown away does not come back.
        file.typed("9\n")
        try FileManager.default.removeItem(at: folder.appendingPathComponent("drafts"))
        file.discard()
        try await file.save()
        try file.saveNow()
        XCTAssertFalse(FileManager.default.fileExists(atPath: moved.path))
    }

    /// The application ends while what was typed and what another program
    /// wrote are being brought together, and more is typed by then.
    @MainActor
    func testEndingInTheMiddleOfAMerge() async throws {
        let (engine, folder) = try await desk()
        let url = folder.appendingPathComponent("a.tex")
        let lines = (1...9).map { "\($0)\n" }.joined()
        for n in 0..<20 {
            try Data(lines.utf8).write(to: url, options: .atomic)
            let file = TextFile(path: "a.tex", engine: engine)
            _ = try await file.load()
            try Data((lines + "theirs\n").utf8).write(to: url, options: .atomic)
            file.typed("mine\n" + lines)
            let save = Task { try await file.save() }
            try await Task.sleep(nanoseconds: UInt64(n) * 60_000)
            file.typed(file.text.replacingOccurrences(of: "mine\n", with: "mine\nmore\n"))
            try file.saveNow()
            let both = "mine\nmore\n" + lines + "theirs\n"
            XCTAssertEqual(try String(contentsOf: url, encoding: .utf8), both, "after \(n)")
            // Should it go on, the two agree again.
            _ = try await save.value
            let outcome = try await file.refresh()
            XCTAssertEqual(outcome, .settled)
            XCTAssertEqual(file.text, both, "after \(n)")
            XCTAssertFalse(file.unsaved)
        }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: folder.path), ["a.tex"])
    }

    @MainActor
    func testAnOldFileKeepsItsEncoding() async throws {
        let (engine, folder) = try await desk()
        let url = folder.appendingPathComponent("old.tex")
        try Data([0x47, 0xF6, 0x64, 0x65, 0x6C, 0x0A]).write(to: url)
        let file = TextFile(path: "old.tex", engine: engine)
        var lacked: [String] = []
        file.onConverted = { lacked.append($0) }
        let text = try await file.load()
        XCTAssertEqual(text, "Gödel\n")
        file.typed("Gödel é\n")
        try await file.save()
        XCTAssertEqual(try Data(contentsOf: url), Data([0x47, 0xF6, 0x64, 0x65, 0x6C, 0x20, 0xE9, 0x0A]))
        // The same letter as two characters is another text.
        file.typed("Go\u{308}del é\n")
        XCTAssertTrue(file.unsaved)
        file.typed("Gödel λ\n")
        try await file.save()
        XCTAssertEqual(try Data(contentsOf: url), Data("Gödel λ\n".utf8))
        XCTAssertEqual(lacked, ["λ"])
    }
}
