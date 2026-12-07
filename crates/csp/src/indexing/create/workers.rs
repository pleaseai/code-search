//! Worker-count configuration for the parallel indexing phase (upstream
//! `SEMBLE_INDEX_WORKERS`, #295).

use std::sync::OnceLock;

/// Environment variable setting the number of indexing worker threads
/// (upstream `SEMBLE_INDEX_WORKERS`). `1` indexes serially on the calling
/// thread; unset or invalid uses rayon's default (one per CPU).
pub const INDEX_WORKERS_ENV: &str = "CSP_INDEX_WORKERS";

/// Parse a raw [`INDEX_WORKERS_ENV`] value: a positive integer, else `None`
/// (unset, malformed, and zero all fall back to rayon's default).
pub(super) fn parse_index_workers(raw: Option<&str>) -> Option<usize> {
    raw?.trim().parse::<usize>().ok().filter(|&n| n > 0)
}

/// The indexing worker count from [`INDEX_WORKERS_ENV`], read once per process,
/// or `None` for rayon's default.
pub fn get_index_workers() -> Option<usize> {
    static INDEX_WORKERS: OnceLock<Option<usize>> = OnceLock::new();
    *INDEX_WORKERS.get_or_init(|| {
        let raw = std::env::var_os(INDEX_WORKERS_ENV);
        parse_index_workers(raw.as_deref().map(|s| s.to_string_lossy()).as_deref())
    })
}

/// The pool for the parallel phase, or `None` to run it serially on the
/// calling thread (one worker, or a pool that failed to start). A local pool
/// leaves the global rayon configuration to the embedding application.
pub(super) fn index_pool(workers: Option<usize>) -> Option<rayon::ThreadPool> {
    if workers == Some(1) {
        return None;
    }
    rayon::ThreadPoolBuilder::new()
        .num_threads(workers.unwrap_or(0))
        .build()
        .ok()
}
