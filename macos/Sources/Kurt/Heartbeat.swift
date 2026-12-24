import AppKit

/// Notices when the main queue stands still for good. AppKit goes on after an
/// exception. But when a job of this queue threw it, the queue is never
/// served again: the window still answers, while nothing is saved, read or
/// drawn any more. Kurt then writes what was typed and offers to start again.
@MainActor
enum Heartbeat {
    private static var missed = 0
    private static var told = false
    /// What follows once everything typed is on disk.
    static var stopped: @MainActor () -> Void = offer

    static func start() {
        let timer = Timer(timeInterval: 2, repeats: true) { _ in MainActor.assumeIsolated { beat() } }
        // Only in the default mode: a job that shows a dialog lets the others
        // wait until it is answered, and that is as it should be.
        RunLoop.main.add(timer, forMode: .default)
    }

    private static func beat() {
        missed += 1
        DispatchQueue.main.async { missed = 0 }
        guard missed > 3 else { return }
        // Also what is typed from now on.
        Buffer.saveAll()
        guard !told else { return }
        told = true
        stopped()
    }

    private static func offer() {
        let alert = NSAlert()
        alert.messageText = "Kurt has to start again."
        alert.informativeText = "Something went wrong inside it. Everything you typed is saved."
        alert.addButton(withTitle: "Start Again")
        alert.addButton(withTitle: "Not Now")
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        Buffer.saveAll()
        let next = Process()
        next.executableURL = URL(fileURLWithPath: "/usr/bin/open")
        next.arguments = ["-n", Bundle.main.bundlePath]
        try? next.run()
        exit(0)
    }
}
