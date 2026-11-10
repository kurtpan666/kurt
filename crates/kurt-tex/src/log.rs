//! Diagnostics from a TeX log.
//!
//! The engines are run with `-file-line-error` and without line wrapping, so
//! errors read `./main.tex:12: Undefined control sequence.`; warnings carry
//! `on input line N` and are attributed to the file TeX was reading, which
//! the log shows by nesting parentheses.

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::doc::Severity;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LogItem {
    pub severity: Severity,
    pub message: String,
    /// As TeX names it, relative to the directory it ran in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LogSummary {
    pub items: Vec<LogItem>,
    pub errors: usize,
    pub warnings: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    /// References or citations are still unresolved.
    pub unresolved: bool,
}

static FILE_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?P<f>(?:[A-Za-z]:)?[^:\n]+?\.[A-Za-z0-9]+):(?P<l>\d+): (?P<m>.+)$").expect("valid regex")
});
static BANG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^! (?P<m>.+)$").expect("valid regex"));
static LINE_CTX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^l\.(?P<l>\d+) ?(?P<c>.*)$").expect("valid regex"));
static WARNING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:LaTeX|pdfTeX|LaTeX Font)|(?:Package|Class) (?P<p>\S+)) [Ww]arning: (?P<m>.+)$")
        .expect("valid regex")
});
static INPUT_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"on input line (?P<l>\d+)\.?\s*$").expect("valid regex"));
static OVERFULL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^Overfull \\[hv]box \((?P<a>[^)]+)\) (?:in paragraph|in alignment|detected|has occurred while \\output is active)(?: at lines? (?P<l>\d+))?")
        .expect("valid regex")
});
static OUTPUT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Output written on .* \((?P<n>\d+) pages?").expect("valid regex"));
static OPENED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\((?P<f>(?:\./|\.\./|/|[A-Za-z]:)?[^\s()]+\.[A-Za-z0-9]{1,8})").expect("valid regex")
});

fn clean_file(f: &str) -> String {
    f.trim_start_matches("./").to_string()
}

