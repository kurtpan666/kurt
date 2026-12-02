import Foundation

/// An application opened from the Finder starts with a bare `PATH`
/// (`/usr/bin:/bin:/usr/sbin:/sbin`), so TeX, Z3, Coq or `pdftotext`
/// installed by Homebrew, MacTeX or elan would look missing. Kurt takes the
/// `PATH` of the user's login shell, and adds the usual places in case the
/// shell does not say.
public enum ShellEnvironment {
    public static let usualPlaces = [
        "/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin", "/Library/TeX/texbin",
        "~/.elan/bin", "~/.local/bin", "~/.cargo/bin", "~/.opam/default/bin", "~/.ghcup/bin",
        "/opt/local/bin", "/usr/texbin",
    ]

    /// Merges the login shell's `PATH` and the usual places into this
    /// process's `PATH`. Waits at most `timeout` for the shell.
    public static func adoptLoginPath(timeout: TimeInterval = 3) {
        let current = ProcessInfo.processInfo.environment["PATH"] ?? "/usr/bin:/bin:/usr/sbin:/sbin"
        let shell = loginShellPath(timeout: timeout) ?? ""
        let home = NSHomeDirectory()
        let extra = usualPlaces.map { $0.replacingOccurrences(of: "~", with: home) }
        let merged = merge([shell, current] + extra)
        setenv("PATH", merged, 1)
    }

    static func merge(_ parts: [String]) -> String {
        var seen = Set<String>()
        var out: [String] = []
        for part in parts {
            for dir in part.split(separator: ":").map(String.init) where !dir.isEmpty && !seen.contains(dir) {
                seen.insert(dir)
                out.append(dir)
            }
        }
        return out.joined(separator: ":")
    }

    static func loginShellPath(timeout: TimeInterval) -> String? {
        let shell = ProcessInfo.processInfo.environment["SHELL"].flatMap { $0.isEmpty ? nil : $0 } ?? "/bin/zsh"
        let p = Process()
        p.executableURL = URL(fileURLWithPath: shell)
        // A marker keeps whatever the shell's startup files print out of the answer.
        p.arguments = ["-l", "-c", "printf '__KURT_PATH__%s__KURT_PATH__' \"$PATH\""]
        let out = Pipe()
        p.standardOutput = out
        p.standardError = FileHandle.nullDevice
        p.standardInput = FileHandle.nullDevice
        do { try p.run() } catch { return nil }
        let deadline = Date().addingTimeInterval(timeout)
        while p.isRunning && Date() < deadline { usleep(20_000) }
        if p.isRunning {
            p.terminate()
            return nil
        }
        let text = String(decoding: out.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        let parts = text.components(separatedBy: "__KURT_PATH__")
        return parts.count >= 3 ? parts[1] : nil
    }
}
