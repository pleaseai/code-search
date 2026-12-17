//! Import resolution by path suffix (#132): an import specifier names an
//! indexed file when, once normalized to `/`-separated segments, it is a
//! suffix of that file's path without its extension. Unresolved imports are
//! dropped (and counted).

use std::collections::{HashMap, HashSet};

/// File names that stand for their directory: `pkg/__init__.py` is module
/// `pkg`, `lib/index.js` is `lib`, and `src/a/mod.rs` (or a crate root
/// `lib.rs` / `main.rs`) is `src/a`.
const DIRECTORY_FILES: [(&str, &[&str]); 5] = [
    ("__init__", &["py"]),
    ("index", &["js", "jsx", "mjs", "cjs", "ts", "tsx"]),
    ("mod", &["rs"]),
    ("lib", &["rs"]),
    ("main", &["rs"]),
];

/// `path` with `/` separators. Only Windows paths use `\\` as a separator;
/// on other platforms it is an ordinary file-name character.
fn slashed(path: &str) -> String {
    if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_string()
    }
}

/// Files looked up by one kind of key: exactly, or as a `/`-separated suffix.
#[derive(Default)]
struct KeyIndex {
    /// Key → files.
    by_key: HashMap<String, Vec<u32>>,
    /// Last key segment → keys ending with it, for suffix lookup.
    by_last: HashMap<String, Vec<(String, u32)>>,
}

impl KeyIndex {
    fn insert(&mut self, key: String, index: u32) {
        self.by_key.entry(key.clone()).or_default().push(index);
        self.by_last
            .entry(last_segment(&key).to_string())
            .or_default()
            .push((key, index));
    }

    fn exact(&self, key: &str) -> Vec<u32> {
        self.by_key.get(key).cloned().unwrap_or_default()
    }

    /// Files whose key equals `key` or ends with `/{key}`.
    fn suffix(&self, key: &str) -> Vec<u32> {
        let Some(candidates) = self.by_last.get(last_segment(key)) else {
            return Vec::new();
        };
        let tail = format!("/{key}");
        let mut found: Vec<u32> = candidates
            .iter()
            .filter(|(k, _)| k == key || k.ends_with(&tail))
            .map(|(_, index)| *index)
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }
}

/// Index of the files one partition holds, by full path and by module path.
pub(super) struct ModuleIndex {
    /// Full paths, so a file-path import that names an existing file
    /// (`./a.js`, `fmt/core.h`) resolves to that file alone.
    paths: KeyIndex,
    /// Module keys (path without extension, directory files folded).
    modules: KeyIndex,
    /// Parent directories, for package wildcard imports (`com.a.*`).
    packages: KeyIndex,
}

fn strip_extension(path: &str) -> &str {
    let name_start = path.rfind('/').map_or(0, |i| i + 1);
    match path[name_start..].rfind('.') {
        Some(dot) if dot > 0 => &path[..name_start + dot],
        _ => path,
    }
}

/// The module key of an indexed file path: without its extension, and
/// without a trailing directory file name (`a/mod.rs` → `a`).
pub(super) fn module_key(path: &str) -> String {
    let path = slashed(path);
    let stem = strip_extension(&path);
    let extension = path.get(stem.len() + 1..).unwrap_or("");
    for (name, extensions) in DIRECTORY_FILES {
        if !extensions.contains(&extension) {
            continue;
        }
        if let Some(parent) = stem.strip_suffix(name) {
            if parent.is_empty() || parent.ends_with('/') {
                return parent.trim_end_matches('/').to_string();
            }
        }
    }
    stem.to_string()
}

fn last_segment(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

impl ModuleIndex {
    pub(super) fn new<'a>(files: impl Iterator<Item = (u32, &'a str)>) -> Self {
        let mut paths = KeyIndex::default();
        let mut modules = KeyIndex::default();
        let mut packages = KeyIndex::default();
        for (index, path) in files {
            let path = slashed(path);
            packages.insert(parent_dir(&path).to_string(), index);
            modules.insert(module_key(&path), index);
            paths.insert(path, index);
        }
        Self {
            paths,
            modules,
            packages,
        }
    }

    /// The files `spec`, imported by the file at `importer`, names. A file
    /// named by its full path wins over module keys.
    pub(super) fn resolve(&self, spec: &str, importer: &str) -> Vec<u32> {
        let Some(normalized) = normalize(spec, importer) else {
            return Vec::new();
        };
        match normalized {
            Normalized::Exact(key) => {
                let found = self.paths.exact(&key);
                if !found.is_empty() {
                    return found;
                }
                let found = self.modules.exact(&key);
                if !found.is_empty() {
                    return found;
                }
                self.typescript_source(&key, |k| self.paths.exact(k))
            }
            Normalized::Suffix(key) => {
                for found in [self.paths.suffix(&key), self.modules.suffix(&key)] {
                    if !found.is_empty() {
                        return found;
                    }
                }
                let found = self.typescript_source(&key, |k| self.paths.suffix(k));
                if !found.is_empty() {
                    return found;
                }
                // `pkg.module.Item` or `crate::a::item` may name an item
                // inside a module file: retry without the last segment.
                match key.rsplit_once('/') {
                    Some((module, _)) if !module.is_empty() => self.modules.suffix(module),
                    _ => Vec::new(),
                }
            }
            // A wildcard names a module's items or, failing that, every file
            // of a package directory.
            Normalized::Package(key) => {
                let found = self.modules.suffix(&key);
                if found.is_empty() {
                    self.packages.suffix(&key)
                } else {
                    found
                }
            }
        }
    }
}

