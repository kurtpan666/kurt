# Kurt

Kurt is a cryptographic research assistant, written in Rust with a web interface. It is named after Kurt Gödel, in the way Claude is named after Claude Shannon.

Kurt reasons like an expert system and shows its work. Its knowledge base states results of provable cryptography and complexity theory as facts and rules, and every fact cites its source. A question becomes a query. The engine derives the answer and records a certificate: a numbered derivation in which each line is a fact, an assumption you made, or a rule applied to earlier lines. A small trusted kernel re-checks every certificate before it is shown, and certificates can be exported to Coq, Lean 4 and Isabelle/HOL for an independent check.

![Kurt answering a question with a kernel-checked proof](docs/ask.png)

## What it does

**Reasoning with proofs.** Ask in English or in Kurt Logic ("Does iO plus one-way functions give public-key encryption?", `implies_bb(owf, X)`). Answers come with kernel-checked derivations, alternative derivations, a derivation graph and their sources. When something is not derivable, Kurt explains which premise is missing and, for implications, looks for a black-box separation that rules them out. Assumptions (`holds(io)`, `subset(np, bpp)`, `quantum_adversary`) can be added to any question, and contradictions with the knowledge base are reported with their own proofs.

**Knowledge base.** About 300 concepts (primitives, assumptions, constructions, security notions, idealized models, proof techniques, complexity classes, Impagliazzo's worlds, barriers, open questions, formal tools), about 1,450 facts, 115 rules and 255 references. It covers Minicrypt, Cryptomania and Obfustopia, black-box separations, joint constructions, inclusions, separations and conditional collapses among complexity classes, the relativization, natural-proofs and algebrization barriers, quantum attacks, and SNARK constructions from Groth16 and PLONK to folding schemes and hash-based polynomial commitments. A lint test proves the base theory free of contradictions.

**Maps.** The map of primitives (constructions and separations) and the inclusion diagram of complexity classes, both evaluated under your assumptions: assume P = NP, or that graph isomorphism is NP-complete, and watch what collapses and which of Impagliazzo's worlds remain.

**Reading papers.** Drop in a PDF. Kurt shows it with PDF.js and beside it its analysis: sections, numbered definitions and theorems with their proofs and dependency graph, the concepts used, what each theorem claims, whether each claim is known, ruled out by a separation, or open, advice in the style of a referee, directions for extending the work, and draft game-hopping proofs. Select a passage and ask Kurt about it.

**Corpus.** Papers from [SNARK Express](https://news.snark.express), read through its JSON API: Kurt finds the API origin in the site's Content-Security-Policy (or takes it from `KURT_SNARK_EXPRESS_API` / `--snark-express-api`), pages through the paper list with votes, venues and tags, and fetches the typed relations users recorded (a paper breaks, fixes, improves, implements or supersedes another, with evidence), so papers reported broken are flagged in search results and in the reader. Any other paper site works too (Kurt finds its RSS, Atom, JSON Feed or JSON API, and otherwise reads the paper links on its pages). Everything is merged with the knowledge base's bibliography. Every paper is classified by the concepts it is about, so a search for "IOP" finds papers on interactive oracle proofs however they phrase it. Papers link to the facts they are the source of, to related papers, and open in the reader. If the site cannot be reached from where Kurt runs, save its feed or page and import the file.

**Game-hopping proofs.** A small language for proofs by a sequence of games. Kurt chains the hops, adds the bounds with exact rational arithmetic, checks the claimed bound, decides negligibility (and why), computes concrete security, and exports an EasyCrypt skeleton and an SMT-LIB check of the bound.

**Protocols.** Alice-and-Bob descriptions compiled to ProVerif, Tamarin and Verifpal models with dishonest participants, so that man-in-the-middle attacks such as Lowe's attack on Needham-Schroeder show up (see `examples/protocols`).

**Formal tools.** A registry of 22 tools (EasyCrypt, CryptoVerif, ProVerif, Tamarin, Squirrel, DEEPSEC, Verifpal, Coq/Rocq, Lean 4, Isabelle/HOL, F*, Z3, cvc5, Verus, hax, Jasmin, Maude, and the libraries SSProve, FCF, CryptHOL, VCV-io and ArkLib), with detection, a runner with time limits and parsers that turn each tool's output into a verdict.

**Optional oracle.** With `ANTHROPIC_API_KEY` set, a language model can propose Kurt Logic queries for open-ended questions. Proposals are never trusted: each is run and only kernel-checked answers count.

## Getting started

Kurt needs Rust 1.88 or later. `pdftotext` (poppler) gives the best text extraction from PDFs; without it Kurt uses a built-in parser.

```bash
cargo build --release
```

```bash
./target/release/kurt serve
```

Then open http://127.0.0.1:7878. The command line covers the same ground:

```bash
./target/release/kurt ask "Can we build public-key encryption from one-way functions?"
```

```bash
./target/release/kurt ask "holds(pke)" --assume "holds(io)" --assume "holds(owf)"
```

```bash
./target/release/kurt export "implies_bb(owf, prf)" --target lean
```

```bash
./target/release/kurt analyze paper.pdf
```

```bash
./target/release/kurt games examples/games/elgamal.hop --easycrypt
```

```bash
./target/release/kurt protocol examples/protocols/needham_schroeder.anb --out models
```

```bash
./target/release/kurt corpus sync --url https://news.snark.express --enrich
```

```bash
./target/release/kurt corpus search "folding schemes"
```

Data (analysed papers, the corpus cache) lives in `~/.local/share/kurt` (or `--data-dir`, `KURT_DATA`). Extra knowledge-base files in a directory can be loaded with `--kb DIR`. Formal tools are found on the PATH or through `KURT_TOOL_<ID>`, e.g. `KURT_TOOL_COQ=/opt/coq/bin/coqc`.

The server binds to 127.0.0.1. Because its API runs local proof assistants, it rejects requests without its own `X-Kurt` header, with a foreign `Origin`, or addressed to a non-loopback host name; `--allow-remote` is needed to serve on another address.

## Layout

| Crate | Role |
|---|---|
| `kurt-kernel` | Terms, theories and the certificate checker (the trusted core) |
| `kurt-logic` | Kurt Logic: parser, semi-naive forward chaining, provenance, why-not explanations |
| `kurt-kb` | The knowledge base (`kb/`), reasoning API, maps, natural-language front end, lint |
| `kurt-games` | Game-hopping proofs: exact bounds, negligibility, concrete security, EasyCrypt and SMT-LIB export |
| `kurt-paper` | PDF extraction, structure, concepts, claims and critique |
| `kurt-formal` | Tool registry and runner, certificate export, protocol compiler |
| `kurt-corpus` | Paper sources, feed discovery and parsing, BM25 search, concept classification |
| `kurt-viz` | Layered graph layout |
| `kurt-oracle` | Optional language-model proposals |
| `kurt-server` | JSON API and the embedded web interface (`web/`) |
| `kurt` (`kurt-cli`) | The command line |

```bash
cargo test --workspace
```

The tests re-check exported certificates with Coq and run Z3 and cvc5 when they are installed.

## 中文說明

Kurt 是一個用 Rust 寫成、附網頁介面的密碼學研究助理。名字取自 Kurt Gödel，就像 Claude 取自 Claude Shannon 一樣。

Kurt 的推理方式像專家系統，而且每一步都可以驗證。知識庫把可證明密碼學和計算複雜性理論的結果寫成事實與規則，每條事實都附上文獻出處。你的問題會被翻譯成查詢（翻譯結果會直接顯示，方便你核對）。推理引擎推出答案的同時會產生一份證書，也就是一份編號的推導，每一行要嘛是知識庫的事實，要嘛是你給的假設，要嘛是把規則套用在前面幾行上。答案出現之前，一個很小的可信核心會把證書重新檢查一遍；證書也能匯出成 Coq、Lean 4 和 Isabelle/HOL 檔案，交給另一個獨立的核心再檢查一次。

在研究流程上，Kurt 可以在你閱讀 PDF 論文的同時拆解它的結構、定義、定理與證明之間的依賴關係，辨識其中的密碼學與複雜性概念，抽出每個定理的主張並對照知識庫，判斷它是已知結果、被黑箱分離排除，還是仍屬開放問題，再給出審稿式的建議、延伸方向，以及遊戲跳躍證明的草稿。語料庫透過 SNARK Express（news.snark.express）的 JSON API 同步論文：Kurt 從網站的 Content-Security-Policy 找出 API 位址（也可以用 `KURT_SNARK_EXPRESS_API` 指定），逐頁取回論文、票數、會議與標籤，並取回使用者記錄的論文關係（攻破、修補、改進、實作、取代，附證據連結），被回報攻破的論文會在搜尋結果和閱讀器中標示出來；其他論文網站則由 Kurt 自動找出 RSS、Atom、JSON Feed 或 JSON API。這些論文，並和知識庫的參考文獻合併，每篇論文都依概念分類，可以用概念檢索。系統對理論可證明密碼學和計算複雜性理論做了特別最佳化：原語之間的構造與分離地圖、Impagliazzo 的五個世界加上 Obfustopia、複雜性類的包含圖與條件崩塌，都能在你加入假設之後重新計算。形式化方面整合了 EasyCrypt、CryptoVerif、ProVerif、Tamarin、Squirrel、Coq、Lean、Isabelle、F*、Z3、cvc5 等工具；Alice-Bob 協議描述會編譯成帶不誠實參與者的 ProVerif、Tamarin 和 Verifpal 模型。

啟動方式是執行 `cargo build --release`，再執行 `./target/release/kurt serve`，然後用瀏覽器開啟 http://127.0.0.1:7878 。

## License

MIT. The vendored PDF.js (`web/vendor/pdfjs`) is under the Apache License 2.0.
