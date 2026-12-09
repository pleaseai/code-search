//! `clear` subcommand body: removes the index cache, savings telemetry, or
//! orphaned indexes.

use std::path::Path;

use csp::indexing::cache::{clear_index_cache, clear_orphan_indexes, CacheLocation, OrphanKind};
use csp::stats::{clear_savings, default_stats_file};

use crate::{EXIT_FAILURE, EXIT_SUCCESS};

const CLEAR_CHOICES: &str = "all, index, savings, orphans";

pub(crate) fn run_clear(what: &str) -> u8 {
    run_clear_at(what, &Default::default(), &default_stats_file())
}

/// `run_clear` with the cache location and savings file injected, so tests can
/// exercise the destructive branches against temp dirs instead of real `~/.csp`.
fn run_clear_at(what: &str, cache_loc: &CacheLocation, stats_file: &Path) -> u8 {
    if !["all", "index", "savings", "orphans"].contains(&what) {
        eprintln!("Invalid clear type: {what}. Choices: {CLEAR_CHOICES}");
        return EXIT_FAILURE;
    }
    // Track failures so a maintenance command that couldn't clear the index
    // reports a non-zero exit status (automation relies on it).
    let mut ok = true;
    if what == "index" || what == "all" {
        ok &= clear_index(cache_loc);
    }
    if what == "savings" || what == "all" {
        clear_savings_telemetry(stats_file);
    }
    // Mirrors upstream: `orphans` is its own choice, never folded into `all`.
    if what == "orphans" {
        ok &= clear_orphans(cache_loc);
    }
    if ok {
        EXIT_SUCCESS
    } else {
        EXIT_FAILURE
    }
}

/// Removes the global index cache. Returns `false` when the removal failed.
fn clear_index(cache_loc: &CacheLocation) -> bool {
    match clear_index_cache(cache_loc) {
        Ok(r) => {
            if r.cleared {
                println!(
                    "Cleared {} cached index entries at `{}`",
                    r.entries,
                    r.path.display()
                );
            } else {
                println!("No index cache found at `{}`", r.path.display());
            }
            true
        }
        Err(e) => {
            eprintln!("{e}");
            false
        }
    }
}

/// Removes the savings telemetry file; a missing file is not an error.
fn clear_savings_telemetry(stats_file: &Path) {
    let (path, cleared) = clear_savings(stats_file);
    if cleared {
        println!("Cleared savings at `{}`", path.display());
    } else {
        println!("No savings file found at `{}`", path.display());
    }
}

/// Removes cached indexes whose source no longer exists or that sit under a
/// stale cache key. Returns `false` when the sweep failed.
fn clear_orphans(cache_loc: &CacheLocation) -> bool {
    match clear_orphan_indexes(cache_loc) {
        Ok(removed) => {
            if removed.is_empty() {
                println!("No orphaned indexes found");
            }
            for orphan in removed {
                match orphan.kind {
                    OrphanKind::SourceGone => {
                        println!("Cleared orphaned index for `{}`", orphan.source_id);
                    }
                    OrphanKind::StaleKey => println!(
                        "Cleared stale-key index `{}` for `{}`",
                        orphan
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy(),
                        orphan.source_id
                    ),
                }
            }
            true
        }
        Err(e) => {
            eprintln!("{e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use csp::types::ContentType;
    use std::path::PathBuf;
    use tempfile::tempdir;

    #[test]
    fn run_clear_rejects_unknown_type() {
        // Validation-only branch — does not touch any real ~/.csp data.
        assert_eq!(run_clear("bogus"), EXIT_FAILURE);
    }

    #[test]
    fn run_clear_at_handles_index_savings_and_all() {
        // Point both the cache home and the savings file at temp dirs so the
        // destructive branches run without touching real ~/.csp.
        let home = tempdir().unwrap();
        let loc = CacheLocation {
            base_dir: Some(home.path().to_path_buf()),
            ..Default::default()
        };
        let stats = home.path().join("savings.jsonl");

        // Nothing there yet → still a clean (success) exit for each branch.
        assert_eq!(run_clear_at("index", &loc, &stats), EXIT_SUCCESS);
        assert_eq!(run_clear_at("savings", &loc, &stats), EXIT_SUCCESS);
        assert_eq!(run_clear_at("all", &loc, &stats), EXIT_SUCCESS);
        assert_eq!(run_clear_at("orphans", &loc, &stats), EXIT_SUCCESS);
    }

    #[test]
    fn run_clear_at_orphans_removes_only_dead_sources() {
        use csp::indexing::cache::{resolve_cache_dir, resolve_index_root};
        use csp::indexing::index::{IndexManifest, INDEX_SCHEMA_VERSION};

        let home = tempdir().unwrap();
        let loc = CacheLocation {
            base_dir: Some(home.path().join(".csp")),
            ..Default::default()
        };
        let stats = home.path().join("savings.jsonl");
        let write_entry = |source: &Path| -> PathBuf {
            let dir = resolve_cache_dir(&source.to_string_lossy(), &[ContentType::Code], &loc);
            std::fs::create_dir_all(&dir).unwrap();
            let manifest = IndexManifest {
                schema_version: INDEX_SCHEMA_VERSION,
                content_hash: "hash".to_string(),
                source_id: Some(source.to_string_lossy().into_owned()),
                content: vec![ContentType::Code],
                model_id: "model".to_string(),
                model_kind: Some("stub".to_string()),
                chunk_size: Some(750),
                retriever: Some("bm25".to_string()),
                sparse_model_id: None,
                chunker_fingerprint: None,
                files: Default::default(),
                cache_key: None,
            };
            std::fs::write(
                dir.join("manifest.json"),
                serde_json::to_string(&manifest).unwrap(),
            )
            .unwrap();
            dir
        };
        let live = home.path().join("live");
        std::fs::create_dir_all(&live).unwrap();
        let live_dir = write_entry(&live);
        let dead_dir = write_entry(&home.path().join("gone"));

        assert_eq!(run_clear_at("orphans", &loc, &stats), EXIT_SUCCESS);
        assert!(live_dir.exists());
        assert!(!dead_dir.exists());
        // `all` never sweeps orphans on its own; it removes the whole root,
        // live entries included.
        assert_eq!(run_clear_at("all", &loc, &stats), EXIT_SUCCESS);
        assert!(!live_dir.exists());
        assert!(!resolve_index_root(&loc).exists());
    }
}
