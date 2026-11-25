# Kurt

Kurt is a workbench for reading, writing and verifying cryptography papers, written in Rust with an interface that runs in the browser. It is named after Kurt Gödel, in the way Claude is named after Claude Shannon.

There is one surface and one input. A file opens as a document, and what Kurt can do with it shows up when it applies: a verdict beside a theorem, a compile button when a TeX engine is installed, a check when the prover for that file is on the machine. Nothing is listed in advance.

![Writing: source, typeset preview, and what Kurt found about a theorem](docs/write.png)

## What it does

**Writing LaTeX.** The source is on the left and a typeset page on the right, re-rendered on every keystroke (a few milliseconds for a paper) with the document's own macros, theorem numbering, cross-references and citations. Double-click the page to jump to the source; move the cursor to see where you are on the page. Completion knows your labels, your bibliography and your macros. Unclosed environments, undefined references and missing citations are marked as you type, without compiling. With `latexmk`, Tectonic or a plain engine installed, one keystroke builds the real PDF beside the source, with errors on their lines and SyncTeX in both directions; the build goes to Kurt's data directory, so the folder stays clean.

**Reading.** PDFs open with selectable text and internal links that can be peeked at without leaving the page. Whether a paper is read from its PDF or from its LaTeX source, Kurt finds its definitions, theorems and proofs, which statement relies on which, and the concepts it uses. From a PDF, Kurt rebuilds sub- and superscripts from the position of each word, so `Adv^{prg}_G(D_1)` and `2^{-n}` survive extraction and a proof's bounds can be read and added up as from the source. Rest the pointer on a term such as "one-way function" to see what it is; select a passage to ask about it.

**Verifying.** Each theorem's claim is confronted with the knowledge base: a known result, one ruled out by a black-box separation, or one the knowledge base cannot decide. A statement about a named construction (Schnorr, ElGamal, Fujisaki-Okamoto, ...) is checked against what its known proof assumes and the model it lives in, so a claim that drops the random oracle or assumes less than the known proof is flagged. Every such verdict is a derivation re-checked by a small trusted kernel, and can be exported to Coq, Lean 4 or Isabelle/HOL and re-checked there with one click. A proof by a sequence of games is read out of the text into a small language (`.hop`); Kurt adds the bounds exactly and tells you whether they cover the bound the theorem claims.

![A proof by a sequence of games, with its bounds added up](docs/games.png)

**The atlas.** The knowledge base (about 300 concepts, 1,450 facts, 115 rules and 255 references on primitives, assumptions, constructions, security notions and complexity classes) is one map. Height carries meaning: what is higher yields what is lower. Click a concept for its card, shift-click a second to see what is known between the two, with the derivation drawn on the map. Assume something (`holds(lwe)`, `subset(np, p)`) and watch what follows, which classes collapse, and which of Impagliazzo's worlds remain. For a primitive, Kurt lists the questions it cannot decide: leads for research rather than theorems.

![The atlas, focused on public-key encryption](docs/atlas.png)

**Links to formal sources.** Select a sentence, an equation or a proof step in a PDF and link it to the lines of a Lean, Coq, EasyCrypt or other file that formalize it, with a status (formalized, partly, statement only, not formalized) and how closely the two match. Linked passages are underlined on the page; a click shows the formal source beside the text, and a counter says how much of the paper is covered. Links are kept next to the PDF in `paper.pdf.links.json`, and bundles in the formal-companion overlay format are read as well.

**Formal tools.** Files for EasyCrypt, CryptoVerif, ProVerif, Tamarin, Verifpal, Squirrel, Coq, Lean, Isabelle, F*, Z3 and cvc5 are checked by the installed tool, with findings on the lines they concern. Protocols written in Alice-and-Bob notation (`.anb`) are drawn as a message chart and compiled to ProVerif, Tamarin and Verifpal models with dishonest participants. Game-hopping proofs export an EasyCrypt skeleton and an SMT-LIB check of the bound.

