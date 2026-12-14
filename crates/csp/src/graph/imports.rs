//! Import resolution by path suffix (#132): an import specifier names an
//! indexed file when, once normalized to `/`-separated segments, it is a
//! suffix of that file's path without its extension. Unresolved imports are
//! dropped (and counted).

use std::collections::{HashMap, HashSet};

/// File names that stand for their directory: `pkg/__init__.py` is module
/// `pkg`, `lib/index.js` is `lib`, and `src/a/mod.rs` (or a crate root
/// `lib.rs` / `main.rs`) is `src/a`.
const DIRECTORY_FILES: [(&str, &[&str]); 4] = [
    ("__init__", &["py"]),
    ("index", &["js", "jsx", "mjs", "cjs", "ts", "tsx"]),
    ("mod", &["rs"]),
    ("lib", &["rs"]),
];

/// Index of the files one partition holds, by module path.
pub(super) struct ModuleIndex {
    /// Module key (path without extension, directory files folded) → files.
    by_key: HashMap<String, Vec<u32>>,
    /// Last key segment → keys ending with it, for suffix lookup.
    by_last: HashMap<String, Vec<(String, u32)>>,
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
fn module_key(path: &str) -> String {
    let path = path.replace('\\', "/");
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
        let mut by_key: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_last: HashMap<String, Vec<(String, u32)>> = HashMap::new();
        for (index, path) in files {
            let key = module_key(path);
            by_key.entry(key.clone()).or_default().push(index);
            by_last
                .entry(last_segment(&key).to_string())
                .or_default()
                .push((key, index));
        }
        Self { by_key, by_last }
    }

    /// Files whose module key equals `key` or ends with `/{key}`.
    fn suffix_matches(&self, key: &str) -> Vec<u32> {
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

    /// The files `spec`, imported by the file at `importer`, names.
    pub(super) fn resolve(&self, spec: &str, importer: &str) -> Vec<u32> {
        let Some(normalized) = normalize(spec, importer) else {
            return Vec::new();
        };
        match normalized {
            Normalized::Exact(key) => self.by_key.get(&key).cloned().unwrap_or_default(),
            Normalized::Suffix(key) => {
                let found = self.suffix_matches(&key);
                if !found.is_empty() {
                    return found;
                }
                // `pkg.module.Item` or `crate::a::item` may name an item
                // inside a module file: retry without the last segment.
                match key.rsplit_once('/') {
                    Some((module, _)) if !module.is_empty() => self.suffix_matches(module),
                    _ => Vec::new(),
                }
            }
        }
    }
}

enum Normalized {
    /// A relative import resolved against the importer's directory.
    Exact(String),
    /// A module path matched as a suffix of indexed module keys.
    Suffix(String),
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
    let importer = importer.replace('\\', "/");
    let mut spec = spec.trim().trim_matches(['"', '\'', '<', '>', '`']).trim();
    spec = spec.strip_prefix("import ").unwrap_or(spec).trim();
    // Drop selector groups and globs: `a::{b, c}`, `a.{B, C}`, `a.*`, `a::*`.
    let spec = spec.split('{').next().unwrap_or(spec);
    let spec = spec
        .trim_end_matches(['*', '_'])
        .trim_end_matches([':', '.', '/'])
        .trim();
    if spec.is_empty() {
        return None;
    }
    // Paths with a separator and a dot only in the last segment are file
    // paths (`./a/b.js`, `foo/bar.h`): keep the dots, strip the extension.
    if spec.starts_with("./") || spec.starts_with("../") {
        let dir = parent_dir(&importer);
        return join(dir, strip_extension(spec)).map(|key| Normalized::Exact(module_key(&key)));
    }
    if spec.contains('/') {
        let key = strip_extension(spec).trim_start_matches('/').to_string();
        return Some(Normalized::Suffix(module_key(&key)));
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
    // Dotted module paths: `a.b.c`, `com.x.Y`, `Plug.Conn`.
    Some(Normalized::Suffix(spec.replace('.', "/")))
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
