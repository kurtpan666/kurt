//! SyncTeX: from a source line to a place in the PDF and back, through the
//! `synctex` command that ships with TeX distributions.

use std::path::Path;
use std::time::Duration;

use kurt_formal::run::run_command;
use serde::Serialize;

use crate::engine::which;

/// A place on a page, in PDF points from the top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PdfSpot {
    /// 1-based.
    pub page: u32,
    pub x: f64,
    pub y: f64,
    /// The box of the typeset material: left, top of the line, width, height.
    pub h: f64,
    pub v: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceSpot {
    pub file: String,
    pub line: u32,
    /// 0 when unknown.
    pub column: u32,
}

pub fn available() -> bool {
    which("synctex").is_some()
}

fn field<'a>(block: &'a str, name: &str) -> Option<&'a str> {
    block.lines().find_map(|l| l.strip_prefix(name)).map(str::trim)
}

fn blocks(out: &str) -> impl Iterator<Item = &str> {
    out.split("SyncTeX result begin").skip(1).flat_map(|b| b.split("Output:").skip(1))
}

/// Parses the output of `synctex view`.
pub fn parse_view(out: &str) -> Vec<PdfSpot> {
    blocks(out)
        .filter_map(|b| {
            let num = |n: &str| field(b, n).and_then(|v| v.parse::<f64>().ok());
            Some(PdfSpot {
                page: field(b, "Page:")?.parse().ok()?,
                x: num("x:")?,
                y: num("y:")?,
                h: num("h:")?,
                v: num("v:")?,
                width: num("W:")?,
                height: num("H:")?,
            })
        })
        .collect()
}

/// Parses the output of `synctex edit`.
pub fn parse_edit(out: &str) -> Option<SourceSpot> {
    blocks(out).find_map(|b| {
        Some(SourceSpot {
            file: field(b, "Input:")?.to_string(),
            line: field(b, "Line:")?.parse().ok()?,
            column: field(b, "Column:").and_then(|c| c.parse::<i64>().ok()).map(|c| c.max(0) as u32).unwrap_or(0),
        })
    })
}

/// Where `line` of `input` (as TeX knew it: absolute, or relative to the
/// directory it ran in) ended up in `pdf`.
pub fn forward(pdf: &Path, input: &Path, line: u32, column: u32) -> Vec<PdfSpot> {
    let Some(bin) = which("synctex") else { return Vec::new() };
    let run = |name: String| {
        let args = vec![
            "view".to_string(),
            "-i".into(),
            format!("{line}:{column}:{name}"),
            "-o".into(),
            pdf.display().to_string(),
        ];
        run_command(&bin, &args, pdf.parent(), Duration::from_secs(10))
            .map(|o| parse_view(&o.stdout))
            .unwrap_or_default()
    };
    let spots = run(input.display().to_string());
    if !spots.is_empty() {
        return spots;
    }
    // TeX records `dir/./file.tex` for files given relative to its directory.
    match (input.parent(), input.file_name()) {
        (Some(dir), Some(name)) => run(format!("{}/./{}", dir.display(), name.to_string_lossy())),
        _ => spots,
    }
}

/// The source line behind the point (`x`, `y`) of `page` in `pdf`.
pub fn inverse(pdf: &Path, page: u32, x: f64, y: f64) -> Option<SourceSpot> {
    let bin = which("synctex")?;
    let args = vec!["edit".to_string(), "-o".into(), format!("{page}:{x:.2}:{y:.2}:{}", pdf.display())];
    let out = run_command(&bin, &args, pdf.parent(), Duration::from_secs(10)).ok()?;
    parse_edit(&out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_parsed() {
        let view = "This is SyncTeX command line utility, version 1.5\nSyncTeX result begin\nOutput:/tmp/x/main.pdf\nPage:2\nx:133.768\ny:147.243\nh:133.768\nv:150.243\nW:343.711\nH:10.000\nbefore:\noffset:0\nmiddle:\nafter:\nSyncTeX result end\n";
        let spots = parse_view(view);
        assert_eq!(spots.len(), 1);
        assert_eq!((spots[0].page, spots[0].x, spots[0].width), (2, 133.768, 343.711));
        let edit = "SyncTeX result begin\nOutput:/tmp/x/main.pdf\nInput:/tmp/x/./main.tex\nLine:12\nColumn:-1\nOffset:0\nContext:\nSyncTeX result end\n";
        assert_eq!(parse_edit(edit), Some(SourceSpot { file: "/tmp/x/./main.tex".into(), line: 12, column: 0 }));
        assert!(parse_view("nothing").is_empty());
    }
}