/// Reads a log.
pub fn parse(log: &str) -> LogSummary {
    let mut s = LogSummary::default();
    let mut stack: Vec<String> = Vec::new();
    let lines: Vec<&str> = log.lines().collect();
    let mut k = 0;
    while k < lines.len() {
        let line = lines[k];
        k += 1;

        if let Some(c) = FILE_LINE.captures(line) {
            let mut message = c["m"].trim().to_string();
            // The offending token is on the `l.N` line that follows.
            for next in lines.iter().skip(k).take(8) {
                if let Some(ctx) = LINE_CTX.captures(next) {
                    if message.starts_with("Undefined control sequence")
                        && let Some(tok) = ctx["c"].split_whitespace().next_back().filter(|t| t.starts_with('\\'))
                    {
                        message = format!("Undefined control sequence {tok}");
                    }
                    break;
                }
            }
            if let Some(rest) = message.strip_prefix("LaTeX Error: ") {
                message = rest.to_string();
            }
            s.items.push(LogItem {
                severity: Severity::Error,
                message,
                file: Some(clean_file(&c["f"])),
                line: c["l"].parse().ok(),
            });
            continue;
        }
        if let Some(c) = BANG.captures(line) {
            let message = c["m"].trim().trim_start_matches("LaTeX Error: ").to_string();
            if message.starts_with("==> Fatal error") || message.starts_with("Emergency stop") {
                continue;
            }
            let at = lines.iter().skip(k).take(12).find_map(|l| LINE_CTX.captures(l)).and_then(|c| c["l"].parse().ok());
            s.items.push(LogItem { severity: Severity::Error, message, file: stack.last().cloned(), line: at });
            continue;
        }
        if let Some(c) = WARNING.captures(line) {
            let mut message = c["m"].trim().to_string();
            // Continuation lines: "(package)   more text" or indented text.
            while k < lines.len() {
                let next = lines[k];
                let cont = match c.name("p") {
                    Some(p) => next.strip_prefix(&format!("({})", p.as_str())),
                    None => next.strip_prefix("               "),
                };
                match cont {
                    Some(rest) if !rest.trim().is_empty() => {
                        message.push(' ');
                        message.push_str(rest.trim());
                        k += 1;
                    }
                    _ => break,
                }
            }
            let at = INPUT_LINE.captures(&message).and_then(|c| c["l"].parse().ok());
            let message = INPUT_LINE.replace(&message, "").trim().trim_end_matches('.').to_string();
            if message.contains("There were undefined references")
                || message.contains("Rerun to get")
                || message.contains("There were multiply-defined labels")
            {
                s.unresolved = true;
                continue;
            }
            if message.contains("undefined on") || message.contains("undefined") {
                s.unresolved = true;
            }
            let message = match c.name("p") {
                Some(p) => format!("{}: {message}", p.as_str()),
                None => message,
            };
            s.items.push(LogItem { severity: Severity::Warning, message, file: stack.last().cloned(), line: at });
            continue;
        }
        if let Some(c) = OVERFULL.captures(line) {
            s.items.push(LogItem {
                severity: Severity::Info,
                message: format!("Overfull box ({})", &c["a"]),
                file: stack.last().cloned(),
                line: c.name("l").and_then(|l| l.as_str().parse().ok()),
            });
            continue;
        }
        if let Some(c) = OUTPUT.captures(line) {
            s.pages = c["n"].parse().ok();
            continue;
        }

        // Track the file being read.
        let mut rest = line;
        while !rest.is_empty() {
            if let Some(c) = OPENED.captures(rest) {
                stack.push(clean_file(&c["f"]));
                rest = &rest[c.get(0).map(|m| m.end()).unwrap_or(1)..];
            } else if let Some(r) = rest.strip_prefix(')') {
                stack.pop();
                rest = r;
            } else if let Some(r) = rest.strip_prefix('(') {
                // An opening parenthesis that is not a file still has a
                // closing one.
                stack.push(stack.last().cloned().unwrap_or_default());
                rest = r;
            } else {
                let step = rest.find(['(', ')']).unwrap_or(rest.len());
                rest = &rest[step.max(1).min(rest.len())..];
            }
        }
    }
    // The same message is printed on every pass.
    let mut seen = std::collections::HashSet::new();
    s.items.retain(|i| seen.insert((i.message.clone(), i.file.clone(), i.line)));
    s.errors = s.items.iter().filter(|i| i.severity == Severity::Error).count();
    s.warnings = s.items.iter().filter(|i| i.severity == Severity::Warning).count();
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_and_warnings() {
        let log = r"This is pdfTeX, Version 3.141592653
(./main.tex
LaTeX2e <2023-11-01>
(/usr/share/texlive/texmf-dist/tex/latex/base/article.cls
Document Class: article 2023/05/17 v1.4n Standard LaTeX document class
) (./sections/intro.tex
./sections/intro.tex:7: Undefined control sequence.
l.7 a \foo
           b

LaTeX Warning: Reference `thm:x' on page 1 undefined on input line 9.

)
Package hyperref Warning: Token not allowed in a PDF string (Unicode):
(hyperref)                removing `math shift' on input line 30.

Overfull \hbox (12.5pt too wide) in paragraph at lines 31--33

./main.tex:40: LaTeX Error: Environment lemma undefined.

LaTeX Warning: There were undefined references.

Output written on main.pdf (3 pages, 12345 bytes).
";
        let s = parse(log);
        assert_eq!(s.errors, 2);
        assert_eq!(s.pages, Some(3));
        assert!(s.unresolved);
        assert_eq!(s.items[0].file.as_deref(), Some("sections/intro.tex"));
        assert_eq!(s.items[0].line, Some(7));
        assert_eq!(s.items[0].message, "Undefined control sequence \\foo");
        assert_eq!(s.items[1].severity, Severity::Warning);
        assert_eq!(s.items[1].file.as_deref(), Some("sections/intro.tex"));
        assert_eq!(s.items[1].line, Some(9));
        let hyper = &s.items[2];
        assert!(hyper.message.starts_with("hyperref: Token not allowed"));
        assert_eq!((hyper.file.as_deref(), hyper.line), (Some("main.tex"), Some(30)));
        assert_eq!(s.items[3].severity, Severity::Info);
        assert_eq!(s.items[4].message, "Environment lemma undefined.");
    }
}
