//! Concept IDs: short, permanent names for the concepts of the knowledge
//! base, to cite in a paper, link to, and keep in notes.
//!
//! An ID is six characters of Crockford's base 32 (the digits and the
//! capital letters without I, L, O and U), such as `895FM5`. The first is a
//! digit: 1 to 9 for the concepts of Kurt's own knowledge base, 0 for those a
//! person adds of their own, so that the two never collide. The next four are
//! random and the last is a check character, the Luhn algorithm mod 32 as in
//! Math 2.0's tags, which catches every single mistyped character and almost
//! every swap of two neighbours: all of them in the IDs Kurt gives, which
//! never have a 0 next to a Z, the one swap the algorithm misses. An ID is
//! given once, never changed and never given again, even after its concept is
//! retired (`kb/ids.toml` keeps them all).
//!
//! The scheme follows Math 2.0 (math2.tamnd.com): random rather than
//! sequential, so that an ID claims nothing about order, age or importance;
//! checked, so that a mistyped one is refused rather than taken for its
//! neighbour; and written in one canonical form, upper case, to which input
//! is brought (lower case, spaces and hyphens, and I, L and O for 1, 1 and 0
//! are all understood). Because it begins with a digit, an ID never reads as
//! a concept's symbol, name or acronym, nor as a reference key.
//!
//! Math 2.0's own tags are ten characters of the same alphabet with the same
//! check; this module reads them too, for the concepts that are the same in
//! both.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

/// Crockford's base 32.
pub const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The length of a concept ID.
pub const LEN: usize = 6;

/// The length of a Math 2.0 tag.
pub const MATH2_LEN: usize = 10;

/// Math 2.0's tags from before its check character, valid forever.
pub const MATH2_LEGACY: [&str; 3] = ["3C53TD", "AAYEQE", "G5S1M9"];

/// Why what was typed is not a concept ID.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("a concept ID has six characters, not {0}")]
    Length(usize),
    #[error("`{0}` is not a character of concept IDs (digits and capital letters, without I, L, O and U)")]
    Character(char),
    #[error("a concept ID begins with a digit")]
    First,
    #[error("its check character does not match, so a character is probably mistyped")]
    Check,
}

fn value(c: u8) -> Option<u32> {
    ALPHABET.iter().position(|&a| a == c).map(|i| i as u32)
}

/// The check character of `payload`: the Luhn algorithm mod 32. From the
/// rightmost character leftwards the values are weighted 2, 1, 2, 1, ...,
/// each product contributes the sum of its two base-32 digits, and the check
/// character brings the total to a multiple of 32. `None` if the payload has
/// a character outside the alphabet.
pub fn check_char(payload: &str) -> Option<char> {
    let mut sum = 0;
    for (i, c) in payload.bytes().rev().enumerate() {
        let v = value(c)? * if i % 2 == 0 { 2 } else { 1 };
        sum += v / 32 + v % 32;
    }
    Some(ALPHABET[((32 - sum % 32) % 32) as usize] as char)
}

/// Whether the last character of `s` is the check character of the rest.
pub fn has_valid_check(s: &str) -> bool {
    if s.len() < 2 || !s.is_ascii() {
        return false;
    }
    let (payload, last) = s.split_at(s.len() - 1);
    check_char(payload).is_some_and(|c| last.starts_with(c))
}

/// Whether `s` is a concept ID as written: six characters of the alphabet,
/// a digit first, and the right check character.
pub fn is_id(s: &str) -> bool {
    s.len() == LEN && s.as_bytes()[0].is_ascii_digit() && s.bytes().all(|b| value(b).is_some()) && has_valid_check(s)
}

/// Whether an ID belongs to a person's own concepts rather than Kurt's.
pub fn is_own(id: &str) -> bool {
    id.starts_with('0')
}

/// Whether an ID is one Kurt would give: besides being well formed, it has
/// at least two letters (so that it never reads as a number), does not begin
/// like a Mathematics Subject Classification code (`94A60`), is no
/// hexadecimal number (`0XAB12`), has no 0 next to a Z (whose swap the check
/// would miss), and is none of Math 2.0's six-character tags.
pub fn readable(id: &str) -> bool {
    if !is_id(id) {
        return false;
    }
    let b = id.as_bytes();
    let letters = b.iter().filter(|c| c.is_ascii_uppercase()).count();
    let msc = b[0].is_ascii_digit()
        && b[1].is_ascii_digit()
        && b[2].is_ascii_uppercase()
        && b[3].is_ascii_digit()
        && b[4].is_ascii_digit();
    let hex = id.starts_with("0X") && b[2..].iter().all(u8::is_ascii_hexdigit);
    let blind = id.contains("0Z") || id.contains("Z0");
    letters >= 2 && !msc && !hex && !blind && !MATH2_LEGACY.contains(&id)
}

