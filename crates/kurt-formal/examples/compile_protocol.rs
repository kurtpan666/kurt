//! Compiles an Alice-and-Bob protocol description and prints the ProVerif,
//! Tamarin and Verifpal models: `cargo run -p kurt-formal --example
//! compile_protocol -- examples/protocols/signed_dh.anb`.

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: compile_protocol <file.anb>");
        std::process::exit(2);
    };
    let src = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        }
    };
    match kurt_formal::compile_protocol(&src) {
        Ok(m) => {
            println!("==== ProVerif ====\n{}", m.proverif);
            println!("==== Tamarin ====\n{}", m.tamarin);
            match (m.verifpal, m.verifpal_error) {
                (Some(v), _) => println!("==== Verifpal ====\n{v}"),
                (None, Some(e)) => println!("==== Verifpal ====\n(not expressible: {e})"),
                (None, None) => {}
            }
        }
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        }
    }
}
