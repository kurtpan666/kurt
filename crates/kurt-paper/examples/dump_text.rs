//! Prints the text Kurt extracts from a PDF, page by page:
//! `cargo run -p kurt-paper --example dump_text -- paper.pdf`

fn main() {
    let path = std::env::args().nth(1).expect("usage: dump_text FILE.pdf");
    let bytes = std::fs::read(&path).expect("readable file");
    match kurt_paper::extract(&bytes) {
        Ok(t) => {
            println!("method: {}  meta: {:?}", t.method, t.meta);
            for (i, p) in t.pages.iter().enumerate() {
                println!("===== page {} =====\n{p}", i + 1);
            }
        }
        Err(e) => eprintln!("{e}"),
    }
}
