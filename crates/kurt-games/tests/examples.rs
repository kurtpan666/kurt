//! Every example proof in `examples/games` must parse, chain and verify.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use kurt_games::{Negligibility, check_source};

fn examples() -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/games");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("examples/games exists") {
        let path = entry.expect("readable entry").path();
        if path.extension().is_some_and(|e| e == "hop") {
            let src = std::fs::read_to_string(&path).expect("readable example");
            out.push((path.file_name().unwrap().to_string_lossy().into_owned(), src));
        }
    }
    out.sort();
    out
}

#[test]
fn all_examples_verify() {
    let ex = examples();
    assert!(ex.len() >= 5);
    for (name, src) in ex {
        let reports = check_source(&src).unwrap_or_else(|e| panic!("{name}: {e}"));
        for r in reports {
            let claim = r.claim.as_ref().unwrap_or_else(|| panic!("{name}: no claim"));
            assert!(claim.holds, "{name}: claim does not hold: {claim:?}");
            if name == "complexity_leveraging.hop" {
                assert_eq!(r.negligibility, Negligibility::Conditional, "{name}");
            } else {
                assert_eq!(r.negligibility, Negligibility::Negligible, "{name}: {:?}", r.terms);
            }
            assert!(r.easycrypt.contains("lemma security"), "{name}");
        }
    }
}

#[test]
fn fiat_shamir_sumcheck_numbers() {
    let src = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/games/fiat_shamir_sumcheck.hop"),
    )
    .unwrap();
    let r = check_source(&src).unwrap().remove(0);
    let c = r.concrete.unwrap();
    // (2^64 + 1) · 90 / 2^128 ≈ 2^-57.5
    assert!((c.security_bits - 57.5).abs() < 0.1, "{}", c.security_bits);
}

/// With EasyCrypt installed, every exported skeleton must compile: the hop
/// lemmas are admitted, so this checks that the final bound really follows
/// from them by arithmetic EasyCrypt's SMT back ends can do.
#[test]
fn easycrypt_skeletons_compile() {
    let bin = std::env::var_os("KURT_TOOL_EASYCRYPT").map(PathBuf::from).or_else(|| {
        std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join("easycrypt")).find(|p| p.is_file())
    });
    let Some(bin) = bin else {
        eprintln!("easycrypt not installed; skipping");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    for (name, src) in examples() {
        for r in check_source(&src).unwrap() {
            let file = dir.path().join(format!("{}.ec", r.name));
            std::fs::write(&file, &r.easycrypt).unwrap();
            let out = std::process::Command::new(&bin).arg("compile").arg(&file).output().unwrap();
            let log = String::from_utf8_lossy(&out.stdout).replace('\r', "\n") + &String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() && !log.contains("[critical]"),
                "{name}: EasyCrypt rejects the skeleton\n{log}"
            );
        }
    }
}
