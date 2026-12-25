# Kurt

Kurt is a Mac app for reading, writing and verifying cryptography papers: a native application in SwiftUI and AppKit over an engine written in Rust. It is named after Kurt Gödel, in the way Claude is named after Claude Shannon.

Download it from [kurt.expert](https://kurt.expert): a disk image for Macs with Apple silicon, macOS 14 or later.

A window is a folder. Its files are in the sidebar, the open document in the middle, and what Kurt has to say about what you chose in the inspector on the right. One input (⌘K) finds a file, a paper or a concept, and answers questions. What Kurt can do with a file shows up when it applies: a verdict beside a theorem, a compile button when a TeX engine is installed, a check when the prover for that file is on the Mac.

![Writing: source, typeset preview, and the paper at a glance](docs/write.jpg)

## What it does

**Papers.** ⌘L opens the library: the papers of [SNARK Express](https://news.snark.express), read through its public API with their abstracts, tags, votes, comments and the relations its readers recorded (a paper breaks, repairs or supersedes another), together with the publications of Kurt's knowledge base. Search by words, author, number or link, and narrow by tag, venue, year or topic. A paper's page has the abstract, the discussion, related papers and what the knowledge base knows about its subject; one click brings the PDF into the folder. ⇧⌘K cites a paper in the LaTeX source under the cursor and puts its entry into the bibliography. A paper that was reported broken is marked as such wherever it turns up: in the library, when you open its PDF, and where another paper leans on it.

Kurt asks the site for new papers when it opens, at most every six hours, and for the comments on a paper when you open its page; Settings can switch this off. It sends nothing about you or your files and never writes to the site. Papers elsewhere are fetched by address, ePrint number or arXiv identifier. Some sites, ePrint among them, give a PDF to a person in a browser but not to a program: Kurt then shows the site in a window of its own, you get past its check, and Kurt files the PDF.

![The library: the papers of SNARK Express, what they are about and where they appeared](docs/papers.jpg)

**Reading.** PDFs open in PDFKit, with a verdict in the margin beside each statement and the paper's sections and statements in the sidebar. Whether a paper is read from its PDF or from its LaTeX source, Kurt finds its definitions, theorems and proofs, which statement relies on which, and the concepts it uses. It reads PDFs glyph by glyph and writes formulas back as text, with their sub- and superscripts, fractions and ranges of sums, so a proof's bounds can be read and added up as from the source. Rest the pointer on a term such as "one-way function" to see what it is; select a passage to ask about it.

Choose a theorem for a close reading of it. Kurt says how it is established (with a proof, a sketch, a citation, or nothing), what it rests on and how well each of those is established in turn, and what the paper takes from the literature. Its proof is laid out sentence by sentence with what each one does and uses, and where each hypothesis enters. What deserves a second look comes first: a hypothesis the proof never names, a step that is only called easy to see, a reduction that is built but never said to run in polynomial time, a stated bound that the steps do not add up to, a lemma that is itself only sketched. These notes show where to look; they are no judgement on whether the proof is right.

A document opens where you left it, also after a new start: a PDF on the line you were reading, a LaTeX source with its cursor and its typeset page. ⌘F searches it and ⌘G goes from one place found to the next: in a PDF, words are found though the end of a line, a hyphen or a ligature divides them, and with or without their accents. ⌘+ and ⌘− make PDFs, sources and typeset pages larger and smaller.

![Reading: a theorem that a black-box separation rules out, and what to look at closely](docs/read.jpg)

**Explaining, with Claude.** Kurt shows how a proof is built; why it works, a language model can tell. Give Kurt access to Claude and choose Document › Explain the main proof with Claude: it writes out what is proved, what one would try first and where that fails, the idea that gets past it, the steps, and notes for careful readers, for a student or a researcher and in a language of your choice. Before anything is sent, Kurt says what goes to Anthropic, on whose account, and what it costs. Claude then reads its own text a second time against the paper and corrects it. You get a LaTeX file in your folder that opens with the paper beside it, and every statement it names is a link to the place in the paper. The text says of itself that a model wrote it and nobody checked it; Kurt's verdicts never rest on it, and everything else in Kurt works without Claude.

**Writing LaTeX.** The source is on the left and a typeset page on the right, re-rendered on every keystroke (a few milliseconds for a paper) with the document's own macros, theorem numbering, cross-references, citations and references as they will be printed. Double-click the page to jump to the source; move the cursor to see where you are on the page. Completion knows your labels, your macros and your bibliography, also when that is as large as CryptoBib. Unclosed environments, undefined references and missing citations are marked as you type, without compiling. With `latexmk`, Tectonic or a plain engine installed, ⌘↵ builds the real PDF beside the source, with errors on their lines and SyncTeX in both directions (⌘-click the PDF to go to the source); the build goes to Kurt's data directory, so the folder stays clean.

What you type is saved as you go, in the encoding the file has. When another program changes the file meanwhile (another editor, `git pull`, a shared folder), its changes are merged with yours line by line, and Kurt asks only when both changed the same lines. So it can also stand beside the editor you are used to, as its typeset page.

**Verifying.** Each theorem's claim is confronted with the knowledge base: a known result, one ruled out by a black-box separation, or one the knowledge base cannot decide. A statement about a named construction (Schnorr, ElGamal, Fujisaki-Okamoto, ...) is checked against what its known proof assumes and the model it lives in, so a claim that drops the random oracle or assumes less than the known proof is flagged. Statements that deny something ("there is no black-box construction of key agreement from one-way functions", "ElGamal is not IND-CCA2 secure"), that turn an adversary against one thing into one against another, or that call a question open are read as well, and Kurt shows how it read each one, so that a misreading is seen at once. Every such verdict is a derivation re-checked by a small trusted kernel, and can be exported to Coq, Lean 4 or Isabelle/HOL and re-checked there with one click.

**Asking.** "Does OWF imply PKE?" is answered with *Not by a black-box construction*, "Is P = NP?" with *Not known*, what stands in the way of an answer, and what would settle it. Under an answer are its derivation, its publications, and the facts it cannot do without. Kurt reads questions about what follows, what is needed, what is separated, equivalent, contained, broken by quantum computers or post-quantum, and "What if P = NP?" with everything that would change. "What breaks if LWE is easy?" names the assumptions that fall with it and the schemes that lose their proof of security: Regev's, ML-KEM, ML-DSA. Above each answer is the question as Kurt understood it. The answers come from the knowledge base and not from a language model, and a question that Kurt cannot read is answered with papers from the library rather than with a guess. If you allow it, Claude puts such a question into Kurt's terms, and Kurt derives the answers as always.

**Proofs by games.** A proof by a sequence of games is read out of the text into a small language (`.hop`). Kurt adds the bounds exactly and tells you whether they cover the bound the theorem claims. With the work and the price of each assumption stated, it gives the level of security in bits, the term that decides it, and what would reach the target. It lists what is still left to prove by hand, and plants errors in the proof to show that the check notices them.

![A proof by a sequence of games, with its bounds added up](docs/games.jpg)

**The atlas.** The knowledge base (about 330 concepts, 1,750 facts, 150 rules and 300 references on primitives, assumptions, constructions, security notions and complexity classes) is one map. Height carries meaning: what is higher yields what is lower. Click a concept to see what it yields, follows from, rests on and is separated from, each with its publications; shift-click a second to see what is known between the two, with the derivation drawn on the map. Assume something ("P = NP", "LWE is easy") and watch what follows, which schemes lose their proof, which classes collapse, and which of Impagliazzo's worlds remain. For a primitive, Kurt lists the questions it cannot decide: leads for research rather than theorems. It also records what has been checked by machine and where, from ElGamal in EasyCrypt to the Cook-Levin theorem in ACL2, Coq, Isabelle and Lean and the NP-hardness of exact CVP in Isabelle, and says when a proof assistant checked that a reduction is correct but not that it runs in polynomial time.

![The atlas, focused on public-key encryption](docs/atlas.jpg)

**Concept IDs.** Every concept has an ID of six characters that is never changed and never given to another: one-way functions are `7VZBEH`, learning with errors is `895FM5`. Cite a concept by it in notes and papers, or link to it as `kurt://concept/7VZBEH`; such a link opens the concept's page in Kurt, from a document, a PDF or another program. The last character is a check on the others, so a mistyped ID is refused rather than taken for another concept: every slip of one character and every swap of two neighbouring ones is caught, and the few IDs whose swaps the check could not see are never given. An ID reads the same however it is written: in small letters, with a hyphen or a space in the middle, with O for 0 and I or L for 1. Names change and symbols are renamed, but the ID stays, and the symbol a concept went by still finds it. Kurt's own IDs begin with a digit from 1 to 9; those that begin with 0 are for concepts of your own (`kurt kb mint` makes one), so the two never meet. The register `kb/ids.toml` lists every ID that was ever given and only grows. An ID no longer needed, because its concept was a duplicate, was merged into another or was found to be false, is retired with the reason and its successors, and wherever it is looked up Kurt says what became of it. Each concept also records where it is found in [Math 2.0](https://math2.tamnd.com), Wikidata and Wikipedia: the same concept, or an entry near it with a note on how the two differ. An entry of those systems can therefore be typed in its place: a Math 2.0 tag such as `RA37YDW2TY`, a Wikidata item such as `Q720931`, or an address on Wikipedia. The scheme follows Math 2.0, whose permanent tags carry a check character in the same way; what Kurt takes from it are the tags and links of its entries, which it gives under CC0.

**Links to formal sources.** Select a sentence, an equation or a proof step in a PDF and link it to the lines of a Lean, Coq, EasyCrypt or other file that formalize it, with a status (formalized, partly, statement only, not formalized) and how closely the two match. Linked passages are underlined on the page; a click shows the formal source beside the text, and a counter says how much of the paper is covered. Links are kept next to the PDF in `paper.pdf.links.json`, and bundles in the formal-companion overlay format are read as well.

**Formal tools.** Files for EasyCrypt, CryptoVerif, ProVerif, Tamarin, Verifpal, Squirrel, Coq, Lean, Isabelle, F*, Z3 and cvc5 are checked by the installed tool, with findings on the lines they concern. Protocols written in Alice-and-Bob notation (`.anb`) are drawn as a message chart and compiled to ProVerif, Tamarin and Verifpal models with dishonest participants. Game-hopping proofs export an EasyCrypt skeleton and an SMT-LIB check of the bound.

**Your own agent.** `kurt mcp` lends Kurt to an AI agent you already use, such as Claude Code or Claude Desktop, over the Model Context Protocol. The agent can then ask the knowledge base, check a theorem as a paper states it, look up a concept, read a paper on your computer and one of its statements closely, and search the library; it gets the answers the command line gives, with their derivations checked by the kernel and their sources. Every tool only reads. Kurt runs no model of its own for this and needs no key: the model and its account stay with your agent. Text that an agent reads out of papers, abstracts and comments was written by others, and could carry instructions; Kurt tells the agent to take such text as data.

## Getting started

Download Kurt.dmg from [kurt.expert](https://kurt.expert), drag Kurt to Applications, and open a folder of papers (File › Open, ⌘O). Without a folder, Kurt opens its own desk, where "Open the example" puts a short paper with a true theorem, a false one and a proof by games.

Nothing else is needed to read papers, to ask, or to see a paper typeset. TeX engines and provers are used when they are installed: Kurt finds them on the PATH of your login shell and in the usual places of Homebrew, MacTeX and elan.

### Building it

Kurt for macOS needs Xcode 16 or later, Rust 1.94.1 or later with the `aarch64-apple-darwin` target, and Node 22 for the typeset preview. One script builds the engine, the preview and the application, and makes the disk image:

```bash
macos/scripts/build-app.sh
```

That leaves `macos/build/Kurt.app` and `macos/build/Kurt-<version>.dmg`. With `KURT_SIGN_IDENTITY` (a Developer ID Application identity) and `KURT_NOTARY_PROFILE` (a `notarytool` keychain profile) set, the application is signed with the hardened runtime and the disk image notarized; otherwise it is signed ad hoc.

The same engine has a command line, on any platform with Rust:

```bash
cargo build --release
```

```bash
./target/release/kurt analyze examples/desk/paper.tex --read "Theorem 3.2"
```

```bash
./target/release/kurt ask --evidence "Does iO plus one-way functions give public-key encryption?"
```

```bash
./target/release/kurt ask -a "P = NP" "Do one-way functions exist?"
```

```bash
./target/release/kurt corpus sync
```

```bash
./target/release/kurt corpus search "folding schemes" --sort newest
```

```bash
./target/release/kurt kb concept 7VZBEH
```

```bash
./target/release/kurt export "implies_bb(owf, prf)" --target lean
```

```bash
./target/release/kurt games examples/desk/hiding.hop --easycrypt
```

```bash
./target/release/kurt protocol examples/protocols/needham_schroeder.anb --out models
```

```bash
./target/release/kurt explain examples/desk/paper.pdf --level undergraduate
```

To give Claude Code the tools of Kurt in every project (`claude mcp list` shows them, `claude mcp remove kurt` takes them away):

```bash
claude mcp add --scope user kurt -- "$PWD/target/release/kurt" mcp
```

Claude Desktop and other agents take the same program in their list of MCP servers, e.g. in `claude_desktop_config.json`: `"mcpServers": { "kurt": { "command": "/path/to/kurt", "args": ["mcp"] } }`. The tools are `kurt_ask`, `kurt_check_statement`, `kurt_get_concept`, `kurt_analyze_paper`, `kurt_read_statement`, `kurt_search_papers` and `kurt_get_paper`.

Kurt works on an ordinary folder and writes only the files you edit; builds, caches, the library of papers and a trash for removed files live in `~/Library/Application Support/kurt` on a Mac (`~/.local/share/kurt` elsewhere, or `--data-dir`, `KURT_DATA`), shared by the application and the command line. Formal tools and TeX engines are found on the PATH or through `KURT_TOOL_<ID>`, e.g. `KURT_TOOL_COQ=/opt/coq/bin/coqc`.

What Claude does for Kurt is paid by your own account at Anthropic. Sign in with Anthropic's command-line tool, or use an API key, which the application keeps in your keychain:

```bash
ant auth login   # or set ANTHROPIC_API_KEY, ant CLI: https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart
```

`kurt explain` says what it sends and what that costs, and asks before it does. The model that explains works only for accounts whose data Anthropic keeps for 30 days. With `ANTHROPIC_API_KEY` set, Claude also proposes queries for questions that the patterns do not read (Settings › Claude can switch this off, or on for a login). Its proposals are never trusted: what is shown as true has been derived and checked by the kernel.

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
| `kurt-oracle` | What Claude is asked for: explanations of proofs, and queries for questions that Kurt cannot read |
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

一個視窗就是一個資料夾：左邊是檔案與目前文件的大綱，中間是文件，右邊的檢視器顯示 Kurt 對你所選內容的看法；按 ⌘K 可以找檔案、找論文、查概念或直接提問。功能只在用得上的時候出現。

論文的來源是 [SNARK Express](https://news.snark.express)。按 ⌘L 打開論文庫，裡面有該站公開 API 提供的全部論文，連同摘要、標籤、票數、評論，以及讀者記錄下來的關係（某篇攻破、修復或取代另一篇），另外還有 Kurt 知識庫自己引用的文獻。可以用字詞、作者、編號或連結搜尋，也可以用標籤、會議、年份或主題縮小範圍。每篇論文的頁面有摘要、討論、相關論文，以及知識庫對其主題所知道的事；按一下就能把 PDF 收進資料夾，按 ⇧⌘K 則把它引用到游標所在的 LaTeX 原始碼，並把書目寫進參考文獻檔。被回報攻破的論文，無論出現在論文庫、打開它的 PDF，還是被別的論文倚賴，都會標示出來。Kurt 打開時會向該站詢問新論文，最多每六小時一次；打開論文頁面時才會讀取評論，兩者都可以在設定裡關掉。它不會送出任何關於你或你檔案的資料，也從不寫入該站。其他論文可以用網址、ePrint 編號或 arXiv 編號抓取。有些網站（例如 ePrint）只把 PDF 交給瀏覽器前的人而不交給程式，這時 Kurt 會用自己的視窗打開該網站，由你通過它的檢查，再由 Kurt 收下 PDF。

不論從 PDF 還是 LaTeX 讀入，Kurt 都會找出定義、定理與證明之間的依賴。它逐字讀取 PDF，並把公式連同上下標、分數與求和範圍還原成文字，因此證明裡的界可以像從原始碼那樣讀出來相加。選一個定理就能細讀：它是附有證明、只有概要、引自他處，還是什麼依據都沒有；它倚賴哪些結果，而那些結果本身站不站得住；證明逐句攤開，標明每一句在做什麼、用到什麼，以及各個假設在哪裡進場。最該留意的地方排在最前面，例如證明從未提到的假設、只說「顯然」的步驟、構造了歸約卻從未說它在多項式時間內跑完、各步加起來並不涵蓋的界。這些提示只告訴你該看哪裡，並不判斷證明對不對。每份文件都會在你離開的地方重新打開，重新啟動之後也一樣：PDF 停在你讀到的那一行，LaTeX 則連同游標與排版頁一起回到原處。按 ⌘F 可以在文件裡搜尋，⌘G 跳到下一個找到的地方：在 PDF 裡，詞語就算被換行、連字號或連字拆開也找得到，重音符號打不打都可以。按 ⌘+ 與 ⌘− 可以放大與縮小 PDF、原始碼和排版頁。

Kurt 能說明一個證明是怎麼搭起來的；它為什麼行得通，可以交給語言模型來講。讓 Kurt 能使用你的 Claude 帳號之後，從「Document」選單選「Explain the main proof with Claude」，Claude 就會把論文的主要證明寫成一篇講解：證明了什麼、一般人會先怎麼試又為什麼不行、突破的想法、各個步驟，以及給細心讀者的備註；可以選擇寫給大學生、研究生還是研究者看，也可以選擇語言。送出任何東西之前，Kurt 會先說明要送什麼給 Anthropic、由誰的帳號付費、大約多少錢。Claude 寫完會再對照論文重讀一遍並更正。成果是資料夾裡的一個 LaTeX 檔，打開時論文就在旁邊，文中提到的每個定理都能點回論文裡的位置。文件本身會寫明它出自模型、沒有人檢查過；Kurt 的判定從不以它為依據，沒有 Claude 時其餘功能也都照常運作。

撰寫 LaTeX 時，左邊是原始碼，右邊是每次按鍵都會重新排版的頁面，含文件自己的巨集、定理編號、交叉引用，以及和印刷時一樣的引文與參考文獻。裝有 TeX 引擎時才會出現編譯按鈕，編譯出的 PDF 可與原始碼雙向定位。

每個定理的主張都會拿去對照知識庫：已知結果、被黑箱分離排除，或是知識庫無法判定。每個判定都附有一份由小型可信核心重新檢查過的推導，可以一鍵匯出到 Coq、Lean 4 或 Isabelle/HOL 再驗一次。也可以直接用英文提問：「Does OWF imply PKE?」得到的是「黑箱構造做不到」，「Is P = NP?」得到的是「未知」，以及擋在前面的障礙和什麼事實能了結它；「What if P = NP?」則列出一切會隨之改變的東西。答案上方會寫出 Kurt 把問題讀成了什麼，下方有推導、出處，以及少了就不成立的事實。答案出自知識庫而不是語言模型；讀不懂的問題會換成論文庫裡的相關論文，而不是瞎猜。你若允許，Claude 會把這類問題改寫成 Kurt 看得懂的查詢，答案仍由 Kurt 自己推導並檢查。

`kurt mcp` 讓你已經在用的 AI 代理（例如 Claude Code 或 Claude Desktop）透過 Model Context Protocol 使用 Kurt：向知識庫提問、檢查一條照論文寫法寫成的定理、查概念、讀你電腦上的論文並細讀其中一條定理，以及搜尋論文庫。代理拿到的答案和命令列給的一樣，附有核心檢查過的推導與出處。所有工具都只讀不寫；Kurt 不為此執行任何模型，也不需要金鑰，模型和帳號都留在你的代理那邊。代理從論文、摘要和評論裡讀到的文字是別人寫的，可能夾帶指令，Kurt 會提醒代理把這些文字只當資料看待。在 Claude Code 裡加入它，只要執行 `claude mcp add --scope user kurt -- /path/to/kurt mcp`。

以 game 序列寫成的證明會被讀成 `.hop` 檔。Kurt 精確加總各步的界，告訴你是否被定理宣稱的界涵蓋；寫明各假設的工作量與代價之後，還會算出安全強度有多少位元、由哪一項決定、要怎麼調整才達得到目標。它會列出仍須親手證明的部分，並在證明裡故意埋進錯誤，確認檢查真的抓得出來。

圖譜把整個知識庫畫成一張圖，高度有意義：上方的對象可以推出下方的對象。點一個概念，就能看到它能推出什麼、由什麼推出、倚賴什麼、與什麼有分離結果，各附出處；按住 Shift 再點另一個，會顯示兩者之間已知的關係與推導路徑。加入假設（例如「P = NP」、「LWE is easy」）後，可以看到哪些東西隨之成立、哪些複雜性類崩塌、Impagliazzo 的哪些世界還留著；對於原語，Kurt 也會列出知識庫無法判定的問題，作為研究線索。知識庫也記下哪些結果已經在哪個證明助理裡被機器驗證過，從 EasyCrypt 裡的 ElGamal，到 ACL2、Coq、Isabelle 與 Lean 裡的 Cook-Levin 定理，以及 Isabelle 裡精確 CVP 的 NP 困難性，並註明哪些只驗證了歸約的正確性、沒有驗證它在多項式時間內跑完。EasyCrypt、ProVerif、Tamarin、Coq、Lean、Isabelle、Z3 等工具的檔案會交給本機已安裝的工具檢查，結果標在對應的行上；Alice-Bob 協議描述會畫成訊息圖並編譯成 ProVerif、Tamarin 與 Verifpal 模型。

每個概念都有一個六個字元的 ID，一經給出就不再更改，也不會轉給別的概念：單向函數是 `7VZBEH`，LWE 是 `895FM5`。在筆記與論文裡可以用它引用概念，也可以寫成 `kurt://concept/7VZBEH` 這樣的連結，不論從文件、PDF 還是別的程式點下去，都會在 Kurt 裡打開該概念的頁面。最後一個字元是前五個字元的檢查碼，所以打錯的 ID 會被拒絕，而不會被當成另一個概念：任何一個字元打錯、任何相鄰兩個字元對調都抓得到，少數對調後檢查碼分辨不出來的 ID 則根本不會發出。大小寫、中間的連字號或空格都不影響，O 當作 0，I 與 L 當作 1。名稱會變、符號會改名，ID 不變，舊符號也仍然找得到它。Kurt 自己的 ID 以 1 到 9 開頭，以 0 開頭的留給你自己的概念（`kurt kb mint` 會產生一個），兩者永遠不會撞在一起。登記簿 `kb/ids.toml` 列出所有發出過的 ID，只增不減；不再需要的 ID（概念重複、併入別的概念或被證明為假）會連同理由與後繼一起退役，之後無論在哪裡查到它，Kurt 都會說明它後來怎麼了。每個概念也記下它在 [Math 2.0](https://math2.tamnd.com)、Wikidata 與維基百科裡的對應條目：是同一個概念，或只是相近，並附註兩者差在哪裡；因此也可以直接輸入那些系統的條目來查，例如 Math 2.0 的標籤 `RA37YDW2TY`、Wikidata 的 `Q720931` 或維基百科的網址。這套做法借鑑自 Math 2.0 帶檢查碼的永久標籤；從它那裡取用的只有條目的標籤與連結，這些資料它以 CC0 釋出。

下載後把 Kurt 拖進「應用程式」，用「檔案 › 打開」選一個放論文的資料夾即可，讀論文、提問與即時排版都不需要另外安裝東西。要自己建置，執行 `macos/scripts/build-app.sh`。Kurt 只會寫入你編輯的檔案，編譯產物、快取、論文庫與回收桶都放在自己的資料目錄。

## License

MIT. The typeset preview includes KaTeX (MIT) and its fonts (SIL Open Font License); the homepage uses the Inter, Newsreader and JetBrains Mono fonts (SIL Open Font License).
