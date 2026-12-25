//! Concept IDs on the command line: finding a concept by its ID, minting
//! fresh ones, and checking that the register only grows.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::{Command, Output};

fn kurt(args: &[&str]) -> Output {
    let data = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_kurt"))
        .args(args)
        .env_remove("KURT_KB")
        .env("KURT_DATA", data.path())
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn register() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../kb/ids.toml")).unwrap()
}

/// The ID `kb/ids.toml` gives to `symbol`.
fn uid_of(symbol: &str) -> String {
    let line = register().lines().find(|l| l.ends_with(&format!(" = \"{symbol}\""))).unwrap().to_string();
    line.split('"').nth(1).unwrap().to_string()
}

#[test]
fn a_concept_is_found_by_its_id_and_a_mistyped_one_is_refused() {
    let uid = uid_of("owf");
    let o = kurt(&["kb", "concept", &uid.to_lowercase()]);
    assert!(o.status.success(), "{}", text(&o));
    let out = text(&o);
    assert!(out.starts_with("One-way function (primitive)\n"), "{out}");
    assert!(out.contains(&format!("ID {uid} · kurt://concept/{uid} · symbol owf")), "{out}");
    assert!(out.contains("The same: Math 2.0 RA37YDW2TY <https://math2.tamnd.com/node/RA37YDW2TY/>"), "{out}");

    let slip = format!("{}{}", &uid[..5], if uid.ends_with('A') { 'B' } else { 'A' });
    let o = kurt(&["kb", "concept", &slip]);
    assert!(!o.status.success());
    assert!(text(&o).contains("check character does not match"), "{}", text(&o));
}

#[test]
fn fresh_ids_are_given_to_no_concept() {
    let o = kurt(&["kb", "mint", "--kurt", "5"]);
    assert!(o.status.success(), "{}", text(&o));
    let given = register();
    let minted: Vec<String> = String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect();
    assert_eq!(minted.len(), 5);
    for id in &minted {
        assert!(kurt_kb::ids::readable(id) && !kurt_kb::ids::is_own(id), "{id}");
        assert!(!given.contains(&format!("\"{id}\"")), "{id} was given before");
    }
    let o = kurt(&["kb", "mint"]);
    let own = String::from_utf8_lossy(&o.stdout).trim().to_string();
    assert!(kurt_kb::ids::readable(&own) && kurt_kb::ids::is_own(&own), "{own}");
}

#[test]
fn the_register_only_grows() {
    let dir = tempfile::tempdir().unwrap();
    let before = dir.path().join("ids.toml");
    std::fs::write(&before, register()).unwrap();
    let o = kurt(&["kb", "ids", "--kept", before.to_str().unwrap()]);
    assert!(o.status.success(), "{}", text(&o));

    // An ID given before and gone now, and one given to another concept.
    let uid = uid_of("prg");
    let earlier = register().replace(&format!("\"{uid}\" = \"prg\""), &format!("\"{uid}\" = \"prf\"")).replacen(
        "[given]\n",
        "[given]\n\"1ZZZZZ\" = \"gone\"\n",
        1,
    );
    std::fs::write(&before, earlier).unwrap();
    let o = kurt(&["kb", "ids", "--kept", before.to_str().unwrap()]);
    assert!(!o.status.success());
    let out = text(&o);
    assert!(out.contains("`1ZZZZZ`, given to `gone`, is no longer in the register"), "{out}");
    assert!(out.contains(&format!("`{uid}` was given to `prf`, but the register now gives it to `prg`")), "{out}");
}
