//! The load cache shared by the dense ([`crate::indexing::dense`]) and sparse
//! ([`crate::indexing::shimmer`]) models.
//!
//! A successful load is kept for the life of the process. A failed load is
//! remembered with the time it failed: lookups inside [`RETRY_INTERVAL`] get the
//! remembered failure without trying again, and the first lookup after it runs
//! the loader again. So a short CLI run makes one attempt (and warns once) per
//! model, while a long-running `csp mcp` picks a model up once it becomes
//! loadable (for example, when the network comes back).
//!
//! Each model name has its own slot lock: a load blocks later lookups of the
//! same name (so it downloads once and warns once) but not lookups of other
//! names.
//!
//! Upstream semble caches loads with `functools.cache`, which does not cache
//! exceptions, so a failed load is retried on the next call. csp falls back
//! instead of raising (ADR-0006), so it bounds the retries to one per interval.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a failed load is remembered before the next lookup retries it.
///
/// Five minutes keeps an offline process to about a dozen download attempts an
/// hour per model, each costing a network timeout and a warning, while an MCP
/// session still recovers within minutes of the network returning.
pub(crate) const RETRY_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// A failed lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoadError {
    /// The loader's error message.
    pub message: String,
    /// `true` when this lookup ran the loader, so the caller should warn;
    /// `false` when it returned the remembered failure of an earlier attempt.
    pub fresh: bool,
}

enum Slot<V> {
    Loaded(V),
    Failed { message: String, at: Instant },
}

/// One name's cache entry, locked for the duration of its load.
type SharedSlot<V> = Arc<Mutex<Option<Slot<V>>>>;

/// Per-name model cache with bounded retry of failed loads.
pub(crate) struct ModelCache<V> {
    slots: Mutex<HashMap<String, SharedSlot<V>>>,
}

impl<V: Clone> ModelCache<V> {
    pub(crate) fn new() -> Self {
        Self {
            slots: Mutex::new(HashMap::new()),
        }
    }

    /// The model cached under `name`, loading it with `load` when there is none
    /// or when its last failure is at least [`RETRY_INTERVAL`] old. `now` reads
    /// the clock (injected so tests don't sleep).
    pub(crate) fn get_or_load(
        &self,
        name: &str,
        now: impl Fn() -> Instant,
        load: impl FnOnce(&str) -> Result<V, String>,
    ) -> Result<V, LoadError> {
        let slot = self.slot(name);
        let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
        match &*slot {
            Some(Slot::Loaded(value)) => return Ok(value.clone()),
            Some(Slot::Failed { message, at })
                if now().saturating_duration_since(*at) < RETRY_INTERVAL =>
            {
                return Err(LoadError {
                    message: message.clone(),
                    fresh: false,
                });
            }
            _ => {}
        }
        match load(name) {
            Ok(value) => {
                *slot = Some(Slot::Loaded(value.clone()));
                Ok(value)
            }
            Err(message) => {
                *slot = Some(Slot::Failed {
                    message: message.clone(),
                    at: now(),
                });
                Err(LoadError {
                    message,
                    fresh: true,
                })
            }
        }
    }

    /// Cache `value` under `name` as a successful load.
    #[cfg(test)]
    pub(crate) fn insert(&self, name: &str, value: V) {
        let slot = self.slot(name);
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(Slot::Loaded(value));
    }

    /// The slot for `name`, created empty on first use. The map lock is held
    /// only for this lookup, never across a load.
    fn slot(&self, name: &str) -> SharedSlot<V> {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = slots.get(name) {
            return slot.clone();
        }
        let slot = SharedSlot::default();
        slots.insert(name.to_string(), slot.clone());
        slot
    }
}

#[cfg(test)]
mod tests;
