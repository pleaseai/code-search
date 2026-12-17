<h2 align="center">
  csp — Code Search Please<br/>
  Fast and Accurate Code Search for Agents<br/>
  <sub>Uses ~98% fewer tokens than grep+read</sub>
</h2>

<div align="center">
  <h2>
    <a href="https://www.npmjs.com/package/@pleaseai/csp"><img src="https://img.shields.io/npm/v/@pleaseai/csp?color=%23007ec6&label=npm" alt="npm version"></a>
    <a href="https://crates.io/crates/code-search-please"><img src="https://img.shields.io/crates/v/code-search-please?color=%23dea584&label=crates.io" alt="crates.io version"></a>
    <a href="https://codecov.io/gh/pleaseai/code-search"><img src="https://img.shields.io/codecov/c/github/pleaseai/code-search?label=coverage" alt="Coverage"></a>
    <a href="https://app.codspeed.io/pleaseai/code-search?utm_source=badge"><img src="https://img.shields.io/endpoint?url=https://app.codspeed.io/badge.json" alt="CodSpeed"/></a>
    <a href="https://sonarcloud.io/summary/new_code?id=pleaseai_code-search"><img src="https://sonarcloud.io/api/project_badges/measure?project=pleaseai_code-search&metric=alert_status" alt="Quality Gate Status"></a>
    <a href="https://socket.dev/npm/package/@pleaseai/csp"><img src="https://socket.dev/api/badge/npm/package/@pleaseai/csp" alt="Socket Badge"></a>
    <a href="https://socket.dev/cargo/package/code-search-please"><img src="https://socket.dev/api/badge/cargo/package/code-search-please" alt="Socket Badge"></a>
    <a href="https://github.com/pleaseai/code-search/blob/main/LICENSE">
      <img src="https://img.shields.io/badge/license-MIT-green" alt="License - MIT">
    </a>
  </h2>

English | [한국어](./README.ko.md)

