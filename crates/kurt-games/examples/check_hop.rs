//! Prints the JSON report for every proof in a `.hop` file:
//! `cargo run -p kurt-games --example check_hop -- examples/games/elgamal.hop`

fn main() {
    let path = std::env::args().nth(1).expect("usage: check_hop FILE.hop");
    let src = std::fs::read_to_string(&path).expect("readable file");
    match kurt_games::check_source(&src) {
        Ok(reports) => println!("{}", serde_json::to_string_pretty(&reports).expect("serializable")),
        Err(e) => {
            eprintln!("{path}:{e}");
            std::process::exit(1);
        }
    }
}
