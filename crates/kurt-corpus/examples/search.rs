//! Searches the seed corpus: `cargo run -p kurt-corpus --example search --
//! "folding schemes"`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let q = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let kb = kurt_kb::KnowledgeBase::load()?;
    let corpus = kurt_corpus::Corpus::seed(&kb);
    let r = corpus.search(Some(&kb), &kurt_corpus::SearchQuery { q, limit: Some(8), ..Default::default() });
    println!("{} hits; concepts in the query: {:?}", r.total, r.concepts);
    for h in r.hits {
        let p = &h.paper;
        println!(
            "{:6.2}  {} ({})\n        topics: {}\n        areas: {}",
            h.score,
            p.title,
            p.date.as_deref().unwrap_or("?"),
            p.topics.iter().take(6).cloned().collect::<Vec<_>>().join(", "),
            p.areas.join(", ")
        );
    }
    Ok(())
}
