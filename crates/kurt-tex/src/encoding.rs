//! How the bytes of a source are read as text, and how text becomes bytes
//! again. Papers and bibliographies from before UTF-8 are still around, and
//! a file is written back the way it was: every byte that nobody touched
//! stays the same.

/// How a file is encoded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf8,
    /// UTF-8 but for some bytes, as in a bibliography put together from
    /// several places. Those bytes are characters of a private range.
    Mixed,
    /// Western European, in which `latin1` and `ansinew` are contained.
    Windows1252,
}

/// What Windows-1252 has in place of the control characters of Latin 1. The
/// five positions it leaves open keep those.
const HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’',
    '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/// Where the bytes that are not UTF-8 go: `0x80..=0xFF` from here on.
const STRAY: u32 = 0xED00;

fn is_stray(c: char) -> bool {
    (STRAY + 0x80..=STRAY + 0xFF).contains(&(c as u32))
}

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "utf-8",
            Encoding::Mixed => "mixed",
            Encoding::Windows1252 => "windows-1252",
        }
    }

    pub fn from_name(name: &str) -> Option<Encoding> {
        [Encoding::Utf8, Encoding::Mixed, Encoding::Windows1252].into_iter().find(|e| e.name() == name)
    }
}

/// The text of the file at `path`.
pub fn read(path: &std::path::Path) -> std::io::Result<String> {
    Ok(decode(&std::fs::read(path)?).0)
}

/// The text of a file, and how it is encoded.
pub fn decode(bytes: &[u8]) -> (String, Encoding) {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_string(), Encoding::Utf8);
    }
    let (mut mixed, mut strays) = (String::with_capacity(bytes.len() + 16), 0usize);
    for chunk in bytes.utf8_chunks() {
        mixed.push_str(chunk.valid());
        strays += chunk.invalid().len();
        mixed.extend(chunk.invalid().iter().filter_map(|&b| char::from_u32(STRAY + u32::from(b))));
    }
    let foreign = mixed.chars().filter(|c| !c.is_ascii()).count() - strays;
    // A text that has the private characters itself could not be told apart.
    if foreign > strays && mixed.chars().filter(|c| is_stray(*c)).count() == strays {
        return (mixed, Encoding::Mixed);
    }
    let western = |b: &u8| if (0x80..0xA0).contains(b) { HIGH[usize::from(b - 0x80)] } else { char::from(*b) };
    (bytes.iter().map(western).collect(), Encoding::Windows1252)
}

/// The bytes of a text, or the first character that the encoding lacks.
pub fn encode(text: &str, encoding: Encoding) -> Result<Vec<u8>, char> {
    match encoding {
        Encoding::Utf8 => Ok(text.as_bytes().to_vec()),
        Encoding::Mixed => {
            let mut out = Vec::with_capacity(text.len());
            for c in text.chars() {
                match is_stray(c) {
                    true => out.push((c as u32 - STRAY) as u8),
                    false => out.extend(c.encode_utf8(&mut [0; 4]).bytes()),
                }
            }
            Ok(out)
        }
        Encoding::Windows1252 => text
            .chars()
            .map(|c| match c as u32 {
                n @ (0..=0x7F | 0xA0..=0xFF) => Ok(n as u8),
                _ => HIGH.iter().position(|&h| h == c).map(|i| 0x80 + i as u8).ok_or(c),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_read_as_they_were_written() {
        let read = |b: &[u8]| {
            let (text, e) = decode(b);
            assert_eq!(encode(&text, e).as_deref(), Ok(b));
            (text, e.name())
        };
        assert_eq!(read("Gödel, λ".as_bytes()), ("Gödel, λ".into(), "utf-8"));
        assert_eq!(
            read(b"\\author{Kurt G\xF6del} \x93quoted\x94"),
            ("\\author{Kurt Gödel} “quoted”".into(), "windows-1252")
        );
        let mut bib = "author = {Gödel and Erdős}, title = {".as_bytes().to_vec();
        bib.extend(b"Stra\xDFe}");
        let (text, name) = read(&bib);
        assert!(text.starts_with("author = {Gödel and Erdős}, title = {Stra") && name == "mixed");
        // Whatever the bytes are, they come back.
        let every: Vec<u8> = (0..=255).collect();
        assert_eq!(read(&every).1, "windows-1252");
        let mut state = 7u32;
        for n in 0..400 {
            let bytes: Vec<u8> = (0..n % 40)
                .flat_map(|_| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    let r = (state >> 16) as u8;
                    if r < 90 { "é𝔽\u{ED90}".as_bytes().to_vec() } else { vec![r] }
                })
                .collect();
            read(&bytes);
        }
    }

    #[test]
    fn what_an_encoding_lacks_is_named() {
        assert_eq!(encode("naïve – λ", Encoding::Windows1252), Err('λ'));
        assert_eq!(encode("naïve – ok", Encoding::Windows1252).unwrap(), b"na\xEFve \x96 ok");
        assert_eq!(Encoding::from_name("windows-1252"), Some(Encoding::Windows1252));
        assert_eq!(Encoding::from_name("ebcdic"), None);
    }
}
