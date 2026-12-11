# Product Guide — `@pleaseai/csp`

> Stable product context. Reviewed and revised when scope or audience changes.

## Vision

`csp` (Code Search Please) gives AI coding agents instant, token-efficient access to any codebase through natural-language or symbol queries. It returns the precise code snippets the agent needs in milliseconds, on CPU, without API keys or external services — replacing the grep + read loop that dominates agent context windows today.

`csp` is a Rust port of [MinishLab/semble](https://github.com/MinishLab/semble), bringing the same hybrid (dense + sparse) code-search experience to any toolchain without a Python runtime. It ships as a standalone `csp` binary (Homebrew `brew install pleaseai/tap/csp`, `cargo install code-search-please`, or the `bunx @pleaseai/csp` npm launcher, which execs the native binary) and as `@pleaseai/csp-sdk`, a napi-rs native addon that exposes the same Rust core in-process to Node.js.

## Target Users

| User | What they need |
|------|----------------|
| **AI coding agents** (Claude Code, Cursor, Codex, OpenCode, Copilot CLI, Gemini CLI, Zed, VS Code, Kiro, Windsurf) | An MCP server that takes a natural-language query and returns ranked code snippets — no grep, no full-file reads. |
| **Developers writing agent harnesses / sub-agents** | A library API (`CspIndex.fromPath`, `.search`, `.findRelated`) to embed code search into custom flows. |
| **Developers writing scripts and CI tooling** | A standalone CLI (`csp search`, `csp index`, `csp find-related`) callable from any shell or pipeline. |
| **Open-source authors maintaining JS/TS-first projects** | A drop-in equivalent of `semble` that fits a Bun/Node toolchain (no Python or `uv` requirement). |

## Goals (success criteria)

1. **Token efficiency parity with semble**: ~98% fewer tokens than `grep + read` at equivalent recall.
2. **End-to-end latency under a second** for typical repos: indexing well under 1s, queries in single-digit ms.
3. **Zero external dependencies at runtime**: no API keys, no GPU, no remote inference. CPU-only via static Model2Vec embeddings.
4. **API surface compatibility with the published README** so MCP configs, AGENTS.md snippets, and library code shown to users work as documented from day one of the first feature-complete release.
5. **No language runtime for the standalone binary**: Homebrew and `cargo install` give a self-contained native binary. The `bunx @pleaseai/csp` npm launcher needs Node to install; its postinstall copies the platform binary over the JS shim so calls skip Node, except on Windows or when postinstall is skipped, where the shim spawns the binary. The `@pleaseai/csp-sdk` addon runs in-process on Node.js 22+.

## Non-goals

- **Custom embedding models / training**: `csp` ships the upstream `blink-code-16M-int8` static model; it is not a platform for arbitrary embedding pipelines.
- **A general-purpose vector database**: scope is in-process code search for a single repo (local or git URL), not multi-tenant retrieval.
- **Replacing grep**: grep remains the right tool for exhaustive literal matches; `csp` is the right tool for semantic / symbol / NL queries.
- **GPU acceleration**: ruled out — CPU-only is a feature, not a limitation to overcome.
- **GUI / web app**: CLI + MCP + library only.

## Constraints

- **Derivative work**: `csp` is MIT, derived from MIT-licensed `MinishLab/semble`. Algorithmic decisions and default parameters follow the upstream unless there is a clear reason to diverge — divergence must be recorded as an ADR. The current defaults are tracked in [CLAUDE.md](../../../CLAUDE.md) "Conventions to preserve from semble" and the constants table in [semble.md §5](../references/semble.md#5-load-bearing-constants-semble-vs-rust-port); they are not repeated here.
- **README is the public contract**: `README.md` and `README.ko.md` document the intended MCP commands, CLI flags, library symbols, and stats path (`~/.csp/savings.jsonl`). Renames or signature changes require updating both READMEs in the same change.
- **Bilingual documentation**: every user-facing doc that exists in English must exist in Korean (or vice versa). README pair is the canonical example.
- **Algorithmic ports must read the original Python source**, not summaries or memory. Use `ask src github:MinishLab/semble@main` to fetch the upstream and read it before writing the Rust port.

## Out-of-scope (for now, may revisit)

- IDE plugins beyond MCP integration.
- Multi-repo / monorepo-aware indexing where a single index spans multiple roots.
- Persistent server mode beyond the MCP session lifetime.
- Telemetry / analytics beyond local `~/.csp/savings.jsonl`.