**Literature.** The input also searches a corpus of papers, synced from [SNARK Express](https://news.snark.express) with its user-recorded relations (a paper breaks, fixes or supersedes another), and fetches papers by URL, ePrint number or arXiv identifier into the folder.

## Getting started

Kurt needs Rust 1.88 or later. `pdftotext` (poppler) gives the best text extraction from PDFs. The interface is prebuilt in `web/dist`; Node is only needed to change it.

```bash
cargo build --release
```

```bash
./target/release/kurt .
```

That opens the current folder; `kurt paper.tex` opens a file in its folder, and `kurt` alone opens Kurt's own desk folder, where "Open the example" puts a short paper with a true theorem, a false one and a proof by games. The command line covers the same ground:

```bash
./target/release/kurt analyze examples/desk/paper.tex
```

```bash
./target/release/kurt ask "Does iO plus one-way functions give public-key encryption?"
```

```bash
./target/release/kurt export "implies_bb(owf, prf)" --target lean
```

```bash
./target/release/kurt games examples/games/elgamal.hop --easycrypt
```

```bash
./target/release/kurt protocol examples/protocols/needham_schroeder.anb --out models
```

Kurt works on an ordinary folder and writes only the files you edit; builds, caches, the corpus and a trash for removed files live in `~/.local/share/kurt` (or `--data-dir`, `KURT_DATA`). Formal tools and TeX engines are found on the PATH or through `KURT_TOOL_<ID>`, e.g. `KURT_TOOL_COQ=/opt/coq/bin/coqc`. With `ANTHROPIC_API_KEY` set, a language model may propose queries for questions the patterns do not read; proposals are never trusted, only kernel-checked answers are shown as true.

The server binds to 127.0.0.1. Because its API runs local programs, it rejects requests without its own `X-Kurt` header, with a foreign `Origin`, or addressed to a non-loopback host name; `--allow-remote` is needed to serve on another address.

## Layout

| Part | Role |
|---|---|
| `kurt-kernel` | Terms, theories and the certificate checker (the trusted core) |
| `kurt-logic` | Kurt Logic: parser, forward chaining, provenance, why-not explanations |
| `kurt-kb` | The knowledge base (`kb/`), reasoning API, natural-language front end, lint |
| `kurt-tex` | LaTeX structure, plain text, BibTeX, compilation, log diagnostics, SyncTeX |
| `kurt-paper` | Papers from PDF or LaTeX: statements, claims, critique, sequences of games |
| `kurt-games` | Game-hopping proofs: exact bounds, negligibility, EasyCrypt and SMT-LIB export |
| `kurt-formal` | Tool registry and runner, certificate export, protocol compiler |
| `kurt-corpus` | Paper sources, search, concept classification |
| `kurt-server` | The workspace, the JSON API and the embedded interface |
| `web/` | The interface: TypeScript, CodeMirror, KaTeX, PDF.js, bundled with esbuild |

```bash
cargo test --workspace
```

```bash
cd web && npm ci && npm run check && npm test && npm run build
```

The tests compile the example paper and re-check exported certificates when TeX, Coq, Z3 or cvc5 are installed.

## 中文說明

Kurt 是一個幫助密碼學研究者閱讀、撰寫與驗證論文的工作台，後端用 Rust 寫成，介面在瀏覽器中執行。名字取自 Kurt Gödel。

整個介面只有一個畫面和一個輸入框，功能只在用得上的時候出現。開啟 LaTeX 檔時，左邊是原始碼，右邊是每次按鍵都會重新排版的頁面（含文件自己的巨集、定理編號、交叉引用與引文），裝有 TeX 引擎時才會出現編譯按鈕，編譯出的 PDF 可與原始碼雙向定位。開啟 PDF 時可以選字、預覽內部連結的目標，把游標停在「one-way function」這類術語上就會顯示它的定義。不論從 PDF 還是 LaTeX 讀入，Kurt 都會找出定義、定理與證明之間的依賴，並把每個定理的主張拿去對照知識庫：已知結果、被黑箱分離排除，或是知識庫無法判定。每個判定都附有一份由小型可信核心重新檢查過的推導，可以一鍵匯出到 Coq、Lean 4 或 Isabelle/HOL 再驗一次。以 game 序列寫成的證明會被讀成 `.hop` 檔，Kurt 會精確加總各步的界，並告訴你是否被定理宣稱的界涵蓋。

圖譜把整個知識庫畫成一張圖，高度有意義：上方的對象可以推出下方的對象。點一個概念看它的卡片，按住 Shift 再點另一個，就會顯示兩者之間已知的關係與推導路徑。加入假設（例如 `holds(lwe)`、`subset(np, p)`）後，可以看到哪些東西隨之成立、哪些複雜性類崩塌、Impagliazzo 的哪些世界還留著；對於原語，Kurt 也會列出知識庫無法判定的問題，作為研究線索。EasyCrypt、ProVerif、Tamarin、Coq、Lean、Isabelle、Z3 等工具的檔案會交給本機已安裝的工具檢查，結果標在對應的行上；Alice-Bob 協議描述會畫成訊息圖並編譯成 ProVerif、Tamarin 與 Verifpal 模型。

執行 `cargo build --release` 後，用 `./target/release/kurt .` 開啟目前的資料夾即可。Kurt 只會寫入你編輯的檔案，編譯產物、快取與回收桶都放在自己的資料目錄。

## License

MIT. The bundled interface in `web/dist` includes PDF.js (Apache 2.0), KaTeX and CodeMirror (MIT), and the Inter, Newsreader and JetBrains Mono fonts (SIL Open Font License).