impl ModuleIndex {
    /// TypeScript imports name the emitted JavaScript (`./worker.js` for
    /// `worker.ts`): when no file has that name, try its TypeScript source.
    fn typescript_source(&self, key: &str, lookup: impl Fn(&str) -> Vec<u32>) -> Vec<u32> {
        const SOURCES: [(&str, &[&str]); 4] = [
            (".js", &[".ts", ".tsx", ".d.ts"]),
            (".jsx", &[".ts", ".tsx", ".d.ts"]),
            (".mjs", &[".mts", ".d.mts"]),
            (".cjs", &[".cts", ".d.cts"]),
        ];
        for (js, sources) in SOURCES {
            if let Some(stem) = key.strip_suffix(js) {
                for source in sources {
                    let found = lookup(&format!("{stem}{source}"));
                    if !found.is_empty() {
                        return found;
                    }
                }
            }
        }
        Vec::new()
    }
}

enum Normalized {
    /// A relative import resolved against the importer's directory.
    Exact(String),
    /// A module path matched as a suffix of indexed module keys.
    Suffix(String),
    /// A wildcard import (`com.a.*`, `a.b._`) of a module or package.
    Package(String),
}

/// Join `relative` (segments possibly starting with `..`) onto `dir`.
fn join(dir: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn parent_dir(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// Normalize an import specifier to a module key, or `None` when it names
/// nothing indexable.
fn normalize(spec: &str, importer: &str) -> Option<Normalized> {
    let importer = slashed(importer);
    let mut spec = spec.trim().trim_end_matches(';').trim();
    spec = spec.trim_matches(['"', '\'', '<', '>', '`']).trim();
    for prefix in ["import ", "static "] {
        spec = spec.strip_prefix(prefix).unwrap_or(spec).trim();
    }
    // Drop selector groups and globs: `a::{b, c}`, `a.{B, C}`, `a.*`, `a::*`,
    // Scala's `a._`.
    let spec = spec.split('{').next().unwrap_or(spec).trim();
    // Python `from . import x` / `from .. import x`: the package itself.
    if !spec.is_empty() && spec.chars().all(|c| c == '.') {
        let mut dir = parent_dir(&importer).to_string();
        for _ in 1..spec.len() {
            dir = parent_dir(&dir).to_string();
        }
        return (!dir.is_empty()).then_some(Normalized::Exact(dir));
    }
    let unglobbed = spec
        .strip_suffix('*')
        .or_else(|| spec.strip_suffix("._"))
        .unwrap_or(spec);
    let glob = unglobbed.len() < spec.len();
    let spec = unglobbed.trim_end_matches([':', '.', '/']).trim();
    if spec.is_empty() {
        return None;
    }
    // Paths with a separator are file paths, kept as written: with an
    // extension they match a file's full path (`./a.service.ts`, `fmt/core.h`),
    // without one its module key (`./a.service`, `../c`).
    if spec.starts_with("./") || spec.starts_with("../") {
        let dir = parent_dir(&importer);
        return join(dir, spec).map(Normalized::Exact);
    }
    if spec.contains('/') {
        return Some(Normalized::Suffix(spec.trim_start_matches('/').to_string()));
    }
    // Python relative imports: one leading dot per package level.
    if spec.starts_with('.') {
        let dots = spec.chars().take_while(|c| *c == '.').count();
        let mut dir = parent_dir(&importer).to_string();
        for _ in 1..dots {
            dir = parent_dir(&dir).to_string();
        }
        let rest = spec[dots..].replace('.', "/");
        return join(&dir, &rest).map(Normalized::Exact);
    }
    // Rust paths: `crate::`, `self::`, `super::` and `mod` names, relative
    // to the importer's own module (`src/a/b.rs` is module `src/a/b`).
    if spec.contains("::") || importer.ends_with(".rs") {
        let mut segments: Vec<&str> = spec.split("::").filter(|s| !s.is_empty()).collect();
        let mut dir = module_key(&importer);
        let relative = matches!(segments.first(), Some(&"self") | Some(&"super"));
        while let Some(&first) = segments.first() {
            match first {
                "crate" | "self" => {
                    segments.remove(0);
                }
                "super" => {
                    dir = parent_dir(&dir).to_string();
                    segments.remove(0);
                }
                _ => break,
            }
        }
        if segments.is_empty() {
            return None;
        }
        let rest = segments.join("/");
        if relative || !spec.contains("::") {
            // `mod f;` and `self::`/`super::` paths sit next to the importer.
            return join(&dir, &rest).map(Normalized::Exact);
        }
        return Some(Normalized::Suffix(rest));
    }
    // Dotted module paths: `a.b.c`, `com.x.Y`, `Plug.Conn` (Elixir modules
    // live at their snake_case path, `lib/plug/conn.ex`).
    let elixir = importer.ends_with(".ex") || importer.ends_with(".exs");
    let key = spec
        .split('.')
        .map(|segment| {
            if elixir {
                snake_case(segment)
            } else {
                segment.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("/");
    Some(if glob {
        Normalized::Package(key)
    } else {
        Normalized::Suffix(key)
    })
}

/// Elixir's `Macro.underscore` for one alias segment: `HTTPClient` →
/// `http_client`, `Conn` → `conn`.
fn snake_case(segment: &str) -> String {
    let chars: Vec<char> = segment.chars().collect();
    let mut out = String::with_capacity(segment.len() + 4);
    for (i, &c) in chars.iter().enumerate() {
        if c.is_uppercase() && i > 0 {
            let previous = chars[i - 1];
            let next_is_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if previous.is_lowercase()
                || previous.is_ascii_digit()
                || (previous.is_uppercase() && next_is_lower)
            {
                out.push('_');
            }
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// Resolve every import of one file, returning the distinct imported files
/// other than the file itself, plus how many specifiers matched nothing.
pub(super) fn resolve_imports(
    index: &ModuleIndex,
    importer: (u32, &str),
    specs: &[String],
) -> (HashSet<u32>, usize) {
    let mut imported = HashSet::new();
    let mut unresolved = 0;
    for spec in specs {
        let found = index.resolve(spec, importer.1);
        if found.is_empty() {
            unresolved += 1;
        }
        imported.extend(found.into_iter().filter(|&f| f != importer.0));
    }
    (imported, unresolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(paths: &[&'static str]) -> ModuleIndex {
        ModuleIndex::new(paths.iter().enumerate().map(|(i, p)| (i as u32, *p)))
    }

    #[test]
    fn module_keys_drop_extensions_and_directory_stems() {
        assert_eq!(module_key("src/a/b.py"), "src/a/b");
        assert_eq!(module_key("src/pkg/__init__.py"), "src/pkg");
        assert_eq!(module_key("src/a/mod.rs"), "src/a");
        assert_eq!(module_key("lib/index.js"), "lib");
        assert_eq!(module_key("src/lib.rs"), "src");
        assert_eq!(module_key("src/main.rs"), "src");
        assert_eq!(module_key("pkg/mod.py"), "pkg/mod");
        assert_eq!(module_key("Makefile"), "Makefile");
    }

    #[test]
    fn dotted_and_slashed_specifiers_match_by_suffix() {
        let ix = index(&[
            "src/flask/app.py",
            "src/flask/__init__.py",
            "include/fmt/core.h",
        ]);
        assert_eq!(ix.resolve("flask.app", "x.py"), vec![0]);
        assert_eq!(ix.resolve("flask", "x.py"), vec![1]);
        assert_eq!(ix.resolve("\"fmt/core.h\"", "src/a.cc"), vec![2]);
        // An item import falls back to its module.
        assert_eq!(ix.resolve("flask.app.Flask", "x.py"), vec![0]);
        assert!(ix.resolve("os.path", "x.py").is_empty());
    }

    #[test]
    fn relative_specifiers_resolve_against_the_importer() {
        let ix = index(&["src/a/b.js", "src/c.ts", "pkg/sub/mod.py", "pkg/util.py"]);
        assert_eq!(ix.resolve("./b.js", "src/a/x.js"), vec![0]);
        assert_eq!(ix.resolve("../c", "src/a/x.js"), vec![1]);
        assert_eq!(ix.resolve(".mod", "pkg/sub/x.py"), vec![2]);
        assert_eq!(ix.resolve(".", "pkg/sub/x.py"), Vec::<u32>::new());
        assert_eq!(ix.resolve("..util", "pkg/sub/x.py"), vec![3]);
        assert!(ix.resolve("../../../../x", "src/a/x.js").is_empty());
        // `from . import x` names the importer's own package.
        let pkg = index(&["pkg/__init__.py", "pkg/sub/__init__.py", "pkg/sub/x.py"]);
        assert_eq!(pkg.resolve(".", "pkg/sub/x.py"), vec![1]);
        assert_eq!(pkg.resolve("..", "pkg/sub/x.py"), vec![0]);
    }

    #[test]
    fn wildcards_name_a_module_or_a_package_and_keep_underscores() {
        let ix = index(&[
            "src/main/java/com/a/B.java",
            "src/main/java/com/a/C.java",
            "src/cats/data/Kleisli.scala",
            "src/util_.py",
        ]);
        assert_eq!(ix.resolve("import com.a.*;", "x/D.java"), vec![0, 1]);
        assert_eq!(ix.resolve("import static com.a.B.*;", "x/D.java"), vec![0]);
        assert_eq!(ix.resolve("cats.data._", "x/O.scala"), vec![2]);
        // A trailing underscore is part of the name, not a wildcard.
        assert_eq!(ix.resolve("util_", "x.py"), vec![3]);
    }

    #[test]
    fn elixir_aliases_match_snake_case_paths() {
        assert_eq!(snake_case("HTTPClient"), "http_client");
        assert_eq!(snake_case("Conn"), "conn");
        let ix = index(&["lib/plug/conn.ex", "lib/my_app/http_client.ex"]);
        assert_eq!(ix.resolve("Plug.Conn", "lib/x.ex"), vec![0]);
        assert_eq!(ix.resolve("MyApp.HTTPClient", "test/y.exs"), vec![1]);
    }

    #[test]
    fn file_path_imports_keep_dotted_stems_and_their_extension() {
        let ix = index(&[
            "src/foo.service.ts",
            "src/foo.ts",
            "src/index.ts",
            "src/config.ts",
            "include/fmt/core.h",
            "include/fmt/core.h.in",
        ]);
        assert_eq!(ix.resolve("./foo.service.ts", "src/main.ts"), vec![0]);
        assert_eq!(ix.resolve("./foo.service", "src/main.ts"), vec![0]);
        assert_eq!(ix.resolve("./index.ts", "src/main.ts"), vec![2]);
        assert_eq!(ix.resolve("\"fmt/core.h\"", "src/a.cc"), vec![4]);
        // A named file wins over a longer name whose module key matches.
        let js = index(&["src/foo.js", "src/foo.js.ts"]);
        assert_eq!(js.resolve("./foo.js", "src/main.ts"), vec![0]);
        // A `.js` specifier names its TypeScript source when no `.js` exists.
        let ts = index(&[
            "src/worker.ts",
            "src/esm.mts",
            "src/view.tsx",
            "src/types.d.ts",
        ]);
        assert_eq!(ts.resolve("./worker.js", "src/main.ts"), vec![0]);
        assert_eq!(ts.resolve("./esm.mjs", "src/main.ts"), vec![1]);
        assert_eq!(ts.resolve("./view.js", "src/main.ts"), vec![2]);
        // `.jsx` follows the same order as `.js`: `.ts`, `.tsx`, `.d.ts`.
        assert_eq!(ts.resolve("./worker.jsx", "src/main.ts"), vec![0]);
        assert_eq!(ts.resolve("./view.jsx", "src/main.ts"), vec![2]);
        assert_eq!(ts.resolve("./types.jsx", "src/main.ts"), vec![3]);
        assert_eq!(ts.resolve("src/worker.js", "x.ts"), vec![0]);
        // An unindexed dotted file does not fall back to its prefix.
        assert!(ix.resolve("./config.local", "src/main.ts").is_empty());
    }

    #[test]
    fn rust_paths_resolve_crate_super_and_mod() {
        let ix = index(&[
            "src/routing/mod.rs",
            "src/routing/route.rs",
            "src/extract.rs",
        ]);
        assert_eq!(
            ix.resolve("crate::routing::route::Route", "src/lib.rs"),
            vec![1]
        );
        assert_eq!(ix.resolve("super::route", "src/routing/x.rs"), vec![1]);
        assert_eq!(ix.resolve("route", "src/routing/mod.rs"), vec![1]);
        // A binary's crate root declares modules next to it.
        assert_eq!(ix.resolve("extract", "src/main.rs"), vec![2]);
        assert_eq!(
            ix.resolve("crate::extract::{State, Json}", "src/lib.rs"),
            vec![2]
        );
    }

    #[test]
    fn import_resolution_skips_self_and_counts_misses() {
        let ix = index(&["a.py", "b.py"]);
        let (found, missing) =
            resolve_imports(&ix, (0, "a.py"), &["a".into(), "b".into(), "zzz".into()]);
        assert_eq!(found, HashSet::from([1]));
        assert_eq!(missing, 1);
    }
}
