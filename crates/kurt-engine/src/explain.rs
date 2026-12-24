//! A paper on its way to Claude, and what Kurt itself knows of it: where its
//! statements are, and what a mechanical reading remarks on it. The first
//! tells the readers of an explanation where to look, the second tells the
//! one who corrects it.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

use kurt_kb::{KnowledgeBase, Severity};
use kurt_oracle::Oracle;
use kurt_oracle::explain::{Explanation, Failure, Frame, Paper, Place, Progress, Wish, places};
use kurt_paper::{CheckStatus, ElementKind, PaperAnalysis, explain::Weight};
use kurt_tex::TexDoc;
use kurt_tex::doc::capitalize;
use regex::Regex;
use tokio::sync::watch;

/// The most remarks of one kind that the second reader gets.
const MOST_REMARKS: usize = 12;

/// A PDF as it is sent.
pub fn pdf(bytes: Vec<u8>) -> Result<Paper, String> {
    let pages = kurt_paper::page_count(&bytes)?;
    Ok(Paper::Pdf { bytes, pages })
}

/// A LaTeX document as it is sent: what its files say together, without the
/// comments, and what only TeX would add to that, which are the numbers of
/// its statements and the works it cites.
pub fn latex(doc: &TexDoc, source: &str) -> Paper {
    let mut text = kurt_tex::lex::without_comments(source).trim_end().to_string();
    let labelled = |label: &Option<String>| label.as_ref().map(|l| format!(" (\\label{{{l}}})")).unwrap_or_default();
    let mut numbers = String::new();
    for s in doc.sections.iter().filter(|s| !s.number.is_empty()) {
        let _ = writeln!(numbers, "Section {}: {}{}", s.number, s.title, labelled(&s.label));
    }
    for s in doc.statements.iter().filter(|s| !s.number.is_empty()) {
        let _ = writeln!(numbers, "{}{}", s.heading(), labelled(&s.label));
    }
    for l in doc.labels.iter().filter(|l| !l.number.is_empty() && l.statement.is_none() && l.kind != "section") {
        let _ = writeln!(numbers, "{} {} (\\label{{{}}})", capitalize(&l.kind), l.number, l.name);
    }
    let mut works = String::new();
    for i in &doc.bibliography {
        let _ = writeln!(
            works,
            "[{}] {} (\\cite{{{}}})",
            if i.label.is_empty() { &i.key } else { &i.label },
            i.text,
            i.key
        );
    }
    for (head, part) in [
        ("The numbers that these have in print, worked out by the program that sends the source:", numbers),
        ("The works that the paper cites, with their labels in print:", works),
    ] {
        if !part.is_empty() {
            let _ = write!(text, "\n\n{head}\n{}", part.trim_end());
        }
    }
    Paper::Latex(text)
}

/// What Kurt knows of a paper without Claude.
#[derive(Debug, Default)]
pub struct Known {
    /// Statements, figures and formulas, as `lemma 5`.
    named: HashMap<String, Place>,
    /// Sections by their numbers in small letters.
    sections: HashMap<String, Place>,
    /// The lines of each page of a PDF, in small letters and with single
    /// blanks. A LaTeX source has none, nor has a scan.
    pages: Vec<Vec<String>>,
    /// How many pages the PDF has.
    count: usize,
    remarks: Vec<String>,
}

