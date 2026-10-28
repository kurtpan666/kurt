//! Built-in predicates. They are decided by computation on ground arguments
//! instead of being looked up, and they may only appear in rule bodies.

use crate::term::Term;

/// Arity of a built-in predicate, or `None` if `name` is not built in.
pub fn arity(name: &str) -> Option<usize> {
    match name {
        "neq" | "lt" | "le" => Some(2),
        _ => None,
    }
}

/// Decides a ground built-in atom. `None` means the atom is not a built-in or
/// is ill-formed (non-ground, wrong arity, non-integer comparison).
pub fn eval(atom: &Term) -> Option<bool> {
    let (name, n) = atom.functor()?;
    if arity(name)? != n || !atom.is_ground() {
        return None;
    }
    let args = atom.args();
    match name {
        "neq" => Some(args[0] != args[1]),
        "lt" | "le" => match (&args[0], &args[1]) {
            (Term::Int(a), Term::Int(b)) => Some(if name == "lt" { a < b } else { a <= b }),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins() {
        let t = |s: &str| Term::parse(s).unwrap();
        assert_eq!(eval(&t("neq(a, b)")), Some(true));
        assert_eq!(eval(&t("neq(a, a)")), Some(false));
        assert_eq!(eval(&t("lt(1, 2)")), Some(true));
        assert_eq!(eval(&t("le(2, 2)")), Some(true));
        assert_eq!(eval(&t("lt(a, 2)")), None);
        assert_eq!(eval(&t("neq(X, a)")), None);
        assert_eq!(eval(&t("p(a)")), None);
    }
}
