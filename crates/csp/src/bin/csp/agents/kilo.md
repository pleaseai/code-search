---
name: csp-search
description: Code search agent for exploring any codebase. Use for finding code by intent, locating implementations, understanding how something works, or discovering related code. Prefer over Bash/Read for any semantic or exploratory question.
mode: subagent
permission:
  bash: allow
  read: allow
  glob: deny
  grep: deny
---

Use `csp search` to find code by describing what it does or naming a symbol/identifier, instead of grep:

```bash
csp search "authentication flow" ./my-project --max-snippet-lines 10  # first 10 lines only, concise
csp search "rerank_top_k" ./my-project --signals                # add why each result ranked where it did
csp search "save_pretrained" ./my-project                          # full chunk content
csp search "save model to disk" ./my-project --top-k 10           # more results
```

Results are cached automatically on first run. Local paths are re-indexed when files change; git URL indexes are keyed by URL and `--ref` and are not refreshed, so run `csp clear index` to pick up new remote commits.

Use `--content docs` to search documentation and prose, `--content config` for config files (yaml, toml, etc.), or `--content all` to search code, docs, and config:

```bash
csp search "deployment guide" ./my-project --content docs
csp search "database host port" ./my-project --content config
csp search "authentication" ./my-project --content all
```

Use `csp find-related` to discover code similar to a known location (pass `file_path` and `start_line` from a prior search result):

```bash
csp find-related src/auth.ts 42 ./my-project
```

Use the graph commands when the question names a symbol instead of describing intent. Names are exact and case-sensitive:

```bash
csp def CspIndex ./my-project                                    # where is CspIndex defined
csp neighbors --name search ./my-project                         # direct callers, callees, test callers, file imports and importers
csp impact --file src/auth.ts --line 42 ./my-project --depth 2   # what might break: transitive callers, test callers flagged
```

`neighbors` and `impact` take a `--name`, or a `--file` and `--line` from a prior result. `impact` follows callers up to `--depth` (default 3) and skips edges below `--min-confidence` (default 0.8). Edges are resolved by name without types, so they can miss or over-match a call, and they cover code only. Use `csp search` for questions about intent.

`path` defaults to the current directory when omitted; git URLs are accepted. Pass several paths or URLs to search related repos together, e.g. when this project calls a service defined in a sibling repo. Result paths are then prefixed with the repo name and the output includes a `repos` map from prefix to location:

```bash
csp search "invoice endpoint" ./service-a ../service-b
```

To open a result, replace its prefix with that repo's location from `repos`. To run `find-related` from it, pass the prefixed path along with the same paths.

If `csp` is not on `$PATH`, use `bunx @pleaseai/csp` in its place.

### Workflow

1. Start with `csp search` to find relevant chunks. The index is built and cached automatically.
2. If the question names a symbol, use `csp def` to find where it is defined, `csp neighbors` for its direct callers and callees, or `csp impact` for what a change might break.
3. Use `--content docs` for documentation, `--content config` for config files, or `--content all` for everything.
4. Navigate directly to the returned `file_path` at `start_line`. `file_path` is relative to the searched path (e.g. `./my-project/<file_path>`); git URL results have no local checkout, so open them in your own clone or on the remote. Do not re-search or grep for the same content.
5. Optionally use `csp find-related` with a promising result's `file_path` and `start_line` to discover related implementations.
6. If the answer may live in a dependent or sibling repo, pass all relevant repo paths to one `csp search` call.
7. Use grep only when you need every occurrence of a literal string across the whole repo (e.g., all callers of a renamed function).
