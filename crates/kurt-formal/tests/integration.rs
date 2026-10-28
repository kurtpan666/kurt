//! Integration tests: certificate export (re-checked by Coq when available),
//! protocol compilation, and live runs of installed tools.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use kurt_formal::{Target, Verdict, compile_protocol, export_certificate, registry, run_tool, templates};
use kurt_kb::KnowledgeBase;
use kurt_kernel::Term;

fn certificates(kb: &KnowledgeBase) -> Vec<kurt_kernel::Certificate> {
    let mut out = Vec::new();
    let base = kb.base();
    for atom in
        ["implies_bb(owf, zk_np)", "bb_separated(owf, pke)", "subset(ph, p_sharp_p)", "quantum_vulnerable(plonk)"]
    {
        let t = Term::parse(atom).unwrap();
        out.push(base.certificate_for(&t).unwrap_or_else(|| panic!("{atom} is derivable")));
    }
    // A conditional derivation using hypotheses and a joint construction.
    let hyps = vec![Term::parse("holds(io)").unwrap(), Term::parse("holds(owf)").unwrap()];
    let m = kb.model_with(&hyps).unwrap();
    out.push(m.certificate_for(&Term::parse("holds(pke)").unwrap()).unwrap());
    let hyps = vec![Term::parse("complete(graph_isomorphism, np)").unwrap()];
    let m = kb.model_with(&hyps).unwrap();
    out.push(m.certificate_for(&Term::parse("subset(ph, sigma2)").unwrap()).unwrap());
    out
}

#[test]
fn exports_are_well_formed() {
    let kb = KnowledgeBase::load().unwrap();
    for cert in certificates(&kb) {
        for target in [Target::Coq, Target::Lean, Target::Isabelle] {
            let text = export_certificate(kb.theory(), &cert, target).unwrap();
            assert!(text.contains("kurt_goal"), "{target:?}");
        }
    }
    // Tampered certificates are refused.
    let mut bad = certificates(&kb).remove(0);
    bad.lines[0].atom = Term::parse("implies_bb(owf, pke)").unwrap();
    assert!(export_certificate(kb.theory(), &bad, Target::Coq).is_err());
}

#[test]
fn coq_rechecks_kurt_certificates() {
    if registry::binary(registry::tool("coq").unwrap()).is_none() {
        eprintln!("coqc not installed; skipping");
        return;
    }
    let kb = KnowledgeBase::load().unwrap();
    for cert in certificates(&kb) {
        let text = export_certificate(kb.theory(), &cert, Target::Coq).unwrap();
        let r = run_tool(
            "coq",
            &[(Target::Coq.file_name().into(), text.clone())],
            Target::Coq.file_name(),
            Duration::from_secs(120),
        )
        .unwrap();
        assert_eq!(
            r.verdict,
            Verdict::Verified,
            "Coq rejected the export of {}:\n{}\n{}\n{}",
            cert.goal,
            text,
            r.stdout,
            r.stderr
        );
    }
}

#[test]
fn templates_check_with_installed_tools() {
    for id in ["coq", "z3", "cvc5"] {
        let tool = registry::tool(id).unwrap();
        if registry::binary(tool).is_none() {
            continue;
        }
        let (file, text) = templates::template(id).unwrap();
        let r = run_tool(id, &[(file.into(), text.into())], file, Duration::from_secs(60)).unwrap();
        assert_eq!(r.verdict, Verdict::Verified, "{id}: {} {}", r.stdout, r.stderr);
    }
}

const SIGNED_DH: &str = include_str!("../../../examples/protocols/signed_dh.anb");
const NS: &str = include_str!("../../../examples/protocols/needham_schroeder.anb");
const NSL: &str = include_str!("../../../examples/protocols/needham_schroeder_lowe.anb");

#[test]
fn compiles_signed_dh() {
    let m = compile_protocol(SIGNED_DH).unwrap();
    assert!(m.proverif.contains("equation forall x: bitstring, y: bitstring; exp(exp(g, x), y) = exp(exp(g, y), x)."));
    assert!(m.proverif.contains("let role_A(id_A: bitstring, id_B: bitstring) ="));
    assert!(m.proverif.contains("let pk_skB = pk(lt_skB(id_B)) in"));
    assert!(m.proverif.contains("checksign("));
    assert!(m.proverif.contains("inj-event(end_B_A(x, y, z)) ==> inj-event(begin_B_A(x, y, z))"));
    assert!(m.proverif.contains("query attacker(secret_A_"));
    assert!(m.proverif.contains("out(c, lt_skA(Mallory));"));
    assert!(m.proverif.contains("(!in(c, id_B: bitstring); role_A(A, id_B))"));
    assert!(m.tamarin.contains("builtins: hashing, diffie-hellman, signing"));
    assert!(m.tamarin.contains("Eq(verify("));
    assert!(m.tamarin.contains("rule Reveal_A:"));
    assert!(m.tamarin.contains("lemma injective_agreement_B_A"));
    assert!(m.tamarin.contains("'g'^~x"));
    let v = m.verifpal.expect("verifpal model");
    assert!(v.contains("SIGNVERIF("));
    assert!(v.contains("confidentiality? secret_a"));
    assert!(v.contains("authentication? B -> A:"));
}

/// The identity check that distinguishes NSL from NS must survive
/// compilation: A compares the identity inside message 2 with its peer.
#[test]
fn lowe_fix_is_an_identity_check() {
    let nsl = compile_protocol(NSL).unwrap();
    let ns = compile_protocol(NS).unwrap();
    assert!(nsl.proverif.contains("if v5 = id_B then"));
    assert!(!ns.proverif.contains("= id_B then\n  event begin_A_B"));
    assert!(nsl.tamarin.contains("In(aenc(<~na, v4, $B>, pk(~skA)))"));
    assert!(ns.tamarin.contains("In(aenc(<~na, v4>, pk(~skA)))"));
    // Claims are made only with honest peers, and only after the run.
    for m in [&nsl, &ns] {
        assert!(m.proverif.contains("if id_B = B then"));
        assert!(m.proverif.contains("if id_A = A then"));
        assert!(m.tamarin.contains("Honest($A), Honest($B)"));
    }
}