/// `Theorem 3.2`, `Equation (7)`, `Appendix B.1`.
static NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\p{L}+)\.? ?\(?([\p{L}\d]+(?:[.-][\p{L}\d]+)*['*]?)\)?$").expect("a valid pattern")
});

fn folded(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

impl Known {
    pub fn of_pdf(kb: &KnowledgeBase, bytes: &[u8]) -> Known {
        let Ok(text) = kurt_paper::extract(bytes) else {
            // The pages of a scan can still be counted.
            return Known { count: kurt_paper::page_count(bytes).unwrap_or(0), ..Known::default() };
        };
        let a = kurt_paper::analyze(kb, &text, &kurt_paper::paper_id(bytes));
        let mut known = Known {
            // The number of a formula follows a tab in the text that Kurt
            // reads, which the lines keep as ` (7)` at their end.
            pages: text.pages.iter().map(|p| p.lines().map(folded).collect()).collect(),
            count: text.pages.len(),
            remarks: remarks(&a),
            ..Known::default()
        };
        for e in &a.elements {
            let name = format!("{} {}", e.element.kind.as_str(), e.element.number.to_lowercase());
            known.named.entry(name).or_insert(Place::Page(e.element.page));
        }
        for s in a.sections.iter().filter(|s| !s.number.is_empty()) {
            known.sections.entry(s.number.to_lowercase()).or_insert(Place::Page(s.page));
        }
        known
    }

    pub fn of_tex(kb: &KnowledgeBase, doc: &TexDoc, id: &str) -> Known {
        let mut known = Known { remarks: remarks(&kurt_paper::analyze_tex(kb, doc, id)), ..Known::default() };
        for s in &doc.statements {
            known.named.insert(format!("{} {}", s.kind, s.number.to_lowercase()), Place::Source);
        }
        for l in &doc.labels {
            known.named.insert(format!("{} {}", l.kind, l.number.to_lowercase()), Place::Source);
        }
        for s in &doc.sections {
            known.sections.insert(s.number.to_lowercase(), Place::Source);
        }
        known
    }

    /// Where a place is that an explanation names. It counts as missing only
    /// if Kurt has a list that it should be in, and it is not mentioned
    /// anywhere either.
    pub fn find(&self, name: &str) -> Place {
        let Some(c) = NAME.captures(name.trim()) else { return Place::Unknown };
        let (word, number) = (c[1].to_lowercase(), c[2].to_lowercase());
        let kind = ElementKind::from_word(&word).map(ElementKind::as_str);
        let listed = match word.as_str() {
            "page" | "pages" | "p" | "pp" => {
                return match number.parse::<usize>() {
                    Ok(n) if self.count > 0 => {
                        if (1..=self.count).contains(&n) {
                            Place::Page(n)
                        } else {
                            Place::Missing
                        }
                    }
                    _ => Place::Unknown,
                };
            }
            "section" | "sections" | "subsection" | "sec" | "appendix" | "chapter" => self.sections.get(&number),
            "equation" | "eq" | "inequality" | "formula" => self.named.get(&format!("equation {number}")),
            _ => self.named.get(&format!("{} {number}", kind.unwrap_or(&word))),
        };
        if let Some(place) = listed {
            return *place;
        }
        if self.pages.is_empty() {
            let statement = self.named.keys().any(|k| Some(k.split(' ').next().unwrap_or_default()) == kind);
            return if statement { Place::Missing } else { Place::Unknown };
        }
        self.look(&word, &number)
    }

    /// Looks through the pages of a PDF for the line that a place begins, or
    /// that a numbered formula ends.
    fn look(&self, word: &str, number: &str) -> Place {
        let formula = matches!(word, "equation" | "eq" | "inequality" | "formula");
        let (at_the_end, name) = (format!(" ({number})"), format!("{word} {number}"));
        // `figure 1` does not begin `figure 12` or `figure 1.2`.
        let ends = |rest: &str| {
            let mut next = rest.chars();
            match next.next() {
                Some('.' | '-') => !next.next().is_some_and(char::is_alphanumeric),
                Some(c) => !c.is_alphanumeric(),
                None => true,
            }
        };
        for (i, page) in self.pages.iter().enumerate() {
            let here = page.iter().any(|line| match formula {
                true => line.ends_with(&at_the_end),
                false => line.strip_prefix(&name).is_some_and(ends),
            });
            if here {
                return Place::Page(i + 1);
            }
        }
        let mentioned = |line: &String| line.match_indices(&name).any(|(at, _)| ends(&line[at + name.len()..]));
        if formula || self.pages.iter().flatten().any(mentioned) { Place::Unknown } else { Place::Missing }
    }

    /// The places that a text names and that are not in the paper.
    pub fn missing(&self, body: &str) -> Vec<String> {
        places(body).into_iter().filter(|name| self.find(name) == Place::Missing).collect()
    }

    /// What the one who corrects an explanation should look into.
    pub fn remarks(&self, body: &str) -> String {
        let missing = self.missing(body);
        if missing.is_empty() && self.remarks.is_empty() {
            return String::new();
        }
        let mut s = String::from(
            "A program went through the paper mechanically and left the remarks below. It reads without understanding, \
             and any of them can be mistaken: look each one up in the paper. Where a remark is right, concerns the \
             proof that is explained, and is passed over by the explanation, add it to the notes for careful readers. \
             Where it is wrong, or beside the point, leave it out and do not mention it.\n",
        );
        for name in missing.iter().take(MOST_REMARKS) {
            let _ = writeln!(s, "- The explanation names {name}, which the program did not find in the paper.");
        }
        for r in &self.remarks {
            let _ = writeln!(s, "- {r}");
        }
        s
    }
}

/// What the analysis says against the paper, in sentences.
fn remarks(a: &PaperAnalysis) -> Vec<String> {
    let heading =
        |id: &str| a.elements.iter().find(|e| e.element.id == id).map_or_else(|| id.to_string(), |e| e.heading.clone());
    let claims = a.claims.iter().flat_map(|c| {
        let of = heading(&c.claim.element);
        c.checks
            .iter()
            .filter(|k| k.status == CheckStatus::Separated || k.severity >= Severity::Warning)
            .map(move |k| format!("On {of} of the paper: {}", k.note))
    });
    let reading = a
        .reading
        .notes
        .iter()
        .filter(|n| n.weight != Weight::Info)
        .map(|n| format!("On {} of the paper: {}", heading(&n.element), n.text));
    // What stands in angle brackets is a mark in the prompt.
    claims.take(MOST_REMARKS).chain(reading.take(MOST_REMARKS)).map(|r| r.replace("</", "< /")).collect()
}

/// A paper to explain, and how.
#[derive(Debug)]
pub struct Order {
    pub oracle: Oracle,
    pub paper: Paper,
    /// The name of its file, beside which the explanation will be.
    pub file: String,
    pub known: Known,
    pub wish: Wish,
    /// What may be spent, in US dollars at list prices.
    pub most: Option<f64>,
}

impl Order {
    /// Has the paper explained. The second part is the document.
    pub async fn carry_out(
        &self,
        progress: &watch::Sender<Progress>,
        stop: watch::Receiver<bool>,
    ) -> Result<(Explanation, String), Failure> {
        let remarks = |body: &str| self.known.remarks(body);
        let done = self.oracle.explain(&self.paper, &self.wish, self.most, remarks, progress, stop).await?;
        let find = |name: &str| self.known.find(name);
        let date = chrono::Local::now().format("%-d %B %Y").to_string();
        let frame = Frame { file: &self.file, level: self.wish.level, date: &date, find: &find };
        let document = done.document(&frame);
        Ok((done, document))
    }
}

/// `paper.pdf` is explained in `paper-explained.tex`.
pub fn name_for(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    format!("{stem}-explained.tex")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Known {
        let pages = [
            "1 Introduction\nWe show Theorem 3.2 and use Table 4.\na = b\t(1)",
            "Figure 12: Two\nFigure 1. One\nLemma  2.4. Text",
        ];
        Known {
            named: HashMap::from([("theorem 3.2".to_string(), Place::Page(2)), ("lemma 2.4".into(), Place::Page(2))]),
            sections: HashMap::from([("1".to_string(), Place::Page(1)), ("b".into(), Place::Page(2))]),
            pages: pages.iter().map(|p| p.lines().map(folded).collect()).collect(),
            count: 2,
            remarks: Vec::new(),
        }
    }

    #[test]
    fn places_are_found_by_the_names_that_people_give_them() {
        let k = known();
        for (name, place) in [
            ("Theorem 3.2", Place::Page(2)),
            ("Thm. 3.2", Place::Page(2)),
            ("Section 1", Place::Page(1)),
            ("Appendix B", Place::Page(2)),
            ("page 2", Place::Page(2)),
            ("page 3", Place::Missing),
            ("Figure 1", Place::Page(2)),
            ("Figure 12", Place::Page(2)),
            ("Figure 2", Place::Missing),
            ("Table 4", Place::Unknown),
            ("Equation (1)", Place::Page(1)),
            ("Equation (9)", Place::Unknown),
            ("Lemma 9", Place::Missing),
            ("the proof of Lemma 9", Place::Unknown),
        ] {
            assert_eq!(k.find(name), place, "{name}");
        }
        let text = r"By \paper{Lemma 9} and \paper{Lemma 2.4}, on \paper{page 7}.";
        assert_eq!(k.missing(text), ["Lemma 9", "page 7"]);
        assert!(k.remarks(text).contains("- The explanation names Lemma 9, which the program did not find"));
        assert_eq!(k.remarks("nothing"), "");
        assert_eq!(name_for("2024-01.v2.pdf"), "2024-01.v2-explained.tex");
    }

    #[test]
    fn a_source_is_sent_with_the_numbers_it_has_in_print() {
        let source = "\\documentclass{article}\n\\newtheorem{theorem}{Theorem}[section]\n\\begin{document}\n\
                      \\section{Main}\\label{sec:main} % not for others\n\\begin{theorem}\\label{thm:one}\nWe rely on \\cite{X}.\n\\end{theorem}\n\
                      \\begin{equation}\\label{eq:b} a \\end{equation}\n\
                      \\begin{thebibliography}{1}\\bibitem{X} An Author. A Work.\\end{thebibliography}\n\\end{document}\n";
        let doc = kurt_tex::parse("p.tex", source, &|_| None);
        let Paper::Latex(text) = latex(&doc, source) else { panic!("a source") };
        assert!(!text.contains("not for others"));
        for line in
            ["Section 1: Main (\\label{sec:main})", "Theorem 1.1 (\\label{thm:one})", "Equation 1 (\\label{eq:b})"]
        {
            assert!(text.contains(line), "{line}\n{text}");
        }
        assert!(text.contains("[1] An Author. A Work. (\\cite{X})"), "{text}");
        let kb = KnowledgeBase::load().expect("the knowledge base");
        let known = Known::of_tex(&kb, &doc, "p");
        assert_eq!(known.find("Theorem 1.1"), Place::Source);
        assert_eq!(known.find("Theorem 7"), Place::Missing);
        assert_eq!(known.find("Equation (1)"), Place::Source);
        assert_eq!(known.find("Section 1"), Place::Source);
        assert_eq!(known.find("page 3"), Place::Unknown);
        assert_eq!(known.find("Figure 1"), Place::Unknown);
    }
}