/// Brings what was typed to the canonical form of an ID, if it is one:
/// upper case, without spaces and hyphens, with I and L read as 1 and O as 0.
pub fn normalize(typed: &str) -> Result<String, IdError> {
    let id = canonical(typed);
    let n = id.chars().count();
    if n != LEN {
        return Err(IdError::Length(n));
    }
    if let Some(c) = id.chars().find(|c| !c.is_ascii() || value(*c as u8).is_none()) {
        return Err(IdError::Character(c));
    }
    if !id.as_bytes()[0].is_ascii_digit() {
        return Err(IdError::First);
    }
    if !has_valid_check(&id) {
        return Err(IdError::Check);
    }
    Ok(id)
}

/// Upper case, without spaces and hyphens, with Crockford's readings of I,
/// L and O.
fn canonical(typed: &str) -> String {
    typed
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '\u{2010}' | '\u{2011}'))
        .map(|c| match c.to_ascii_uppercase() {
            'I' | 'L' => '1',
            'O' => '0',
            u => u,
        })
        .collect()
}

/// Whether what was typed is shaped like an ID, rightly or not: a digit and
/// five more letters or digits, perhaps in two groups of three. Only then is
/// a failed check worth a word; `3-party` and `oracle` are not IDs.
pub fn looks_like_id(typed: &str) -> bool {
    let t = typed.trim();
    let b = t.as_bytes();
    let alnum = |s: &[u8]| s.iter().all(u8::is_ascii_alphanumeric);
    let whole = b.len() == LEN && alnum(b);
    let grouped = b.len() == LEN + 1 && matches!(b[3], b' ' | b'-') && alnum(&b[..3]) && alnum(&b[4..]);
    (whole || grouped) && b[0].is_ascii_digit()
}

/// A fresh ID: for a person's own concept if `own`, else for Kurt's
/// knowledge base. `taken` says which IDs are not to be given, those given
/// before among them.
pub fn mint(own: bool, taken: impl Fn(&str) -> bool) -> String {
    let state = RandomState::new();
    for n in 0u64.. {
        let mut h = state.build_hasher();
        h.write_u64(n);
        let mut r = h.finish();
        let mut payload = String::with_capacity(LEN);
        payload.push(if own { '0' } else { char::from(b'1' + (r % 9) as u8) });
        r /= 9;
        for _ in 1..LEN - 1 {
            payload.push(char::from(ALPHABET[(r % 32) as usize]));
            r /= 32;
        }
        let id = match check_char(&payload) {
            Some(c) => format!("{payload}{c}"),
            None => continue,
        };
        if readable(&id) && !taken(&id) {
            return id;
        }
    }
    unreachable!("the IDs ran out")
}

/// A Math 2.0 tag in its canonical form, if `typed` is one: ten characters
/// with the right check character (perhaps in two groups of five), or one of
/// the three tags from before the check.
pub fn math2_tag(typed: &str) -> Option<String> {
    let t = canonical(typed.trim());
    if MATH2_LEGACY.contains(&t.as_str()) {
        return Some(t);
    }
    (t.len() == MATH2_LEN && t.bytes().all(|b| value(b).is_some()) && has_valid_check(&t)).then_some(t)
}

