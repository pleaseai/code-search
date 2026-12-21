# Changelog

## [0.1.18](https://github.com/pleaseai/code-search/compare/v0.1.17...v0.1.18) (2026-12-21)


### Features

* **graph:** attribute C/C++ calls to their function and narrow Kotlin receivers ([#298](https://github.com/pleaseai/code-search/issues/298)) ([9c12fa7](https://github.com/pleaseai/code-search/commit/9c12fa78af9a0c8b6d33024d001b2231fe7e25b1)), closes [#294](https://github.com/pleaseai/code-search/issues/294)
* **graph:** bind C++ T x(args) locals, read C++ in .h headers, prefer definitions ([#300](https://github.com/pleaseai/code-search/issues/300)) ([b174530](https://github.com/pleaseai/code-search/commit/b174530ea8b87bb30537ad62112316a44cbba7fb)), closes [#297](https://github.com/pleaseai/code-search/issues/297)
* **graph:** narrow calls by qualifier before the bare name ([#291](https://github.com/pleaseai/code-search/issues/291)) ([a3d8646](https://github.com/pleaseai/code-search/commit/a3d86467baf89d070074859dcd1f671888cb605a)), closes [#275](https://github.com/pleaseai/code-search/issues/275)
* **graph:** narrow method calls by receiver type ([#292](https://github.com/pleaseai/code-search/issues/292)) ([308dffb](https://github.com/pleaseai/code-search/commit/308dffb4cd07820134045e6736853f952306ea3e)), closes [#275](https://github.com/pleaseai/code-search/issues/275)
* **graph:** show every call line in neighbors and impact ([#289](https://github.com/pleaseai/code-search/issues/289)) ([465f436](https://github.com/pleaseai/code-search/commit/465f4369217be0d60072cc8f3bab3846e141f41f)), closes [#275](https://github.com/pleaseai/code-search/issues/275)


### Bug Fixes

* **graph:** credit each Swift call to the member whose body holds it ([#304](https://github.com/pleaseai/code-search/issues/304)) ([48495df](https://github.com/pleaseai/code-search/commit/48495dfdbcc613cb32bdd6360ac5d1d0b4735d79)), closes [#293](https://github.com/pleaseai/code-search/issues/293)
* **graph:** link C++ calls to the overload with matching parameters ([#302](https://github.com/pleaseai/code-search/issues/302)) ([658ad33](https://github.com/pleaseai/code-search/commit/658ad335540700dadf73ce0ded7788e57652ef1d)), closes [#301](https://github.com/pleaseai/code-search/issues/301)


### Documentation

* **tracks:** mark call-resolution-20261217 completed ([#296](https://github.com/pleaseai/code-search/issues/296)) ([26d2334](https://github.com/pleaseai/code-search/commit/26d2334f09b270a335f5684c16838b521de2d23d))

## [0.1.17](https://github.com/pleaseai/code-search/compare/v0.1.16...v0.1.17) (2026-12-17)


### Features

* **graph:** add def, neighbors and impact graph query tools ([#268](https://github.com/pleaseai/code-search/issues/268)) ([ce6aeee](https://github.com/pleaseai/code-search/commit/ce6aeee78eaacf4587c9343caea526d64ff3bb61))
* **graph:** record call-graph edges and report each result's covering test ([#267](https://github.com/pleaseai/code-search/issues/267)) ([89d76bb](https://github.com/pleaseai/code-search/commit/89d76bbd226466fedfa12662123c589fcac6d890)), closes [#132](https://github.com/pleaseai/code-search/issues/132)
* **ranking:** detect symbol definitions from the parse tree ([#265](https://github.com/pleaseai/code-search/issues/265)) ([6bd7f2f](https://github.com/pleaseai/code-search/commit/6bd7f2fb52ac9857f54a5fa45f230e5e5b2fff22))
* **sdk:** expose definitions, neighbors and impact in @pleaseai/csp-sdk ([#288](https://github.com/pleaseai/code-search/issues/288)) ([c170a8e](https://github.com/pleaseai/code-search/commit/c170a8e49ed3cf6c676b07a3689e13992cb14e2c))
* **search:** report opt-in ranking signals on search and find_related ([#269](https://github.com/pleaseai/code-search/issues/269)) ([5c209e1](https://github.com/pleaseai/code-search/commit/5c209e1c390d9e0b2785c21bcd2f4adf166ceffa))


### Bug Fixes

* **graph:** validate impact options before loading or building the index ([#287](https://github.com/pleaseai/code-search/issues/287)) ([c13e534](https://github.com/pleaseai/code-search/commit/c13e534332f21355fc110248f6f2aa96ea313574))
* **ranking:** treat Rust tests.rs and *_tests.rs files as test files ([#286](https://github.com/pleaseai/code-search/issues/286)) ([c6a6b75](https://github.com/pleaseai/code-search/commit/c6a6b75e715989edd9da202a0dd11d013bc5ca97)), closes [#278](https://github.com/pleaseai/code-search/issues/278)


### Documentation

* **architecture:** rewrite ARCHITECTURE.md for the Rust workspace ([#282](https://github.com/pleaseai/code-search/issues/282)) ([18e071b](https://github.com/pleaseai/code-search/commit/18e071b560c7a7cf976021a1d20b77a9da8aa893))
* **claude-md:** list --signals, --max-snippet-lines and the MCP signals option ([#281](https://github.com/pleaseai/code-search/issues/281)) ([f1c7528](https://github.com/pleaseai/code-search/commit/f1c7528afd4d181579588c560904707ebf8c1779))
* list csp clear in CLAUDE.md and all five MCP tools in mcp_server.rs ([#285](https://github.com/pleaseai/code-search/issues/285)) ([e3e520d](https://github.com/pleaseai/code-search/commit/e3e520ddcf1d3f06521cc7b7e4c1ec4394b615d7))

## [0.1.16](https://github.com/pleaseai/code-search/compare/v0.1.15...v0.1.16) (2026-12-11)


### Features

* **index:** CspIndex::merge for multi-repo search (library) ([#196](https://github.com/pleaseai/code-search/issues/196)) ([a9c2361](https://github.com/pleaseai/code-search/commit/a9c2361e036cf0eebd3b364f9eb52ffe47bc92cf))
* **index:** reuse unchanged files in csp index -o and the SDK fromPath ([#195](https://github.com/pleaseai/code-search/issues/195)) ([9efbb3a](https://github.com/pleaseai/code-search/commit/9efbb3a690e273a5b1f6bd501ce45ac64958870b))
* multi-repo search in the CLI and MCP ([#203](https://github.com/pleaseai/code-search/issues/203)) ([05c141b](https://github.com/pleaseai/code-search/commit/05c141bf088e49984e0cbed8ee7de5e5a079ece3))
* **projections:** add ranking-pipeline and agent-surface projections with CI step ([#261](https://github.com/pleaseai/code-search/issues/261)) ([76c94fa](https://github.com/pleaseai/code-search/commit/76c94fabe55c3cd80a838d87bd3e87ace4943f4a))
* SDK merge binding and small fixes ([#210](https://github.com/pleaseai/code-search/issues/210), [#212](https://github.com/pleaseai/code-search/issues/212), [#202](https://github.com/pleaseai/code-search/issues/202)) ([#213](https://github.com/pleaseai/code-search/issues/213)) ([36046ad](https://github.com/pleaseai/code-search/commit/36046ad317fccb3430071f6768e5597885045b03))
* token-file rotation and small fixes ([#206](https://github.com/pleaseai/code-search/issues/206), [#97](https://github.com/pleaseai/code-search/issues/97), [#154](https://github.com/pleaseai/code-search/issues/154), [#168](https://github.com/pleaseai/code-search/issues/168)) ([#208](https://github.com/pleaseai/code-search/issues/208)) ([1beffa2](https://github.com/pleaseai/code-search/commit/1beffa23645960cb37a0265baa9ae1ccf063696a))


### Bug Fixes

* **cache:** resolve symlinks and canonicalize git URLs in source keys ([#204](https://github.com/pleaseai/code-search/issues/204), [#205](https://github.com/pleaseai/code-search/issues/205)) ([#207](https://github.com/pleaseai/code-search/issues/207)) ([eab0294](https://github.com/pleaseai/code-search/commit/eab0294972f20d549c53cbf891fbc8fb24b08d07))
* **cache:** sweep stale-key cache entries and persist per-file sizes ([#209](https://github.com/pleaseai/code-search/issues/209), [#93](https://github.com/pleaseai/code-search/issues/93)) ([#214](https://github.com/pleaseai/code-search/issues/214)) ([e80b33e](https://github.com/pleaseai/code-search/commit/e80b33ebf0dc795e4bf8a83d968f6013f8d2fd80))
* **ci:** pass npm an explicit ./ local path in npm-publish-resumable.sh ([#193](https://github.com/pleaseai/code-search/issues/193)) ([d85ba45](https://github.com/pleaseai/code-search/commit/d85ba45494421496bac321407ff934985aeca5c5))
* **stats:** count savings chars like upstream (code points for snippets, bytes for files) ([#243](https://github.com/pleaseai/code-search/issues/243)) ([#256](https://github.com/pleaseai/code-search/issues/256)) ([62fad5f](https://github.com/pleaseai/code-search/commit/62fad5f315e6cc99465e6e7a0670765fa8e764ee))


### Documentation

* **adr:** accept ADR-0003, supersede ADR-0001, and add ADR-0008 for the napi SDK ([#231](https://github.com/pleaseai/code-search/issues/231)) ([#244](https://github.com/pleaseai/code-search/issues/244)) ([28e2884](https://github.com/pleaseai/code-search/commit/28e2884d86c040cae1316d788054cb5d41054eeb))
* drop remaining TS-era remarks from CLAUDE.md, semble.md and Cargo.toml ([#238](https://github.com/pleaseai/code-search/issues/238), [#239](https://github.com/pleaseai/code-search/issues/239), [#240](https://github.com/pleaseai/code-search/issues/240)) ([#241](https://github.com/pleaseai/code-search/issues/241)) ([62ed35b](https://github.com/pleaseai/code-search/commit/62ed35b7fd74a58740fcda642d4e514321afc24f))
* drop stale "future SDK" and phase-plan comments ([#234](https://github.com/pleaseai/code-search/issues/234), [#235](https://github.com/pleaseai/code-search/issues/235)) ([#237](https://github.com/pleaseai/code-search/issues/237)) ([afcba10](https://github.com/pleaseai/code-search/commit/afcba10c0d074dd6c6bc58867b54a1fc519077db))
* fix csp-node npm links and cocoindex storage cell; document csp's line splitting ([#257](https://github.com/pleaseai/code-search/issues/257), [#258](https://github.com/pleaseai/code-search/issues/258), [#259](https://github.com/pleaseai/code-search/issues/259)) ([#262](https://github.com/pleaseai/code-search/issues/262)) ([d72aa3c](https://github.com/pleaseai/code-search/commit/d72aa3cf74b86a69e1bb999dd90f92694369ef00))
* fix stale CLAUDE.md, Cargo.toml and docs/package.json text ([#229](https://github.com/pleaseai/code-search/issues/229), [#230](https://github.com/pleaseai/code-search/issues/230), [#232](https://github.com/pleaseai/code-search/issues/232)) ([#233](https://github.com/pleaseai/code-search/issues/233)) ([3f6cffd](https://github.com/pleaseai/code-search/commit/3f6cffd7b81eebbf12e361c42ca30d31f33f6014))
* **references:** record the bare-\r chunk line-number limitation ([#263](https://github.com/pleaseai/code-search/issues/263)) ([#264](https://github.com/pleaseai/code-search/issues/264)) ([83fc91c](https://github.com/pleaseai/code-search/commit/83fc91c8f5db75ff97ac167e97a7a2587f4ef072))
* refresh model2vec.md, resolve TD-002 and fix stale doc references ([#246](https://github.com/pleaseai/code-search/issues/246), [#247](https://github.com/pleaseai/code-search/issues/247), [#248](https://github.com/pleaseai/code-search/issues/248), [#249](https://github.com/pleaseai/code-search/issues/249), [#250](https://github.com/pleaseai/code-search/issues/250), [#251](https://github.com/pleaseai/code-search/issues/251), [#252](https://github.com/pleaseai/code-search/issues/252), [#254](https://github.com/pleaseai/code-search/issues/254)) ([#255](https://github.com/pleaseai/code-search/issues/255)) ([260afc7](https://github.com/pleaseai/code-search/commit/260afc70911cb4a862c22d0b8d2e09785b3d8baf))
* rewrite tech-stack.md and fix workflow.md for the Rust port ([#227](https://github.com/pleaseai/code-search/issues/227)) ([#228](https://github.com/pleaseai/code-search/issues/228)) ([8211889](https://github.com/pleaseai/code-search/commit/82118898d4693d10ff3f76e8ff69a8102a034d67))

## [0.1.15](https://github.com/pleaseai/code-search/compare/v0.1.14...v0.1.15) (2026-12-09)


### Bug Fixes

* **index:** rebuild cached chunks when the chunker or grammar availability changes ([#188](https://github.com/pleaseai/code-search/issues/188)) ([2fe9c19](https://github.com/pleaseai/code-search/commit/2fe9c1937857d602fbc10fb63de5dd04429f8307))

## [0.1.14](https://github.com/pleaseai/code-search/compare/v0.1.13...v0.1.14) (2026-12-08)


### Bug Fixes

* **ci:** publish a working SDK wrapper (no double platform publish, ship index.js) ([#185](https://github.com/pleaseai/code-search/issues/185)) ([3689b8d](https://github.com/pleaseai/code-search/commit/3689b8d9a6eaf56e8a566f4fbab2b4501bae9afe)), closes [#184](https://github.com/pleaseai/code-search/issues/184)

## [0.1.13](https://github.com/pleaseai/code-search/compare/v0.1.12...v0.1.13) (2026-12-08)


### Features

* **init:** user-level csp init --skill targets and an opt-in instructions pointer ([#173](https://github.com/pleaseai/code-search/issues/173)) ([8a8c86a](https://github.com/pleaseai/code-search/commit/8a8c86ad7ed14bad6dffc8ab89213933e2f4d682))


### Bug Fixes

* **index:** rebuild or reject indexes built with a different model kind ([#170](https://github.com/pleaseai/code-search/issues/170)) ([1a0923a](https://github.com/pleaseai/code-search/commit/1a0923a928a9de2d09357f9cd87d2e9478b55039)), closes [#166](https://github.com/pleaseai/code-search/issues/166)
* **mcp:** report csp in serverInfo and keep MCP tests out of ~/.csp ([#174](https://github.com/pleaseai/code-search/issues/174)) ([248d971](https://github.com/pleaseai/code-search/commit/248d97144c8f86b1c73c4821dc83d5ff421bb27a))
* **release:** compile tree-sitter grammars into the musl binary ([#175](https://github.com/pleaseai/code-search/issues/175)) ([4458184](https://github.com/pleaseai/code-search/commit/4458184b587ecc6db29117cf47f219abe9c2e682)), closes [#83](https://github.com/pleaseai/code-search/issues/83)


### Documentation

* say grammars are downloaded on first use, not built in ([#179](https://github.com/pleaseai/code-search/issues/179)) ([009c3b6](https://github.com/pleaseai/code-search/commit/009c3b61ec1d7df82b0f651daaee48cba4441fcd))

## [0.1.12](https://github.com/pleaseai/code-search/compare/v0.1.11...v0.1.12) (2026-12-07)


### Features

* **bench:** retrieval-quality benchmark (NDCG@10) as the ranking gate ([#151](https://github.com/pleaseai/code-search/issues/151)) ([7134876](https://github.com/pleaseai/code-search/commit/7134876230f2f6c15ffeb8ffb29398c661fe3ca3))
* **cli:** add file-types command listing indexed extensions per content type ([#161](https://github.com/pleaseai/code-search/issues/161)) ([0003105](https://github.com/pleaseai/code-search/commit/0003105df6785e54dd3fdfda033f64507748cafa)), closes [#145](https://github.com/pleaseai/code-search/issues/145)
* **dense:** default to blink-code-16M-int8 and upgrade model2vec-rs to 0.6 ([#147](https://github.com/pleaseai/code-search/issues/147)) ([1af647e](https://github.com/pleaseai/code-search/commit/1af647ebeba6608d131cd301ca271db9b345692d))
* **file-walker:** honor .git/info/exclude, including linked worktrees ([#150](https://github.com/pleaseai/code-search/issues/150)) ([e4147c8](https://github.com/pleaseai/code-search/commit/e4147c889510b1a8a9d014070f78ad12711cec30))
* **init:** install the csp-search skill with csp init --skill ([#162](https://github.com/pleaseai/code-search/issues/162)) ([04e437f](https://github.com/pleaseai/code-search/commit/04e437f1d76412fefdcd8c2a3dab7166adde9891))
* **mcp:** add opt-in streamable HTTP transport ([#152](https://github.com/pleaseai/code-search/issues/152)) ([2ba750d](https://github.com/pleaseai/code-search/commit/2ba750d3887890a6a09939247739a9eec8622b26))
* **sparse:** replace BM25 with the Shimmer learned sparse retriever ([#158](https://github.com/pleaseai/code-search/issues/158)) ([85b171a](https://github.com/pleaseai/code-search/commit/85b171a58905ee029a38af128440958f7d5a86b5))


### Bug Fixes

* **indexing:** retry failed model loads after a bounded interval ([#167](https://github.com/pleaseai/code-search/issues/167)) ([326b1eb](https://github.com/pleaseai/code-search/commit/326b1eb19cc9d2e7abeef68186d696ef1d956894))
* **index:** validate chunk and sparse doc order alignment on load ([#165](https://github.com/pleaseai/code-search/issues/165)) ([bfca721](https://github.com/pleaseai/code-search/commit/bfca721fefd0ae4e33aa225c69d17ec05f5e9a24)), closes [#160](https://github.com/pleaseai/code-search/issues/160)

## [0.1.11](https://github.com/pleaseai/code-search/compare/v0.1.10...v0.1.11) (2026-10-28)


### Bug Fixes

* **index:** restrict find_related to the seed chunk's language ([#123](https://github.com/pleaseai/code-search/issues/123)) ([35e8bf1](https://github.com/pleaseai/code-search/commit/35e8bf17e1c16ac660daad1d95d361587db1f7fe))
* **init:** align agent templates with csp output and auto-cache ([#122](https://github.com/pleaseai/code-search/issues/122)) ([dfa7193](https://github.com/pleaseai/code-search/commit/dfa7193177a01bdebe063fc7bd9386539acbf4a0))
* **mcp:** exit promptly on stdin EOF while a tool call is in flight ([#125](https://github.com/pleaseai/code-search/issues/125)) ([339349b](https://github.com/pleaseai/code-search/commit/339349bb2ec4a04d2f1b4059a4e3893cea601ec0))


### Performance Improvements

* **index:** parallelize per-file read, hash, chunk, and tokenize ([#115](https://github.com/pleaseai/code-search/issues/115)) ([#126](https://github.com/pleaseai/code-search/issues/126)) ([a086036](https://github.com/pleaseai/code-search/commit/a086036aef1a676a058a46eac7cf1bfde2c5e264))


### Documentation

* add Cloudflare Nimbus documentation site ([#106](https://github.com/pleaseai/code-search/issues/106)) ([e3f5d8c](https://github.com/pleaseai/code-search/commit/e3f5d8c55e63b65f3f723210482a19c50790f74b))

## [0.1.10](https://github.com/pleaseai/code-search/compare/v0.1.9...v0.1.10) (2026-09-04)


### Features

* **cli:** add `csp clear orphans` to remove cached indexes whose source is gone ([#102](https://github.com/pleaseai/code-search/issues/102)) ([f9b5440](https://github.com/pleaseai/code-search/commit/f9b5440939b35b624253b7ea244b41bdddeda48c))
* **index:** incremental reindexing — reuse unchanged files' chunks, vectors, and BM25 postings ([#91](https://github.com/pleaseai/code-search/issues/91)) ([b2de30d](https://github.com/pleaseai/code-search/commit/b2de30df5875eff9476ac2eccbae1dd4103f0982)), closes [#84](https://github.com/pleaseai/code-search/issues/84)
* **index:** make the 1 MB max file size configurable via CSP_MAX_FILE_BYTES ([#101](https://github.com/pleaseai/code-search/issues/101)) ([72b05ed](https://github.com/pleaseai/code-search/commit/72b05ed4cb6c161cc564943559f72726be6ff7cf))
* **mcp:** add per-call `content` parameter to search/find_related (semble[#247](https://github.com/pleaseai/code-search/issues/247)) ([#99](https://github.com/pleaseai/code-search/issues/99)) ([ee45529](https://github.com/pleaseai/code-search/commit/ee45529cceec995c5f81fd365f8f368074d118af))
* **mcp:** revalidate cached local-path indexes on query ([#78](https://github.com/pleaseai/code-search/issues/78)) ([74911c9](https://github.com/pleaseai/code-search/commit/74911c93f5a3520cbaad73ae17c84e9c7718b966))
* **search:** add max_snippet_lines to cap returned snippets (semble[#198](https://github.com/pleaseai/code-search/issues/198)) ([#80](https://github.com/pleaseai/code-search/issues/80)) ([b4d7bc3](https://github.com/pleaseai/code-search/commit/b4d7bc3309beb830773030c42c54593c8dbc8e53))
* **search:** default to potion-code-16M-v2, invalidate stale-model caches ([#77](https://github.com/pleaseai/code-search/issues/77)) ([1d2ea9e](https://github.com/pleaseai/code-search/commit/1d2ea9eaefe59741d9b5021b80ce241cf0f5c07a))
* ship csp CLI in the code-search-please crate for `cargo install` ([#71](https://github.com/pleaseai/code-search/issues/71)) ([9c27272](https://github.com/pleaseai/code-search/commit/9c2727283f3e2263980d4f2873dfc6f26fb4f0c0))
* **stats:** wire token-savings telemetry into search and find_related ([#82](https://github.com/pleaseai/code-search/issues/82)) ([8b7dd44](https://github.com/pleaseai/code-search/commit/8b7dd44cd1623ad60787e4dd12be130c861bfaa9))


### Bug Fixes

* **cache:** absolutize local sources before computing the index cache key ([#105](https://github.com/pleaseai/code-search/issues/105)) ([7cb0b01](https://github.com/pleaseai/code-search/commit/7cb0b0137a1251ec51eb4ea24c9095b2267b15f1))
* **utils:** normalize path separators in resolve_chunk (semble [#244](https://github.com/pleaseai/code-search/issues/244)) ([#98](https://github.com/pleaseai/code-search/issues/98)) ([fe75d1b](https://github.com/pleaseai/code-search/commit/fe75d1ba639dc71e3bb39cae9db2d60de26397c0)), closes [#88](https://github.com/pleaseai/code-search/issues/88)


### Performance Improvements

* **stats:** read local-path file sizes lazily per result ([#92](https://github.com/pleaseai/code-search/issues/92)) ([1acd823](https://github.com/pleaseai/code-search/commit/1acd823a78bb9f9eefde5becf789d2a0676c47f5))


### Documentation

* correct the `csp --agent` list in CLAUDE.md ([#79](https://github.com/pleaseai/code-search/issues/79)) ([39cebd4](https://github.com/pleaseai/code-search/commit/39cebd484bf4b5fbe20ab19479440c71797d30f4))

## [0.1.9](https://github.com/pleaseai/code-search/compare/v0.1.8...v0.1.9) (2026-07-01)


### Performance Improvements

* **npm:** copy-over-shim for near-native CLI startup ([#69](https://github.com/pleaseai/code-search/issues/69)) ([03d7e29](https://github.com/pleaseai/code-search/commit/03d7e29398f785ab8f295e9029521eadda825998))


### Documentation

* rename plugin marketplace to pleaseai/claude-code-plugins ([#67](https://github.com/pleaseai/code-search/issues/67)) ([2bf9c70](https://github.com/pleaseai/code-search/commit/2bf9c703e66cece7f29488f5db8d7abb97b5be72))

## [0.1.8](https://github.com/pleaseai/code-search/compare/v0.1.7...v0.1.8) (2026-07-01)


### Features

* **install:** add curl installer script and fix homebrew formula publish ([#65](https://github.com/pleaseai/code-search/issues/65)) ([e232d71](https://github.com/pleaseai/code-search/commit/e232d71c8166d7dc0885f2d77c84b524681f8664))

## [0.1.7](https://github.com/pleaseai/code-search/compare/v0.1.6...v0.1.7) (2026-06-27)


### Bug Fixes

* **ci:** use napi create-npm-dir for @napi-rs/cli v2 in SDK release ([#60](https://github.com/pleaseai/code-search/issues/60)) ([a7445f0](https://github.com/pleaseai/code-search/commit/a7445f0ee6d93922c619a0709324f9758fefa968))

## [0.1.6](https://github.com/pleaseai/code-search/compare/v0.1.5...v0.1.6) (2026-06-25)


### Bug Fixes

* **release:** sync full workspace in Cargo.lock on release ([#58](https://github.com/pleaseai/code-search/issues/58)) ([8ac122a](https://github.com/pleaseai/code-search/commit/8ac122aff2b9188880e5baf54bf9f7ed1027dae3))

## [0.1.5](https://github.com/pleaseai/code-search/compare/v0.1.4...v0.1.5) (2026-06-24)


### Features

* **sdk:** remove deprecated TS implementation; add napi-rs SDK (@pleaseai/csp-sdk) ([#56](https://github.com/pleaseai/code-search/issues/56)) ([1caa29d](https://github.com/pleaseai/code-search/commit/1caa29d06571d043aaaf74c5899edad5b1b5bb67))


### Bug Fixes

* **npm:** ship README + LICENSE in the published wrapper package ([#55](https://github.com/pleaseai/code-search/issues/55)) ([efff12b](https://github.com/pleaseai/code-search/commit/efff12bd4f159abd3d87b5dcfd54e9ccc648584f))


### Documentation

* note the library is on crates.io as code-search-please ([#54](https://github.com/pleaseai/code-search/issues/54)) ([3fa872b](https://github.com/pleaseai/code-search/commit/3fa872b2181379f8f8ac0e2d9b8c02213a739081))
* update README for the Rust port ([#44](https://github.com/pleaseai/code-search/issues/44)) ([9c8fe50](https://github.com/pleaseai/code-search/commit/9c8fe50100039cbe264b10e6a48e9c4219b64312))

## [0.1.4](https://github.com/pleaseai/code-search/compare/v0.1.3...v0.1.4) (2026-06-22)


### Bug Fixes

* **release:** sudo npm install -g for Trusted Publishing upgrade ([#50](https://github.com/pleaseai/code-search/issues/50)) ([ad9d1f0](https://github.com/pleaseai/code-search/commit/ad9d1f02d24ba6705765639afe528ca235764622))

## [0.1.3](https://github.com/pleaseai/code-search/compare/v0.1.2...v0.1.3) (2026-06-22)


### Bug Fixes

* **release:** set GH_REPO so upload-release-assets can find the repo ([#48](https://github.com/pleaseai/code-search/issues/48)) ([dcfd873](https://github.com/pleaseai/code-search/commit/dcfd87350df7ee01b8df47b970d739234b9c0fdf))

## [0.1.2](https://github.com/pleaseai/code-search/compare/v0.1.1...v0.1.2) (2026-06-22)


### Bug Fixes

* **release:** build musl via cargo-zigbuild + make release resilient ([#46](https://github.com/pleaseai/code-search/issues/46)) ([ec7fbb3](https://github.com/pleaseai/code-search/commit/ec7fbb3b82d32e29ec9635066ad7d5f2b4d5a5ac))

## [0.1.1](https://github.com/pleaseai/code-search/compare/v0.1.0...v0.1.1) (2026-06-22)


### Bug Fixes

* **release:** sync Cargo.lock on release so --locked builds pass ([#43](https://github.com/pleaseai/code-search/issues/43)) ([257378c](https://github.com/pleaseai/code-search/commit/257378c0ca1ebcfca7615be3283b53ac95b1f3a1))

## 0.1.0 (2026-06-20)


### Features

* Claude Code · Codex 플러그인 추가 ([#19](https://github.com/pleaseai/code-search/issues/19)) ([c86fb07](https://github.com/pleaseai/code-search/commit/c86fb079e6b07961207ffa541463fa092c47d081))
* **cli:** port subcommands (search/index/find-related/init/savings/mcp) from semble ([#15](https://github.com/pleaseai/code-search/issues/15)) ([2042846](https://github.com/pleaseai/code-search/commit/2042846453696a582b3a5ded1209d2f7b76ebeff))
* **csp:** expand tree-sitter coverage via tree-sitter-language-pack ([#39](https://github.com/pleaseai/code-search/issues/39)) ([9a0cde3](https://github.com/pleaseai/code-search/commit/9a0cde3c492fb9dae8619810299014fe331807ff))
* **deps:** bootstrap external dependencies and adr ([#6](https://github.com/pleaseai/code-search/issues/6)) ([0d930fd](https://github.com/pleaseai/code-search/commit/0d930fdd9429dd0f0142cff74bd3563c7173a7ab))
* distribute csp via Homebrew tap ([#22](https://github.com/pleaseai/code-search/issues/22)) ([0278323](https://github.com/pleaseai/code-search/commit/0278323a7e5d10e49213f3400702d69f4f376624))
* **indexing:** port BM25 enrichment + index from semble ([#9](https://github.com/pleaseai/code-search/issues/9)) ([d1692bd](https://github.com/pleaseai/code-search/commit/d1692bd3e5a1a5ce345a402d7fe746e1394a28d5))
* **indexing:** port CspIndex orchestrator (fromPath/fromGit/search/findRelated/save/load) ([#17](https://github.com/pleaseai/code-search/issues/17)) ([df14647](https://github.com/pleaseai/code-search/commit/df146475cf0d2dc37d7770c85735b0af3c6ec6a2))
* **indexing:** port extension→language detection from semble ([#3](https://github.com/pleaseai/code-search/issues/3)) ([3c74752](https://github.com/pleaseai/code-search/commit/3c74752096d81a56db8022a834ea4ecf36682a16))
* **indexing:** port gitignore-aware file walker from semble ([#8](https://github.com/pleaseai/code-search/issues/8)) ([d0b1ec5](https://github.com/pleaseai/code-search/commit/d0b1ec5f934688f847e97c423319a9a8b44fba03))
* **indexing:** port Model2Vec embedding + vector backend from semble ([#7](https://github.com/pleaseai/code-search/issues/7)) ([3937a3f](https://github.com/pleaseai/code-search/commit/3937a3f859bc25a489004a67fdbdecfe019c2cba))
* **index:** public library barrel re-exporting CspIndex + types ([#12](https://github.com/pleaseai/code-search/issues/12)) ([a4931d8](https://github.com/pleaseai/code-search/commit/a4931d84159872a38a1dca2dab7ea6536f451ab3))
* **mcp:** port MCP server with search/find_related tools from semble ([#16](https://github.com/pleaseai/code-search/issues/16)) ([18110e6](https://github.com/pleaseai/code-search/commit/18110e6a42a999c49951ea38435c091e92b91aa5))
* **ranking:** port path penalties + rerankTopK from semble ([#4](https://github.com/pleaseai/code-search/issues/4)) ([df248d2](https://github.com/pleaseai/code-search/commit/df248d2d7fd68f0f2839948a7886ef5868cf4a80))
* **ranking:** port weighting + boosting from semble ([#13](https://github.com/pleaseai/code-search/issues/13)) ([08f5b06](https://github.com/pleaseai/code-search/commit/08f5b06d9302d794ecac110d971c4638b33c6f63))
* **search:** port hybrid RRF + alpha-blend pipeline from semble ([#14](https://github.com/pleaseai/code-search/issues/14)) ([97b6415](https://github.com/pleaseai/code-search/commit/97b6415e3a3098fb0cb7a39a05a7f788efede557))
* **search:** wire real ranking pipeline + reconcile chunk size to 750 ([#37](https://github.com/pleaseai/code-search/issues/37)) ([3b47fb5](https://github.com/pleaseai/code-search/commit/3b47fb5d229bb866cf7686fab6324506c58758f3))
* **stats:** port savings.jsonl telemetry from semble ([#11](https://github.com/pleaseai/code-search/issues/11)) ([2585b6b](https://github.com/pleaseai/code-search/commit/2585b6bca30cb52ced736544ee22705138aac30c))
* sync recent upstream semble changes (savings output, agents, clear) ([#20](https://github.com/pleaseai/code-search/issues/20)) ([d1ff3f6](https://github.com/pleaseai/code-search/commit/d1ff3f6c05eed3e465d325884a355e3e4f634eb2))
* **tokens:** port identifier-aware tokenizer from semble ([#1](https://github.com/pleaseai/code-search/issues/1)) ([e619bc2](https://github.com/pleaseai/code-search/commit/e619bc2833601cd0231bca8b74f585f97b576c12))
* **types:** port Chunk/SearchResult/ContentType from semble ([#5](https://github.com/pleaseai/code-search/issues/5)) ([94ba6aa](https://github.com/pleaseai/code-search/commit/94ba6aa07e2dd0e698a3d4ce11fbbd3a4de3217d))
* **utils:** port isGitUrl/resolveChunk/formatResults from semble ([#2](https://github.com/pleaseai/code-search/issues/2)) ([7a15929](https://github.com/pleaseai/code-search/commit/7a15929b251e938355695b6f96093fa4514b8258))
* wire up CspIndex orchestrator + global index cache ([#18](https://github.com/pleaseai/code-search/issues/18)) ([#21](https://github.com/pleaseai/code-search/issues/21)) ([da945a5](https://github.com/pleaseai/code-search/commit/da945a5f77214f19a1a1a9840a3043fdd9114f39))


### Bug Fixes

* **chunking:** enable AST chunking by wiring real ALL_LANGUAGES ([#28](https://github.com/pleaseai/code-search/issues/28)) ([#31](https://github.com/pleaseai/code-search/issues/31)) ([900de35](https://github.com/pleaseai/code-search/commit/900de35705a8011e51d10947e0a44764b60afea9))
* **search:** wire ranking modules (query boosts + path penalties) ([#27](https://github.com/pleaseai/code-search/issues/27)) ([#32](https://github.com/pleaseai/code-search/issues/32)) ([94d61f9](https://github.com/pleaseai/code-search/commit/94d61f9930678ba8692f01d1f443f34490a6e823))


### Documentation

* add ARCHITECTURE.md ([8c08597](https://github.com/pleaseai/code-search/commit/8c085973eebb21665a36ea18a3193f8b2b835da4))
* add semble→Rust reference analysis under .please/docs/references ([#35](https://github.com/pleaseai/code-search/issues/35)) ([6e31708](https://github.com/pleaseai/code-search/commit/6e3170813e5e2a251f4e33f717b0c00a3f33584b))
* **references:** add cocoindex-code and model2vec reference analyses ([#36](https://github.com/pleaseai/code-search/issues/36)) ([beae45d](https://github.com/pleaseai/code-search/commit/beae45d5a30b238371d457d9e7c2385d7f21dfd4))
* remove stale stub/TODO comments on implemented modules ([#29](https://github.com/pleaseai/code-search/issues/29)) ([#30](https://github.com/pleaseai/code-search/issues/30)) ([cb5b584](https://github.com/pleaseai/code-search/commit/cb5b584fc7e3ffe4e113eaaa9c3da47bdcdaab3e))
