# Project Workflow

> Defines the development workflow conventions for the project.
> Referenced by `/please:implement`.

## Guiding Principles

1. **The Plan is the Source of Truth**: All work is tracked in the track's `plan.md`
2. **The Tech Stack is Deliberate**: Changes to the tech stack must be documented in `tech-stack.md` before implementation
3. **Test-Driven Development**: Write tests before implementing functionality
4. **High Code Coverage**: Aim for >80% code coverage for new code
5. **Non-Interactive & CI-Aware**: Prefer non-interactive commands. Use `CI=true` for watch-mode tools

## Task Workflow

All tasks follow a strict lifecycle within `/please:implement`:

### Standard Task Lifecycle

1. **Select Task**: Choose the next available task from `plan.md`
2. **Mark In Progress**: Update task status from `[ ]` to `[~]`
3. **Write Failing Tests (Red Phase)**:
   - Create test file for the feature or bug fix
   - Write unit tests defining expected behavior
   - Run tests and confirm they fail as expected
4. **Implement to Pass Tests (Green Phase)**:
   - Write minimum code to make failing tests pass
   - Run test suite and confirm all tests pass
5. **Refactor (Optional)**:
   - Improve clarity, remove duplication, enhance performance
   - Rerun tests to ensure they still pass
6. **Verify Coverage**: Run coverage reports. Target: >80% for new code
7. **Document Deviations**: If implementation differs from tech stack, update `tech-stack.md` first
8. **Commit**: Stage and commit with conventional commit message
9. **Update Progress**: Mark the task as completed in `## Progress` with a timestamp

### Phase Completion Protocol

Executed when all tasks in a phase are complete:

1. **Verify Test Coverage**: Identify all files changed in the phase, ensure test coverage
2. **Run Full Test Suite**: Execute all tests, debug failures (max 2 fix attempts)
3. **Manual Verification Plan**: Generate step-by-step verification instructions for the user
4. **User Confirmation**: Wait for explicit user approval before proceeding
5. **Create Checkpoint**: Commit with message `chore(checkpoint): complete phase {name}`
6. **Update Plan**: Mark phase as complete in `plan.md`

## Quality Gates

Before marking any task complete:

- [ ] All tests pass (`cargo test --workspace`)
- [ ] Code coverage meets requirements (>80%)
- [ ] Code follows project style guidelines (`cargo fmt --all` and `cargo clippy --all-targets --all-features -- -D warnings`; `bun run lint` for `npm/` JS and the repo's JSON, YAML, TOML, and Markdown)
- [ ] No type errors (`cargo clippy` above; `bun run typecheck` for the root TS configs)
- [ ] No security vulnerabilities introduced
- [ ] Documentation updated if needed (especially README + README.ko)

## Development Commands

### Setup

```bash
mise install             # node, bun, hk (installs the git hooks), mbx; the Rust channel comes from rust-toolchain.toml
bun install              # JS tooling for lint/typecheck (uses bun.lock)
```

### Daily Development

```bash
cargo build --release                                  # → target/release/csp
cargo run -p code-search-please -- search "query" .    # run the CLI from sources
```

### Testing

```bash
cargo test --workspace                       # full test suite
cargo test -p code-search-please <filter>    # tests whose name matches <filter>
cargo test --workspace -- --ignored          # network-gated tests: grammar downloads (ADR-0004) and Hugging Face model downloads
cargo llvm-cov --workspace --all-features    # coverage report (needs cargo-llvm-cov; CI runs it in sonar.yml)
```

### Before Committing

```bash
cargo fmt --all
cargo clippy --all-targets --all-features -- -D warnings
cargo test --workspace
bun run lint          # eslint . --cache (npm/ JS, JSON, YAML, TOML, Markdown)
bun run typecheck     # tsc --noEmit
```

`mise run check` runs all of the above in one step (with `cargo fmt --all --check`).

## Testing Requirements

### Unit Testing

- Tests live next to the code: a `#[cfg(test)]` module in the source file, or a sibling `*_tests.rs` / `tests.rs` file under `crates/csp/src/`
- Keep the default suite offline: build fixture repos in temp dirs (`tempfile`) and mark tests that need the network `#[ignore]`
- Test both success and failure cases

### Integration Testing

- Index → search round-trip tests on small fixture repos
- MCP server tests: tool parameter schemas and handlers (`crates/csp/src/bin/csp/mcp_server_tests.rs`; the `csp mcp --http` end-to-end test in `mcp_http.rs`)
- CLI tests: subcommand dispatch and option handling (`crates/csp/src/bin/csp/*_tests.rs`)
- SDK tests: `node --test` against the built addon (`crates/csp-node/__test__/`)

## Commit Guidelines

Follow the conventional commits convention. See `Skill("standards:commit-convention")` for details.

### Types

- `feat`: New feature
- `fix`: Bug fix
- `docs`: Documentation only
- `style`: Formatting changes
- `refactor`: Code change without behavior change
- `test`: Adding or updating tests
- `chore`: Maintenance tasks

### Project-specific guidance

- When porting an upstream `semble` module, the commit subject must name it: `feat(chunking): port src/semble/chunking/core.py to Rust`.
- Public API renames (anything in the README's library / CLI / MCP sections) must update both `README.md` and `README.ko.md` in the same commit.

## Stacked PR Workflow

This project uses **graphite-based stacked PRs** (`workflow.stacked_pr.enabled: true` in `config.yml`).

- Track branches follow `tracks/{track_id}` (single-phase) or `tracks/{track_id}/phase-N-{slug}` (multi-phase, auto-split from `plan.md` `### Phase N:` headings).
- `/please:new-track` creates the branch + Draft PR via `gt create` + `gt submit`.
- `/please:implement` extends the stack per phase when `split_phases: true`.
- `/please:finalize` runs `gt submit --stack --publish` + `gt sync` to propagate landed merges down the stack.
- Run `gt init` once locally (with `--trunk main`) before first track work if Graphite is not yet initialized in this repo.

## Definition of Done

A task is complete when:

1. All code implemented to specification
2. Unit tests written and passing
3. Code coverage meets project requirements (>80%)
4. Code passes the Rust gate (`cargo fmt`, `cargo clippy`, `cargo test --workspace`) and `bun run lint` / `bun run typecheck`
5. Progress updated in `plan.md`
6. Changes committed with proper conventional message
7. README + README.ko updated if the public API surface changed