/// Whether `s` is a Math 2.0 tag as written, in canonical form.
pub fn is_math2_tag(s: &str) -> bool {
    math2_tag(s).as_deref() == Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_is_math2s() {
        // The example of Math 2.0's specification of identifiers.
        assert_eq!(check_char("7K3QX2M9R"), Some('2'));
        assert!(is_math2_tag("7K3QX2M9R2"));
        assert!(!is_math2_tag("7K3XQ2M9R2"), "a swap of neighbours");
        assert!(!is_math2_tag("7KZQX2M9R2"), "one character changed");
        assert_eq!(math2_tag("7k3qx-2m9r2").as_deref(), Some("7K3QX2M9R2"));
        for legacy in MATH2_LEGACY {
            assert!(is_math2_tag(legacy));
        }
        // Tags of nodes Kurt's concepts are aligned with.
        for t in ["RA37YDW2TY", "MD9THSA21A", "TAKWH3D7R6", "0EGSEE9J9R", "V2H30SA654"] {
            assert!(is_math2_tag(t), "{t}");
        }
    }

    #[test]
    fn the_check_misses_only_the_swap_of_0_and_z() {
        let with = |payload: &str| format!("{payload}{}", check_char(payload).unwrap());
        let id = with("40ZQK");
        assert!(is_id(&id));
        assert!(is_id(&id.replace("0Z", "Z0")));
        for a in ALPHABET {
            for b in ALPHABET {
                if a < b && (*a, *b) != (b'0', b'Z') {
                    let pair = format!("4{}{}QK", *a as char, *b as char);
                    let fine = with(&pair);
                    let swapped = format!("4{}{}QK{}", *b as char, *a as char, &fine[5..]);
                    assert!(!is_id(&swapped), "{fine} -> {swapped}");
                }
            }
        }
    }

    #[test]
    fn every_slip_of_one_character_or_one_swap_is_caught() {
        let taken = |_: &str| false;
        for own in [false, true] {
            for _ in 0..50 {
                let id = mint(own, taken);
                assert!(is_id(&id) && readable(&id), "{id}");
                assert_eq!(is_own(&id), own);
                let b = id.as_bytes();
                for i in 0..LEN {
                    for &c in ALPHABET {
                        if c != b[i] {
                            let mut slip = b.to_vec();
                            slip[i] = c;
                            let slip = String::from_utf8(slip).unwrap();
                            assert!(!is_id(&slip), "{id} -> {slip}");
                        }
                    }
                    if i + 1 < LEN && b[i] != b[i + 1] {
                        let mut swap = b.to_vec();
                        swap.swap(i, i + 1);
                        let swap = String::from_utf8(swap).unwrap();
                        assert!(!is_id(&swap), "{id} -> {swap}");
                    }
                }
            }
        }
    }

    #[test]
    fn typed_ids_are_brought_to_their_form() {
        let id = mint(false, |_| false);
        assert_eq!(normalize(&id.to_lowercase()), Ok(id.clone()));
        assert_eq!(normalize(&format!(" {}-{} ", &id[..3], &id[3..])), Ok(id.clone()));
        let read = id.replace('1', "l").replace('0', "o");
        if read.as_bytes()[0].is_ascii_digit() {
            assert_eq!(normalize(&read), Ok(id.clone()));
        }
        let mut wrong = id.clone().into_bytes();
        wrong[5] = if wrong[5] == b'A' { b'B' } else { b'A' };
        assert_eq!(normalize(std::str::from_utf8(&wrong).unwrap()), Err(IdError::Check));
        assert_eq!(normalize("4FQ2K"), Err(IdError::Length(5)));
        assert_eq!(normalize("4FQ2KU"), Err(IdError::Character('U')));
        assert_eq!(normalize("AFQ2KX"), Err(IdError::First));
    }

    #[test]
    fn only_what_is_shaped_like_an_id_is_read_as_one() {
        assert!(looks_like_id("4FQ2KX"));
        assert!(looks_like_id("4fq 2kx"));
        assert!(looks_like_id("4FQ-2KX"));
        assert!(!looks_like_id("3-party"));
        assert!(!looks_like_id("oracle"));
        assert!(!looks_like_id("HILL99"));
        assert!(!looks_like_id("4FQ2KX7"));
    }

    #[test]
    fn ids_never_read_as_numbers_or_codes() {
        let with = |payload: &str| format!("{payload}{}", check_char(payload).unwrap());
        assert!(!readable(&with("12345")), "no letters");
        assert!(!readable(&with("1E500")), "a number in scientific notation");
        assert!(!readable(&with("94A60")), "a classification code");
        assert!(!readable(&with("0XAB1")), "a hexadecimal number");
        assert!(!readable(&with("40ZQK")), "a 0 next to a Z");
        assert!(readable(&with("4FQ2K")));
        assert!(!readable("3C53TD"), "Math 2.0's tag");
    }

    #[test]
    fn minting_avoids_what_is_taken() {
        let first = mint(false, |_| false);
        let second = mint(false, |id| id == first);
        assert_ne!(first, second);
    }
}
