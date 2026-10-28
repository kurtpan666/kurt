//! Prints Kurt's analysis of a PDF as JSON:
//! `cargo run -p kurt-paper --example analyze -- paper.pdf`

fn main() {
    let path = std::env::args().nth(1).expect("usage: analyze FILE.pdf");
    let bytes = std::fs::read(&path).expect("readable file");
    let kb = kurt_kb::KnowledgeBase::load().expect("knowledge base");
    let text = kurt_paper::extract(&bytes).expect("text extraction");
    let a = kurt_paper::analyze(&kb, &text, &kurt_paper::paper_id(&bytes));
    println!("{}", serde_json::to_string_pretty(&a).expect("serializable"));
}
