//! Minimal starter files, one per runnable tool, used by the Formalize view
//! to open an editor with something that already checks.

pub fn template(tool: &str) -> Option<(&'static str, &'static str)> {
    Some(match tool {
        "coq" => (
            "KurtExample.v",
            "(* Kurt starter. *)\nTheorem kurt_example : forall P Q : Prop, P /\\ Q -> Q /\\ P.\nProof.\n  intros P Q [HP HQ]. split; assumption.\nQed.\n",
        ),
        "lean" => (
            "KurtExample.lean",
            "-- Kurt starter.\ntheorem kurt_example (p q : Prop) (hp : p) (hq : q) : q ∧ p := ⟨hq, hp⟩\n",
        ),
        "isabelle" => (
            "Kurt_Example.thy",
            "theory Kurt_Example\n  imports Main\nbegin\n\nlemma kurt_example: \"P & Q ==> Q & P\"\n  by blast\n\nend\n",
        ),
        "z3" | "cvc5" => (
            "kurt_example.smt2",
            "; Kurt starter: can a real square be negative? (unsat expected)\n(set-logic QF_NRA)\n(declare-const x Real)\n(assert (< (* x x) 0.0))\n(check-sat)\n",
        ),
        "proverif" => (
            "kurt_example.pv",
            "(* Kurt starter: secrecy of s sent under a long-term key. *)\nfree c: channel.\nfree k: bitstring [private].\nfree s: bitstring [private].\nfun senc(bitstring, bitstring): bitstring.\nreduc forall m: bitstring, kk: bitstring; sdec(senc(m, kk), kk) = m.\nquery attacker(s).\nprocess out(c, senc(s, k))\n",
        ),
        "tamarin" => (
            "kurt_example.spthy",
            "theory KurtExample\nbegin\n\nbuiltins: symmetric-encryption\n\nrule Setup:\n  [ Fr(~k) ] --> [ !Key(~k) ]\n\nrule Send:\n  [ !Key(k), Fr(~s) ] --[ Secret(~s) ]-> [ Out(senc(~s, k)) ]\n\nlemma secrecy:\n  \"All s #i. Secret(s) @ #i ==> not (Ex #j. K(s) @ #j)\"\n\nend\n",
        ),
        "verifpal" => (
            "kurt_example.vp",
            "attacker[active]\n\nprincipal Alice[\n    knows private k\n    generates m\n    c = ENC(k, m)\n]\n\nprincipal Bob[\n    knows private k\n]\n\nAlice -> Bob: c\n\nprincipal Bob[\n    m_b = DEC(k, c)\n]\n\nqueries[\n    confidentiality? m\n]\n",
        ),
        "easycrypt" => (
            "kurt_example.ec",
            "require import AllCore.\n\nlemma kurt_example (x y : int) : x + y = y + x.\nproof. by rewrite addzC. qed.\n",
        ),
        "fstar" => ("KurtExample.fst", "module KurtExample\n\nlet incr (x: int) : y: int{y > x} = x + 1\n"),
        _ => return None,
    })
}