[Quickstart](#quickstart) •
[MCP Server](#mcp-server) •
[AGENTS.md](#agentsmd) •
[CLI](#cli) •
[How it works](#how-it-works)

</div>

> **Rust port.** `csp` is a Rust port of [MinishLab/semble](https://github.com/MinishLab/semble) — an excellent code search library originally written in Python. All credit for the algorithm and design goes to the Semble authors. The Rust binary is distributed as a self-contained executable via Homebrew and npm (no runtime required for the Homebrew build).

`csp` is a code search library built for agents. It returns the exact code snippets they need instantly, using ~98% fewer tokens than grep+read. Indexing and searching a full codebase end-to-end takes under a second. Everything runs locally on CPU with no API keys, GPU, or external services. Run it as an [MCP server](#mcp-server) or call it from the shell via [AGENTS.md](#agentsmd) and any agent (Claude Code, Cursor, Codex, OpenCode, etc.) gets instant access to any repo.

## Quickstart

Your agent queries `csp` in natural language (e.g. `"How is authentication handled?"`) and gets back only the relevant code snippets, without grepping or reading full files.

`csp` has three complementary setup paths. The recommended setup is using all three (but you can pick and choose based on your needs):

- **[MCP server](#mcp-server)**: an MCP server for your agent.
- **[AGENTS.md](#agentsmd)**: an AGENTS.md snippet with instructions for calling `csp` via the CLI.
- **[Sub-agent](#sub-agent-setup)**: a dedicated `csp-search` sub-agent for harnesses that support it, or the `csp-search` [skill](#skill) with `csp init --skill`.

### MCP

Expose `csp` as a native tool via MCP so your agent can call it directly. Add it to Claude Code:

```bash
claude mcp add csp -s user -- bunx @pleaseai/csp mcp
```

See [MCP Server](#mcp-server) below for other harnesses (Cursor, Codex, OpenCode, etc.).

### Plugin (Claude Code & Codex)

The fastest way to set up `csp` is the plugin, which registers the `csp-search` helper and, optionally, the MCP server. It ships for both Claude Code and Codex.

Claude Code installs the two halves as separate plugins, so you can skip the MCP server:

```text
/plugin marketplace add pleaseai/claude-code-plugins
/plugin install csp@pleaseai       # csp-search sub-agent + skill (CLI)
/plugin install csp-mcp@pleaseai   # optional: the csp MCP server
```

Codex:

```bash
codex plugin marketplace add pleaseai/claude-code-plugins
codex plugin add csp@pleaseai
```

On Claude Code, `csp` adds a `csp-search` sub-agent and skill that call the `csp` CLI, and `csp-mcp` registers the `csp` MCP server (`search`, `find_related`, `def`, `neighbors`, `impact`). The Codex plugin bundles both the MCP server and the `csp-search` skill. Requires [Bun](https://bun.sh) on your `PATH` so `bunx` can launch the server (the helper also works with a Homebrew-installed `csp`). See [plugins/csp](plugins/csp/README.md) and [plugins/csp-mcp](plugins/csp-mcp/README.md) for details.

### AGENTS.md

Add `csp` usage instructions to your agent's context so it knows when and how to call the CLI. Install the `csp` CLI, then add the snippet below to your `AGENTS.md` or `CLAUDE.md`:

```bash
# Homebrew (macOS / Linux) — standalone binary, no Node/Bun required
brew install pleaseai/tap/csp

# Or download the standalone binary directly (no package manager required)
curl -fsSL https://raw.githubusercontent.com/pleaseai/code-search/main/scripts/install.sh | bash

# Or via a JavaScript package manager (needs Bun or Node 22+ on your PATH)
bun add -g @pleaseai/csp     # Install with bun (recommended)
npm install -g @pleaseai/csp # Or with npm
pnpm add -g @pleaseai/csp    # Or with pnpm

# Or from source with Cargo (compiles the standalone binary locally)
cargo install code-search-please
```

> The Homebrew formula ships a standalone Rust binary (`cargo build --release`), so it needs no Node/Bun at runtime. It does not carry its tree-sitter grammars, though: the glibc, macOS, and Windows builds download each grammar from the `tree-sitter-language-pack` GitHub release the first time they chunk that language, and cache it under the OS cache directory (`tree-sitter-language-pack/` in `~/.cache` on Linux, `~/Library/Caches` on macOS, and `%LOCALAPPDATA%` on Windows). Offline, a language falls back to line-based chunking until its grammar is cached (see [ADR 0004](.please/docs/decisions/0004-rust-grammar-coverage-language-pack.md)). The embedding and Shimmer models are not built in either: they are downloaded from the Hugging Face Hub on first use (see [CLI](#cli) for what happens offline). The `install.sh` script downloads that same standalone binary from the GitHub release for your platform, verifies its checksum, and drops it in `~/.local/bin` (override with `CSP_INSTALL_DIR`; pin a release with `bash -s -- --version v0.1.7`). The npm package ships the same binary behind a small Node launcher, so the `npm`/`bun`/`pnpm` install path needs Bun or Node 22+ on your `PATH`. Indexes are cached under `~/.csp/` (see [ADR 0002](.please/docs/decisions/0002-index-storage-cache-model.md)).

> **musl Linux chunks fewer languages.** `csp-linux-x64-musl` is the binary that `install.sh` and npm pick on Alpine and other musl distributions, and you can also run it on hosts whose glibc is too old for the gnu build (such as Ubuntu 22.04). This binary is fully static, and a static musl binary cannot load libraries at runtime, so instead it has about 55 grammars compiled in: TypeScript/JavaScript, Python, Rust, Go, Java, Kotlin, C/C++, C#, Ruby, PHP, Swift, and other common languages, plus Markdown, YAML, JSON, TOML, HTML, CSS, Dockerfile, and HCL. On that binary, any other language falls back to line-based chunking with a warning. The full list is in [`scripts/build-musl.sh`](scripts/build-musl.sh) (see [ADR 0007](.please/docs/decisions/0007-static-grammars-in-musl-binary.md)).

<details>
<summary>AGENTS.md / CLAUDE.md snippet</summary>

````markdown
## Code Search

Use `csp search` to find code by describing what it does or naming a symbol/identifier, instead of grep:

```bash
csp search "authentication flow" ./my-project --max-snippet-lines 10  # first 10 lines only, concise
csp search "saveCheckpoint" ./my-project                              # full chunk content
csp search "save model to disk" ./my-project --top-k 10               # more results
```

Results are cached automatically on first run. Local paths are re-indexed when files change; git URL indexes are keyed by URL and `--ref` and are not refreshed, so run `csp clear index` to pick up new remote commits.

Use `--content docs` to search documentation and prose, `--content config` for config files (yaml, toml, etc.), or `--content all` to search code, docs, and config:

```bash
csp search "deployment guide" ./my-project --content docs
csp search "database host port" ./my-project --content config
csp search "authentication" ./my-project --content all
```

Use `--max-snippet-lines N` to cap the code returned per result: `10` gives a signature-plus-first-lines preview, `0` returns only the file path and line range. The default returns the full chunk. A short preview is often enough to confirm a location before you open the file, so it trades a little context for fewer tokens.

```bash
csp search "authentication" ./my-project --max-snippet-lines 10
```

Add `--signals` to `csp search` or `csp find-related` to see why a result ranked where it did: each result gains a `signals` list of the ranking adjustments that changed its score (the names are listed under MCP server, Tools). It is off by default, the default output does not change, and ranking is the same either way.

```bash
csp search "rerank_top_k" ./my-project --signals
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
````

</details>

### Sub-agent

For harnesses that support sub-agents, install a dedicated `csp-search` sub-agent so search runs in its own context (requires the CLI):

```bash
csp init   # Claude Code → .claude/agents/csp-search.md
```

See [Sub-agent setup](#sub-agent-setup) below for other harnesses (Cursor, Codex, OpenCode, etc.).

<details>
<summary>Updating csp</summary>

```bash
bun update -g @pleaseai/csp          # with bun
npm update -g @pleaseai/csp          # with npm
pnpm update -g @pleaseai/csp         # with pnpm
```

</details>

## Main Features

- **Fast**: indexes an average repo in well under a second and answers queries in milliseconds, all on CPU.
- **Accurate**: hybrid retrieval (dense embeddings + learned sparse retrieval) with code-aware reranking.
- **Token-efficient**: returns only the relevant chunks, using ~98% fewer tokens than grep+read.
- **Zero setup**: runs on CPU with no API keys, GPU, or external services required.
- **MCP server**: works with Claude Code, Cursor, Codex, OpenCode, VS Code, and any other MCP-compatible agent.
- **Local and remote**: pass a local path or a git URL, or several of them to search related repos together.
- **Single binary**: a self-contained [Rust](https://www.rust-lang.org/) executable — install via Homebrew with no runtime, or via npm/bun/pnpm (Node 22+ or Bun on `PATH`).

## MCP Server

`csp` can run as an MCP server so agents can search any codebase directly. Repos are cloned and indexed on demand. The server keeps a hot in-memory cache for the session and shares the same on-disk cache at `~/.csp/index/` as the CLI, so an index built once is reused across both. Local paths are watched for file changes and re-indexed automatically; on-disk reuse is invalidated by source content hash.

### Setup

<details>
<summary>Claude Code</summary>

```bash
claude mcp add csp -s user -- bunx @pleaseai/csp mcp
```

</details>

<details>
<summary>Cursor</summary>

Add to `~/.cursor/mcp.json` (or `.cursor/mcp.json` in your project):

```json
{
  "mcpServers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>Codex</summary>

Add to `~/.codex/config.toml`:

```toml
[mcp_servers.csp]
command = "bunx"
args = [
  "@pleaseai/csp",
  "mcp"
]
```

</details>

<details>
<summary>OpenCode</summary>

Add to `~/.opencode/config.json`:

```json
{
  "mcp": {
    "csp": {
      "type": "local",
      "command": ["bunx", "@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>VS Code</summary>

Add to `.vscode/mcp.json` in your project (or your user profile's `mcp.json`):

```json
{
  "servers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>GitHub Copilot CLI</summary>

Add to `~/.copilot/mcp-config.json`:

```json
{
  "mcpServers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>Windsurf</summary>

Add to `~/.codeium/windsurf/mcp_config.json`:

```json
{
  "mcpServers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>Gemini CLI</summary>

Add to `~/.gemini/settings.json`:

```json
{
  "mcpServers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

<details>
<summary>Zed</summary>

Add to `~/.config/zed/settings.json` (or `.zed/settings.json` in your project):

```json
{
  "context_servers": {
    "csp": {
      "command": "bunx",
      "args": ["@pleaseai/csp", "mcp"]
    }
  }
}
```

</details>

### Tools

| Tool | Description |
|------|-------------|
| `search` | Search a codebase with a natural-language or code query. Pass `repo` as a local directory path or an https:// git URL, or a list of them to search several repos together. |
| `find_related` | Given a file path and line number, return chunks semantically similar to the code at that location. |
| `def` | Return every definition of a symbol name (exact, case-sensitive) with its file, line and kind. Takes `name`. |
| `neighbors` | Return the direct callers, callees, test callers and file imports of one symbol. Takes `name`, or `file_path` and `line`, plus an optional `limit`. |
| `impact` | Return the transitive callers of one symbol, nearest first, with a test flag on each. Takes `name`, or `file_path` and `line`, plus optional `depth`, `min_confidence` and `limit`. |

With a list as `repo`, the repos are searched as one corpus: each is indexed and cached on its own, and the most recent merge is reused until one of its indexes is rebuilt or leaves the cache. Local paths are rebuilt when their files change; git URLs are not fetched again. Result paths are prefixed with the repo name (`service-b/src/invoices.ts`) and the output includes a `repos` map from prefix to absolute path or URL. Pass the same list and a prefixed path to `find_related`. Duplicate entries are ignored, including other spellings of the same repo (`./r` and `r/`, or a git URL with and without a trailing `/` or `.git`), and an empty list is an error. The server's `--ref` applies only when `repo` is omitted, so it never applies to a list entry.

`search` and `find_related` accept `max_snippet_lines` to cap the code returned per result. It defaults to `10` — a signature-plus-first-lines preview that lets an agent confirm a location cheaply, then navigate to the file for full context. Pass `0` for the location only, or `null` for the full chunk when the preview lacks context.

Each result carries `file_path`, `start_line`, `end_line` and `score`, plus `content` unless `max_snippet_lines` is `0`. When a test reaches the result through call-graph edges with confidence of at least 0.8, the result also carries `covering_test`: the `file_path`, `start_line` and `end_line` of the nearest such test that calls the result's function, directly or through one other function. The key is omitted when no such test reaches the result, and a result that is itself in a test file never has one. It does not change the ranking.

Pass `signals: true` to `search` or `find_related` to report why a result ranked where it did. Each result then carries a `signals` list, after `covering_test`, of the ranking adjustments that changed its score, in pipeline order. It is off by default, the default output does not change, ranking is the same either way, and on the benchmark's `search` queries (`top_k` 10, full code) it added about 89 tokens per query on average. `find_related` applies no ranking adjustments, so with `signals` each of its results carries an empty list.

| Signal | Meaning |
|--------|---------|
| `file_coherence` | The chunk was the best-scoring candidate in its file, so it got the file-coherence boost, which grows with how strongly the whole file matched. |
| `definition` | The chunk defines a symbol named in the query. |
| `stem_match` | The file's stem or its parent directory's name matches a query term. |
| `embedded_symbol` | A symbol embedded in the query text is defined in the chunk. |
| `test_file_penalty` | The chunk is in a test file or a test directory and was scored down. |
| `reexport_penalty` | The chunk is in a re-export file (`__init__.py` or `package-info.java`) and was scored down. |
| `compat_example_penalty` | The chunk is in a compat or examples directory and was scored down. |
| `declaration_file_penalty` | The chunk is in a `.d.ts` declaration file and was scored down. |
| `file_saturation_decay` | An earlier result already came from the same file, so this one was decayed. |

`file_coherence` appears on most results, so it says little on its own. The path penalties apply, and so appear, only when the sparse leg contributes to the query. `find_related` runs no ranking adjustments, so with `signals: true` each of its results carries `[]`.

Every tool also accepts `content` (`code`, `docs`, `config`, or `all`) to choose what a single call searches, e.g. `content: "docs"` to look up a guide in a repo the server otherwise indexes as code. It defaults to the server's configured content (below). Each distinct content selection is indexed and cached separately for the session.

By default the MCP server indexes only code files. To also index documentation, config, or everything, append `--content docs`, `--content config`, or `--content all` to the server command, or a combination, e.g. `--content code docs`. For example, in Claude Code: `claude mcp add csp -s user -- bunx @pleaseai/csp mcp --content all`.

#### Graph tools

`def`, `neighbors` and `impact` read the call graph that `csp` builds while it indexes code. They take `repo` and `content` like `search`, and they reuse the same index cache, so no rebuild is needed. With several repos, the output carries a `repos` map from each prefix to its source, as `search` does. Only files whose language has a call-graph query have graph facts; files chunked by lines and other languages have none, so an empty result there does not mean the code has no calls.

- **Target.** `neighbors` and `impact` take either `name`, or `file_path` and `line`, never both. A name matches exactly and is case-sensitive. A line selects the innermost symbol whose definition spans it, so a line inside a method targets the method, not its class. Passing neither form, or a mix, returns `Pass either name, or file_path and line.`
- **Several definitions.** A name with more than one definition returns one group per definition, each with its own results.
- **`neighbors`** returns `callers` (non-test), `callees`, `tests` (test callers), and the file's `imports` and `imported_by` paths. Each call entry has its location, `call_line`, `call_lines` and `confidence`. `call_lines` lists every line on which that caller calls the target, in ascending order, and `call_line` is the first of them. A call at file level has a null `name` and `kind`. Each list holds at most `limit` entries (default 50) and an `omitted` object reports how many a truncated list left out.
- **`impact`** lists transitive callers breadth-first, each once at its shortest `distance`, with the `confidence` of the edge that reached it, a `test` flag and `via`, the symbol it calls. It follows only edges at or above `min_confidence` (0 to 1, default 0.8) up to `depth` hops (1 to 10, default 3), and lists the nearest `limit` callers (default 50) with the rest counted in `omitted`. File-level callers are listed but not followed further. Pass a lower `min_confidence` to include ambiguous name matches, which score 1/k for k candidates.
- **Order.** Entries sort by distance, then path, line and name, so two calls on the same index return identical output.
- **No match is not an error.** An unknown name, or a line outside every symbol, returns an empty result with a `message`. For a line outside every symbol, `neighbors` still returns the file's imports in a `file` object. A depth, confidence or limit outside its range is rejected with a message that names the range.
- **Several repos.** Paths carry the repo label, and edges never cross repos.

Edges are resolved by name with no type information, so they can miss a dynamic call or match a common name more widely than intended. These tools cover code only: bash, haskell, php and zig have no symbols. They do not change search ranking.

For example, `impact` with `{"name": "authenticate", "depth": 2}` returns:

```json
{
  "target": { "name": "authenticate" },
  "depth": 2,
  "min_confidence": 0.8,
  "limit": 50,
  "groups": [
    {
      "definition": {
        "name": "authenticate",
        "kind": "function",
        "file_path": "src/auth.ts",
        "line": 12,
        "start_line": 12,
        "end_line": 30
      },
      "callers": [
        {
          "name": "login",
          "kind": "function",
          "file_path": "src/routes.ts",
          "line": 8,
          "start_line": 8,
          "end_line": 20,
          "call_line": 11,
          "call_lines": [11, 14],
          "confidence": 1.0,
          "distance": 1,
          "test": false,
          "via": { "name": "authenticate", "file_path": "src/auth.ts", "line": 12 }
        },
        {
          "name": "loginTest",
          "kind": "function",
          "file_path": "tests/routes.test.ts",
          "line": 4,
          "start_line": 4,
          "end_line": 9,
          "call_line": 6,
          "call_lines": [6],
          "confidence": 1.0,
          "distance": 2,
          "test": true,
          "via": { "name": "login", "file_path": "src/routes.ts", "line": 8 }
        }
      ]
    }
  ]
}
```

### Shared server (HTTP)

`csp mcp` speaks MCP over stdio by default, so every agent session starts its own server. To share one server across several agents, run it over streamable HTTP instead:

```bash
export CSP_MCP_TOKEN=$(openssl rand -hex 32)
csp mcp --http              # serves http://127.0.0.1:8000/mcp
csp mcp --http --port 9000  # pick another port
```

All clients then share one process, with one warm embedding model and one in-memory index cache, so a repo one agent has indexed is ready for the next. Point each agent at the URL and send the token. The server runs in the foreground, so register clients from another terminal that has the same `CSP_MCP_TOKEN` exported. In Claude Code:

```bash
claude mcp add --transport http csp http://127.0.0.1:8000/mcp \
  --header "Authorization: Bearer $CSP_MCP_TOKEN"
```

Every request must carry `Authorization: Bearer <token>`; anything else gets `401`. Set the token in the `CSP_MCP_TOKEN` environment variable before starting the server (for example `export CSP_MCP_TOKEN=$(openssl rand -hex 32)`). If neither it nor `CSP_MCP_TOKEN_FILE` (below) is set, the server generates a random token on each start and prints it to stderr, so clients have to be updated after every restart. The server takes the token, or the path to the file holding it (below), from the environment and never from a flag, so the server's command line never shows the token in other users' process lists. Registering a client with `--header`, as below, does put the token on that short-lived `claude mcp add` command line; on a shared machine, add the header in the client's config file instead.

To rotate the token without restarting the server (which would drop the warm model and index cache), keep the token in a file and point `CSP_MCP_TOKEN_FILE` at it instead of setting `CSP_MCP_TOKEN`. Setting both is an error. The server reads the file at startup, where a missing or empty file is an error, and re-reads it whenever the file changes (it checks on each request, so no signal or restart is needed). Write the new token to a temporary file next to the old one and rename it into place, so the server never reads a half-written file:

```bash
mkdir -p ~/.csp
# New files only, so umask makes them private (redirecting into an existing file keeps its mode).
rm -f ~/.csp/mcp-token && (umask 077 && openssl rand -hex 32 > ~/.csp/mcp-token)
unset CSP_MCP_TOKEN   # setting both variables is an error
CSP_MCP_TOKEN_FILE=~/.csp/mcp-token csp mcp --http

# Register clients with the token read from the file:
claude mcp add --transport http csp http://127.0.0.1:8000/mcp \
  --header "Authorization: Bearer $(cat ~/.csp/mcp-token)"

# Rotate: write a new private file, then rename it over the old one.
rm -f ~/.csp/mcp-token.new && (umask 077 && openssl rand -hex 32 > ~/.csp/mcp-token.new) \
  && mv ~/.csp/mcp-token.new ~/.csp/mcp-token
```

There is no overlap window: from the next request on, the old token gets `401`, so update the clients' `Authorization` header right after rotating. If a re-read fails or finds the file empty, the server logs a warning and keeps the last good token.

The server binds to `127.0.0.1` only and rejects requests whose `Host` header is not a loopback name, so other machines can't reach it. The token keeps out other accounts on the same machine, which can reach loopback too. `--port` (default `8000`) is valid only with `--http`. `--content`, `--ref`, and the default `path` work as they do over stdio. Stop the server with Ctrl-C or SIGTERM.

## Sub-agent setup

Claude Code, Gemini CLI, Cursor, OpenCode, GitHub Copilot CLI, Kiro, Antigravity, Command Code, Pi, Reasonix, Grok Build, Qwen Code, and Kilo Code all support a dedicated `csp` search sub-agent. Run `csp init` once in your project root:

```bash
csp init                      # Claude Code  → .claude/agents/csp-search.md
csp init --agent gemini       # Gemini CLI   → .gemini/agents/csp-search.md
csp init --agent cursor       # Cursor       → .cursor/agents/csp-search.md
csp init --agent opencode     # OpenCode     → .opencode/agents/csp-search.md
csp init --agent copilot      # Copilot CLI  → .github/agents/csp-search.md
csp init --agent kiro         # Kiro         → .kiro/agents/csp-search.md
csp init --agent antigravity  # Antigravity  → .antigravity/agents/csp-search.md
csp init --agent commandcode  # Command Code → .commandcode/agents/csp-search.md
csp init --agent pi           # Pi           → .pi/agents/csp-search.md
csp init --agent reasonix     # Reasonix     → .reasonix/agents/csp-search.md
csp init --agent grok         # Grok Build   → .grok/agents/csp-search.md
csp init --agent qwen         # Qwen Code    → .qwen/agents/csp-search.md
csp init --agent kilo         # Kilo Code    → .kilo/agents/csp-search.md
```

If `csp` is not on `$PATH`, prefix the command with `bunx @pleaseai/csp`.

### Skill

For agents that support [Agent Skills](https://agentskills.io), `csp init --skill` installs the `csp-search` skill instead of the sub-agent. It is the same `SKILL.md` the [plugin](#plugin-claude-code--codex) ships:

```bash
csp init --skill                 # → .agents/skills/csp-search/SKILL.md
csp init --skill --agent claude  # → .agents/skills/csp-search/SKILL.md and .claude/skills/csp-search/SKILL.md
```

`.agents/skills/` is the cross-agent skills directory that Codex, Cursor, Gemini CLI, GitHub Copilot, OpenCode, and Pi read. Claude Code reads `.claude/skills/` instead, so `--agent claude` writes both; other `--agent` values add nothing beyond `.agents/skills/`. `csp init --skill` prints each path it writes and refuses to overwrite an existing file unless you pass `--force`. It checks every target before writing, so a refusal leaves nothing half-written.

#### User-level install

`--global` writes the same files under your home directory instead of the project, so one install covers every repository:

```bash
csp init --skill --global                 # → ~/.agents/skills/csp-search/SKILL.md
csp init --skill --global --agent claude  # → ~/.agents/skills/csp-search/SKILL.md and ~/.claude/skills/csp-search/SKILL.md
```

It prints the absolute paths it writes and follows the same `--force` rule. `~/.agents/skills/` is shared: every agent that reads it picks up the skill, and deleting `~/.agents/skills/csp-search/` removes it for all of them.

#### Instructions pointer

Agents rarely load a skill on their own. `--pointer` adds a marked line that points to it in the agent's instructions file:

```markdown
<!-- CSP_START -->
Use the `csp-search` skill for code search instead of Grep or Glob.
<!-- CSP_END -->
```

```bash
csp init --skill --pointer                          # → AGENTS.md
csp init --skill --pointer --agent claude           # → AGENTS.md and CLAUDE.md
csp init --skill --global --pointer --agent claude  # → ~/.claude/CLAUDE.md
```

Without `--global`, the pointer goes into the project's `AGENTS.md`, plus `CLAUDE.md` with `--agent claude`. With `--global`, it goes into the agent's user-level instructions file, so `--agent` is required:

| `--agent` | User-level instructions file |
| --- | --- |
| `claude` | `~/.claude/CLAUDE.md` |
| `gemini`, `antigravity` | `~/.gemini/GEMINI.md` |
| `opencode` | `$XDG_CONFIG_HOME/opencode/AGENTS.md` (default `~/.config/opencode/AGENTS.md`) |
| `kiro` | `~/.kiro/steering/csp.md` |
| `commandcode` | `~/.commandcode/AGENTS.md` |
| `reasonix` | `~/.config/reasonix/REASONIX.md` |
| `grok` | `~/.grok/AGENTS.md` |
| `qwen` | `~/.qwen/QWEN.md` |
| `kilo` | `$XDG_CONFIG_HOME/kilo/AGENTS.md` (default `~/.config/kilo/AGENTS.md`) |

Cursor, GitHub Copilot, and Pi have no user-level instructions file, so `--global --pointer` exits with an error for them. The file is created if it is missing; otherwise the block is appended, and running the command again leaves exactly one block. Text outside the markers is never changed. If the markers already hold something other than the pointer, csp warns and leaves the file alone. The pointer block itself needs no `--force`, but the command still refuses without `--force` when the skill files already exist, so add `--force` to add the pointer to an existing install. To remove it, delete the lines from `<!-- CSP_START -->` through `<!-- CSP_END -->`.

## CLI

`csp` also ships as a standalone CLI. This is useful in scripts or anywhere you want search results without an MCP session.

```bash
# Search a local repo
csp search "authentication flow" ./my-project

# Index first for faster repeated searches (--index works with any command below)
csp index ./my-project -o my-index
csp search "authentication flow" --index my-index

# Search a remote repo (cloned on demand)
csp search "save model to disk" https://github.com/MinishLab/model2vec

# Search several repos at once (results are prefixed with the repo name)
csp search "invoice endpoint" ./service-a ./service-b

# Limit results
csp search "save model to disk" ./my-project --top-k 10

# Search docs/config/everything instead of just code
csp search "deployment guide" ./my-project --content docs   # or: config, all

# Find code similar to a known location
csp find-related src/auth.ts 42 ./my-project

# Where is a name defined?
csp def authenticate ./my-project

# Direct callers, callees, tests and imports of a symbol, by name or by file and line
csp neighbors --name authenticate ./my-project
csp neighbors --file src/auth.ts --line 42 ./my-project --limit 20

# Transitive callers that may break when a symbol changes
csp impact --name authenticate ./my-project --depth 2 --min-confidence 0.5
```

`--content` accepts `code` (default), `docs`, `config`, or `all`. `path` defaults to the current directory when omitted; git URLs are accepted. If `csp` is not on `$PATH`, use `bunx @pleaseai/csp` in its place.

`csp search` and `csp find-related` print JSON with the same result fields as the MCP tools, including `covering_test` when a test reaches a result (see [Tools](#tools)). With `--signals` they also include the `signals` list.

`csp def`, `csp neighbors` and `csp impact` print the same pretty-printed JSON as the MCP tools of the same names, byte for byte, so the examples under [Graph tools](#graph-tools) apply to both. They take `--content`, `--index` and `--ref` like `find-related`, and several paths merge into one corpus the same way. `neighbors` and `impact` need either `--name`, or `--file` with `--line`, and `impact` also accepts `--depth` (1 to 10), `--min-confidence` (0 to 1) and `--limit`. On a bad request, such as a depth out of range, the CLI prints the message to stderr. Library validation failures, such as a `--depth` out of range, exit with status 1; argument-parsing errors, such as `--file` without `--line`, exit with status 2. With several paths, the output carries a `repos` map from each prefix to its source, as `search` does. A name or line that matches nothing is not an error: it prints an empty result with a `message`.

For example, `csp def authenticate ./my-project` prints:

```json
{
  "name": "authenticate",
  "definitions": [
    {
      "name": "authenticate",
      "kind": "function",
      "file_path": "src/auth.ts",
      "line": 12,
      "start_line": 12,
      "end_line": 30
    }
  ]
}
```

Passing several paths or URLs searches them as one corpus, so a query from repo A can find an endpoint defined in repo B. Each index is cached per repo and merged at query time; the merged index is never saved. Result paths are prefixed with the repo name (`service-b/src/invoices.ts`; a repeated name becomes `service-b-2`) and the output includes a `repos` map from prefix to absolute path or URL. To search across all repos from a known location, pass the prefixed path to `find-related` along with the same paths (`csp find-related service-b/src/invoices.ts 12 ./service-a ./service-b`). Spellings of the same repo (`./r` and `r/`, or a git URL with and without a trailing `/` or `.git`) are searched once, under the first spelling given. `--index` and `--ref` each name a single source, so combining either with several paths is an error.

When you run `csp search` or `csp find-related` **without** `--index`, `csp` automatically indexes and caches the source in a global cache at `~/.csp/index/`, keyed by the source and content selection. The cache is reused on the next run and invalidated automatically when the source files change (by content hash), so you do not need to reindex manually. A stale cache is rebuilt incrementally: only files whose content changed are re-chunked and re-embedded, and unchanged files keep their existing chunks, vectors, and sparse postings. The cache is also rebuilt in full after an upgrade that changes how files are chunked (the chunker or the tree-sitter grammars), and a file that was split by lines only because its grammar couldn't be loaded (for example, offline before the grammar was downloaded) is re-chunked once that grammar loads. On the static musl binary, only the grammars compiled into it load, so a downloaded grammar doesn't count there. Passing `--index <path>` uses that exact path instead and bypasses the auto-cache. `csp index -o <path>` is for explicit persistence only (`-o` is required) and is independent of the auto-cache. Running it again into the same `<path>` rebuilds incrementally from the index already there, under the same rules as the auto-cache above. If that index was built with another model, retriever, chunker, or `--content` selection, it is rebuilt in full, and a git URL source is always built in full.

Files larger than 1 MB are skipped during indexing to keep index builds lean. Skipped files are reported as a warning on stderr at index time, naming the first few paths. If you work with large generated or ingested documents, you can raise (or lower) this limit with the `CSP_MAX_FILE_BYTES` environment variable (in bytes); a malformed or non-positive value warns and falls back to the 1 MB default.

Indexing reads, hashes, chunks, and tokenizes files in parallel, one worker per CPU by default. Set `CSP_INDEX_WORKERS` to a positive integer to change the worker count; `CSP_INDEX_WORKERS=1` indexes serially. The resulting index is identical for any worker count.

Lexical matching uses the [Shimmer](https://huggingface.co/minishlab/shimmer) learned sparse model, downloaded once from the Hugging Face Hub and cached like the embedding model. Set `CSP_SPARSE_MODEL_NAME` to another Hub id or a local model directory to use a different Shimmer model. If the model can't be loaded while building an index (for example, offline on the first run), `csp` prints a warning and falls back to BM25 for lexical matching. An auto-cached index built that way is rebuilt with Shimmer on a later run once the model is available. An index saved with `csp index -o` keeps the retriever it was built with: loading a Shimmer index through `--index` needs its model and fails without it, and a BM25 index stays BM25 until you rebuild it.

The embedding model falls back the same way: if it can't be loaded, `csp` warns and embeds with a deterministic stub, and an auto-cached index built that way is rebuilt with the real model once it loads. A failed model load is retried after five minutes, so a long-running `csp mcp` also rebuilds an index it built with either fallback once the models load, without a restart or a source change. An index saved with `csp index -o` records which embedder built it, and loading it through `--index` fails when the query model is a different kind (a stub-built index once the real model loads, or a real-model index offline). The error names both embedders and asks you to rebuild the index with `csp index`.

<details>
<summary>File types</summary>

`csp file-types` prints the file extensions `csp` indexes for each content type, as JSON. Use it to see why a file was or wasn't indexed under a given `--content`:

```bash
csp file-types                        # {"code": [...], "docs": [...], "config": [...]}
csp file-types --content docs         # {"docs": [...]}
csp file-types --content code config  # {"code": [...], "config": [...]}
```

`--content` takes the same values as on `search` and `index` but defaults to `all`. Keys are the lowercase content type names, and each list holds that type's extensions with a leading dot (`".rs"`), the same list the indexer selects files by.

</details>

<details>
<summary>Savings</summary>

`csp savings` shows how many tokens `csp` has saved across all your searches:

```bash
csp savings           # summary by period
csp savings --verbose # also show breakdown by call type
```

```
  Csp Token Savings
  ════════════════════════════════════════════════════════════════════════

  Total saved:  ~1.2M tokens  (89%)
  Total calls:  1.4k
  Efficiency:  █████████████████████░░░  89%

  By Period
  ────────────────────────────────────────────────────────────────────────
  Period             Calls           Saved  Ratio
  ────────────────────────────────────────────────────────────────────────
  Today                 42    ~58.4k tokens  ███████████████████████░  95%
  Last 7 days          287   ~312.4k tokens  █████████████████████░░░  90%
  All time             1.4k     ~1.2M tokens  █████████████████████░░░  89%
```

Savings are calculated as follows: for each call, `csp` records the total character count of the unique files containing returned chunks and the character count of the snippets returned. Estimated tokens saved is `(file chars − snippet chars) / 4` (4 chars per token). This is a conservative estimate: the baseline is reading matched files in full, which is how coding agents often explore unfamiliar code.

Output is colorized when stdout is a color-capable TTY (suppressed under `NO_COLOR`, a `dumb` terminal, or when piped). `--verbose` adds a "By Call Type" breakdown.

Stats are stored in `~/.csp/savings.jsonl`.

</details>

<details>
<summary>Clear</summary>

`csp clear` removes cached data:

```bash
csp clear savings  # delete ~/.csp/savings.jsonl
csp clear index    # delete the global index cache at ~/.csp/index/
csp clear all      # delete both the index cache and savings
csp clear orphans  # delete cached indexes whose source is gone or whose cache key is stale
```

`clear index` removes the global index cache at `~/.csp/index/` (where `csp search`/`find-related` auto-cache indexes) and reports how many cached entries were removed; your `~/.csp/savings.jsonl` is preserved. `clear all` removes both `~/.csp/index/` and `~/.csp/savings.jsonl` as two independent actions.

`clear orphans` walks `~/.csp/index/` and removes two kinds of entries: those whose recorded local source path no longer exists (for example, a repo you deleted or moved), and those stored under a cache key csp no longer computes for their source, reported as "stale key" (for example, entries left behind when an upgrade changed how symlinked paths or git URLs are keyed; the source is re-indexed under its new key, and the old copy is never read again). The stale-key check never removes the entry under a source's current key, and it keeps any entry whose key it can't recompute with certainty: one written in the current index format before csp recorded its key inputs, one written by a newer csp, or one whose source can't be resolved right now. An index built from a git URL is never treated as gone, only as stale-keyed, and a source that merely cannot be read right now (for example, a permission error) is left alone. A source on an unmounted or unplugged volume is indistinguishable from a deleted one and is swept — remount it before running `clear orphans`. `clear orphans` is a separate choice — `clear all` does not run it.

Explicit index paths written with `csp index -o <path>` are not part of the auto-cache, so `clear` never touches them — delete those directories yourself.

</details>

<details>
<summary>Library usage</summary>

`csp` is usable as a library two ways: the **Rust crate**, or a **JavaScript/TypeScript SDK** (`@pleaseai/csp-sdk`) that binds the same core natively via napi-rs.

**Rust** — published on crates.io as [**`code-search-please`**](https://crates.io/crates/code-search-please) (the short name `csp` was already taken). The library name stays `csp`, so you depend on `code-search-please` but still write `use csp::...`. It exposes `CspIndex` with `from_path` / `from_git` / `search` / `find_related` / `definitions` / `neighbors` / `impact`, plus the `ContentType` enum and the ranking pipeline.

The crate ships the `csp` CLI too (behind the default-on `cli` feature). As a **library** dependency, disable default features to skip the CLI stack (`clap` / `tokio` / `rmcp`):

```toml
[dependencies]
code-search-please = { version = "0.1", default-features = false }
```

```rust
use std::path::Path;
use csp::indexing::index::{CspIndex, LoadOptions, QueryOptions};

// Index a local directory and search it
let index = CspIndex::from_path(Path::new("./my-project"), &LoadOptions::default())?;
let results = index.search("save model to disk", &QueryOptions { top_k: Some(3), ..Default::default() });

for r in &results {
    println!("{}:{}-{}", r.chunk.file_path, r.chunk.start_line, r.chunk.end_line);
}
```

`CspIndex::definitions(name)`, `neighbors(&SymbolTarget, limit)` and `impact(&SymbolTarget, &ImpactOptions)` answer the graph queries from the same index and return serializable structs (`csp::graph::DefResult`, `NeighborsResult`, `ImpactResult`). A `SymbolTarget` is `Name(String)` or `Location { file_path, line }`. `neighbors` and `impact` return `Err` with a message naming the range when an option is out of range. The `@pleaseai/csp-sdk` bindings expose the same three queries (sync), with camelCase fields; a target is `{ name }` or `{ filePath, line }`, and `impact` takes `{ depth, minConfidence, limit }`.

`CspIndex::from_path_incremental(path, &options, index_dir)` builds the same index but reuses the unchanged files of one saved in `index_dir` with `save`. A file that was split by lines only because its grammar couldn't be loaded is re-chunked once that grammar loads. When `index_dir` holds no index, or one built with other settings, it builds in full.

**JavaScript / TypeScript** — [`@pleaseai/csp-sdk`](https://www.npmjs.com/package/@pleaseai/csp-sdk) is a native (napi-rs) addon that runs the same Rust search engine **in-process** — no subprocess, no JSON round-trip. The build entrypoints are async; the per-query calls are sync.

```ts
import { ContentType, CspIndex } from '@pleaseai/csp-sdk'

const index = await CspIndex.fromPath('./my-project', { content: [ContentType.Code] })
const results = index.search('save model to disk', { topK: 3 })

for (const { chunk, score } of results) {
  console.log(score.toFixed(3), chunk.location) // e.g. 0.871 src/index.ts:42-58
}

// Save it, and later rebuild reusing the files that haven't changed
index.save('./.csp-index')
const updated = await CspIndex.fromPath('./my-project', { content: [ContentType.Code], indexDir: './.csp-index' })
updated.save('./.csp-index')
```

`indexDir` is only read: an index there that was built with other settings is ignored and the index is built in full, and nothing is written until you call `save`. `fromGit` rejects `indexDir`.

> The two npm packages are distinct: **`@pleaseai/csp`** ships the `csp` **CLI + MCP server** behind a launcher (it does not expose a JS API), while **`@pleaseai/csp-sdk`** is the in-process **library** SDK. Both are built from the one Rust core; the crate is on crates.io as [`code-search-please`](https://crates.io/crates/code-search-please) with library name `csp`.

</details>

## How it works

`csp` splits each file into code-aware chunks using [tree-sitter](https://tree-sitter.github.io/), then scores every query against the chunks with two complementary retrievers: static [Model2Vec](https://github.com/MinishLab/model2vec) embeddings using the code-specialized [`blink-code-16M-int8`](https://huggingface.co/minishlab/blink-code-16M-int8) model for semantic similarity, and the [Shimmer](https://huggingface.co/minishlab/shimmer) learned sparse model for lexical matches on identifiers and API names (BM25 when Shimmer can't be loaded). The two score lists are fused with Reciprocal Rank Fusion (RRF).

After fusing, results are reranked with a set of code-aware signals:

<details>
<summary><b>Ranking signals</b></summary>

- **Adaptive weighting.** Symbol-like queries (`Foo::bar`, `_private`, `getUserById`) get more lexical weight, while natural-language queries stay balanced between semantic and lexical retrievers.
- **Definition boosts.** A chunk that defines the queried symbol (a `class`, `function`, `interface`, etc.) is ranked above chunks that merely reference it.
- **Identifier stems.** Query tokens are stemmed and matched against identifier stems in a chunk, giving an additional weight to chunks that contain them. For example, querying `parse config` boosts chunks containing `parseConfig`, `ConfigParser`, or `config_parser`.
- **File coherence.** When multiple chunks from the same file match the query, the file is boosted so the top result reflects broad file-level relevance rather than a single out-of-context chunk.
- **Noise penalties.** Test files, `compat/`/`legacy/` shims, example code, and `.d.ts` declaration stubs are down-ranked so canonical implementations surface first.

</details>

Because the embedding model is static with no transformer forward pass at query time, all of this runs in milliseconds on CPU.

## Development

The library and `csp` binary are a Cargo workspace (`crates/csp` holds both the library and the `csp` binary, which sits behind the default-on `cli` feature):

```bash
cargo build --release          # build the csp binary
cargo test --workspace         # run tests
cargo fmt --all                # format
cargo clippy --all-targets --all-features -- -D warnings   # lint
```

Ranking changes are gated on a retrieval-quality benchmark: NDCG@10 over semble's 1,251 annotated queries in 63 pinned repositories. `mise run bench:quality` fetches the corpus into `~/.csp/bench` and scores the current ranking (baseline 0.8500). See [`benchmarks/README.md`](benchmarks/README.md).

## Credits

`csp` is a Rust port of [Semble](https://github.com/MinishLab/semble) by [Thomas van Dongen](https://github.com/Pringled) and [Stéphan Tulkens](https://github.com/stephantul) at [MinishLab](https://github.com/MinishLab). The algorithm, ranking signals, and overall architecture are theirs; this project simply brings them to Rust.

If you use the underlying ideas in your research, please cite the original Semble paper:

```bibtex
@software{minishlab2026semble,
  author       = {{van Dongen}, Thomas and Stephan Tulkens},
  title        = {Semble: Fast and Accurate Code Search for Agents},
  year         = {2026},
  publisher    = {Zenodo},
  doi          = {10.5281/zenodo.19785932},
  url          = {https://github.com/MinishLab/semble},
  license      = {MIT}
}
```

## License

[MIT](./LICENSE) © [Minsu Lee](https://github.com/amondnet)

`csp` is a derivative work of [MinishLab/semble](https://github.com/MinishLab/semble), which is also MIT-licensed.
