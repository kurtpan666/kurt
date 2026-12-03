# Kurt

Kurt is a Mac app for reading, writing and verifying cryptography papers: a native application in SwiftUI and AppKit over an engine written in Rust. It is named after Kurt Gödel, in the way Claude is named after Claude Shannon.

Download it from [kurt.expert](https://kurt.expert): a disk image for Macs with Apple silicon, macOS 14 or later.

A window is a folder. Its files are in the sidebar, the open document in the middle, and what Kurt has to say about what you chose in the inspector on the right. One input (⌘K) finds a file, fetches a paper, looks up a concept or asks a question. What Kurt can do with a file shows up when it applies: a verdict beside a theorem, a compile button when a TeX engine is installed, a check when the prover for that file is on the Mac.

![Writing: source, typeset preview, and what Kurt found about a theorem](docs/write.jpg)

## What it does

**Writing LaTeX.** The source is on the left and a typeset page on the right, re-rendered on every keystroke (a few milliseconds for a paper) with the document's own macros, theorem numbering, cross-references and citations. Double-click the page to jump to the source; move the cursor to see where you are on the page. Completion knows your labels, your bibliography and your macros. Unclosed environments, undefined references and missing citations are marked as you type, without compiling. With `latexmk`, Tectonic or a plain engine installed, ⌘↵ builds the real PDF beside the source, with errors on their lines and SyncTeX in both directions (⌘-click the PDF to go to the source); the build goes to Kurt's data directory, so the folder stays clean.

**Reading.** PDFs open in PDFKit, with a verdict in the margin beside each statement and the paper's sections and statements in the sidebar. Whether a paper is read from its PDF or from its LaTeX source, Kurt finds its definitions, theorems and proofs, which statement relies on which, and the concepts it uses. From a PDF, Kurt rebuilds sub- and superscripts from the position of each word, so `Adv^{prg}_G(D_1)` and `2^{-n}` survive extraction and a proof's bounds can be read and added up as from the source. Rest the pointer on a term such as "one-way function" to see what it is; select a passage to ask about it (Ask Kurt, in the toolbar or the context menu).

**Verifying.** Each theorem's claim is confronted with the knowledge base: a known result, one ruled out by a black-box separation, or one the knowledge base cannot decide. A statement about a named construction (Schnorr, ElGamal, Fujisaki-Okamoto, ...) is checked against what its known proof assumes and the model it lives in, so a claim that drops the random oracle or assumes less than the known proof is flagged. Every such verdict is a derivation re-checked by a small trusted kernel, and can be exported to Coq, Lean 4 or Isabelle/HOL and re-checked there with one click. A proof by a sequence of games is read out of the text into a small language (`.hop`); Kurt adds the bounds exactly and tells you whether they cover the bound the theorem claims.

![A proof by a sequence of games, with its bounds added up](docs/games.jpg)

**The atlas.** The knowledge base (about 300 concepts, 1,450 facts, 115 rules and 255 references on primitives, assumptions, constructions, security notions and complexity classes) is one map. Height carries meaning: what is higher yields what is lower. Click a concept for its card, shift-click a second to see what is known between the two, with the derivation drawn on the map. Assume something (`holds(lwe)`, `subset(np, p)`) and watch what follows, which classes collapse, and which of Impagliazzo's worlds remain. For a primitive, Kurt lists the questions it cannot decide: leads for research rather than theorems.

![The atlas, focused on public-key encryption](docs/atlas.jpg)

**Links to formal sources.** Select a sentence, an equation or a proof step in a PDF and link it to the lines of a Lean, Coq, EasyCrypt or other file that formalize it, with a status (formalized, partly, statement only, not formalized) and how closely the two match. Linked passages are underlined on the page; a click shows the formal source beside the text, and a counter says how much of the paper is covered. Links are kept next to the PDF in `paper.pdf.links.json`, and bundles in the formal-companion overlay format are read as well.

**Formal tools.** Files for EasyCrypt, CryptoVerif, ProVerif, Tamarin, Verifpal, Squirrel, Coq, Lean, Isabelle, F*, Z3 and cvc5 are checked by the installed tool, with findings on the lines they concern. Protocols written in Alice-and-Bob notation (`.anb`) are drawn as a message chart and compiled to ProVerif, Tamarin and Verifpal models with dishonest participants. Game-hopping proofs export an EasyCrypt skeleton and an SMT-LIB check of the bound.

**Literature.** The input also searches a corpus of papers, synced from [SNARK Express](https://news.snark.express) with its user-recorded relations (a paper breaks, fixes or supersedes another), and fetches papers by URL, ePrint number or arXiv identifier into the folder.

## Getting started

Download Kurt.dmg from [kurt.expert](https://kurt.expert), drag Kurt to Applications, and open a folder of papers (File › Open, ⌘O). Without a folder, Kurt opens its own desk, where "Open the example" puts a short paper with a true theorem, a false one and a proof by games.

Kurt finds the tools it can use on the PATH of your login shell and in the usual places of Homebrew, MacTeX and elan. `pdftotext` (poppler) gives the best text extraction from PDFs:

```bash
brew install poppler z3
```

### Building it

Kurt for macOS needs Xcode 16 or later, Rust 1.88 or later with the `aarch64-apple-darwin` target, and Node 22 for the typeset preview. One script builds the engine, the preview and the application, and makes the disk image:

```bash
macos/scripts/build-app.sh
```

That leaves `macos/build/Kurt.app` and `macos/build/Kurt-<version>.dmg`. With `KURT_SIGN_IDENTITY` (a Developer ID Application identity) and `KURT_NOTARY_PROFILE` (a `notarytool` keychain profile) set, the application is signed with the hardened runtime and the disk image notarized; otherwise it is signed ad hoc.

The same engine has a command line, on any platform with Rust:

```bash
cargo build --release
```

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

Kurt works on an ordinary folder and writes only the files you edit; builds, caches, the corpus and a trash for removed files live in `~/Library/Application Support/kurt` on a Mac (`~/.local/share/kurt` elsewhere, or `--data-dir`, `KURT_DATA`), shared by the application and the command line. Formal tools and TeX engines are found on the PATH or through `KURT_TOOL_<ID>`, e.g. `KURT_TOOL_COQ=/opt/coq/bin/coqc`. With `ANTHROPIC_API_KEY` set, a language model may propose queries for questions the patterns do not read; proposals are never trusted, only kernel-checked answers are shown as true.

The application calls the engine in process, through a small C interface: there is no server and no open port.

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
| `kurt-engine` | The workspace and the API over all of the above, answered in process |
| `kurt-ffi` | The C interface to the engine (`include/kurt.h`), built as the static library the app links |
| `kurt-cli` | The `kurt` command |
| `macos/` | Kurt for macOS: SwiftUI and AppKit, PDFKit, a Swift package (`KurtKit` wraps the engine) |
| `preview/` | The typeset pane of LaTeX sources: the renderer and KaTeX, bundled with esbuild |
| `site/` | kurt.expert |

```bash
cargo test --workspace
```

```bash
cd preview && npm ci && npm run check && npm test && npm run build
```

```bash
cd macos && swift test
```

The tests compile the example paper and re-check exported certificates when TeX, Coq, Z3 or cvc5 are installed.

## 中文說明

Kurt 是一個幫助密碼學研究者閱讀、撰寫與驗證論文的 Mac 原生應用程式，介面用 SwiftUI 與 AppKit 寫成，底下的引擎用 Rust 寫成。名字取自 Kurt Gödel。可以在 [kurt.expert](https://kurt.expert) 下載 Kurt.dmg，需要 Apple 晶片與 macOS 14 以上。

一個視窗就是一個資料夾：左邊是檔案與目前文件的大綱，中間是文件，右邊的檢視器顯示 Kurt 對你所選內容的看法；按 ⌘K 可以找檔案、抓論文、查概念或直接提問。功能只在用得上的時候出現。開啟 LaTeX 檔時，左邊是原始碼，右邊是每次按鍵都會重新排版的頁面（含文件自己的巨集、定理編號、交叉引用與引文），裝有 TeX 引擎時才會出現編譯按鈕，編譯出的 PDF 可與原始碼雙向定位。開啟 PDF 時可以選字、預覽內部連結的目標，把游標停在「one-way function」這類術語上就會顯示它的定義。不論從 PDF 還是 LaTeX 讀入，Kurt 都會找出定義、定理與證明之間的依賴，並把每個定理的主張拿去對照知識庫：已知結果、被黑箱分離排除，或是知識庫無法判定。每個判定都附有一份由小型可信核心重新檢查過的推導，可以一鍵匯出到 Coq、Lean 4 或 Isabelle/HOL 再驗一次。以 game 序列寫成的證明會被讀成 `.hop` 檔，Kurt 會精確加總各步的界，並告訴你是否被定理宣稱的界涵蓋。

圖譜把整個知識庫畫成一張圖，高度有意義：上方的對象可以推出下方的對象。點一個概念看它的卡片，按住 Shift 再點另一個，就會顯示兩者之間已知的關係與推導路徑。加入假設（例如 `holds(lwe)`、`subset(np, p)`）後，可以看到哪些東西隨之成立、哪些複雜性類崩塌、Impagliazzo 的哪些世界還留著；對於原語，Kurt 也會列出知識庫無法判定的問題，作為研究線索。EasyCrypt、ProVerif、Tamarin、Coq、Lean、Isabelle、Z3 等工具的檔案會交給本機已安裝的工具檢查，結果標在對應的行上；Alice-Bob 協議描述會畫成訊息圖並編譯成 ProVerif、Tamarin 與 Verifpal 模型。

下載後把 Kurt 拖進「應用程式」，用「檔案 › 打開」選一個放論文的資料夾即可。要自己建置，執行 `macos/scripts/build-app.sh`。Kurt 只會寫入你編輯的檔案，編譯產物、快取與回收桶都放在自己的資料目錄。

## License

MIT. The typeset preview includes KaTeX (MIT) and its fonts (SIL Open Font License); the homepage uses the Inter, Newsreader and JetBrains Mono fonts (SIL Open Font License).
