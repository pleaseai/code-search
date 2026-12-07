import pleaseai from '@pleaseai/eslint-config'

export default pleaseai({
  typescript: {
    tsconfigPath: 'tsconfig.json',
  },
  ignores: [
    'dist',
    'node_modules',
    '.csp',
    // Rust build artifacts.
    'target',
    // Rust manifests are governed by `cargo fmt` / the Rust toolchain, not
    // eslint's JS-project TOML style rules (which conflict with Cargo conventions).
    'Cargo.toml',
    'Cargo.lock',
    'crates/**',
    // The csp-bench crate: Rust (cargo fmt) plus semble's annotations and
    // repos.json, vendored verbatim and never reformatted.
    'benchmarks/**',
    'rust-toolchain.toml',
    'rustfmt.toml',
    // Only the generated npm platform-package output is excluded; the
    // hand-written launcher + generator under npm/ stay linted.
    'npm/dist',
    // The Nimbus docs site is its own Astro package with its own gate
    // (`astro check` + `nimbus-docs lint`). Its files are scaffold-owned and
    // kept in the upstream template's style so `nimbus-docs diff` stays clean.
    'docs/**',
  ],
}, {
  // Relax a handful of type-aware rules for test files, where common testing
  // patterns legitimately trip them:
  //   - await-thenable: bun's `expect(...).rejects.toThrow()` is typed as
  //     returning a non-Promise, so the (correct) `await` is flagged.
  //   - no-require-imports: tests use typed `require(...) as typeof import(...)`
  //     to pull modules in mid-test (e.g. after filesystem/env setup).
  //   - unbound-method: tests capture `Class.staticMethod` to restore it after
  //     monkey-patching — wrapping in an arrow would break the save/restore.
  //   - no-template-curly-in-string: fixtures embed literal source code (e.g.
  //     `return \`hi ${name}\``) that is data, not a template expression.
  files: ['**/*.test.ts'],
  rules: {
    'ts/await-thenable': 'off',
    'ts/no-require-imports': 'off',
    'ts/unbound-method': 'off',
    'no-template-curly-in-string': 'off',
  },
})
