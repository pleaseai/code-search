//! The session cache rebuilds an entry built with fallback models once the
//! models recover (#166). Offline: loaders and the model-cache clock are
//! injected, and each test uses its own model names in the shared caches.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::indexing::dense::{load_model_with, make_stub_model, SelectableBasicBackend};
use crate::indexing::index::CspIndexState;
use crate::indexing::lexical::{load_retriever_with, BM25, SHIMMER};
use crate::indexing::model_cache::RETRY_INTERVAL;
use crate::indexing::sparse_index::tests::identity_model;
use crate::mcp::IndexCache;
use crate::types::ContentType;
use crate::utils::is_git_url;

const CODE: &[ContentType] = &[ContentType::Code];
const GIT: &str = "https://github.com/org/repo.git";
const LOCAL: &str = "/tmp/csp-test-models-repo";

fn index_with(model: Model, retriever: &Retriever) -> CspIndex {
    CspIndex::new(CspIndexState {
        model,
        sparse_index: retriever.empty_index(),
        sparse_model_id: retriever.model_id().map(str::to_string),
        semantic_index: SelectableBasicBackend::from_vectors(vec![]).unwrap(),
        chunks: vec![],
        model_path: "test".to_string(),
        root: None,
        content: CODE.to_vec(),
        files: Default::default(),
        graph: Default::default(),
    })
}

/// Seam whose builds and live models both resolve through the real model
/// caches, with a loader that fails while `online` is false and a clock the
/// test moves.
struct RecoveringSeam {
    dense: String,
    sparse: String,
    now: Cell<Instant>,
    online: Cell<bool>,
    builds: Cell<usize>,
}

impl RecoveringSeam {
    fn new(name: &str) -> Self {
        Self {
            dense: format!("csp-test/mcp-recover-dense-{name}"),
            sparse: format!("csp-test/mcp-recover-sparse-{name}"),
            now: Cell::new(Instant::now()),
            online: Cell::new(false),
            builds: Cell::new(0),
        }
    }

    fn resolve(&self) -> (Model, Retriever) {
        let online = self.online.get();
        let (model, _) = load_model_with(
            Some(&self.dense),
            || self.now.get(),
            |_| {
                online
                    .then(|| make_stub_model(4))
                    .ok_or_else(|| "offline".to_string())
            },
        );
        let retriever = load_retriever_with(
            &self.sparse,
            || self.now.get(),
            |_| {
                online
                    .then(identity_model)
                    .ok_or_else(|| "offline".to_string())
            },
        );
        (model, retriever)
    }
}

impl LoadOrBuild for RecoveringSeam {
    fn load_or_build(
        &self,
        _source: &str,
        _content: &[ContentType],
        _git_ref: Option<&str>,
    ) -> Result<CspIndex, String> {
        self.builds.set(self.builds.get() + 1);
        let (model, retriever) = self.resolve();
        Ok(index_with(model, &retriever))
    }

    fn fingerprint(&self, source: &str, _content: &[ContentType]) -> Option<String> {
        (!is_git_url(source)).then(|| "fp".to_string())
    }

    fn live_models(&self) -> Option<ModelSignature> {
        let (model, retriever) = self.resolve();
        Some(ModelSignature::new(&model, &retriever))
    }
}

/// Let the entry for `source` be revalidated on the next `get`.
fn expire<S: LoadOrBuild>(cache: &mut IndexCache<S>, source: &str) {
    let key = cache.compute_key(source, None, CODE);
    cache.tasks.get_mut(&key).unwrap().revalidate_after = Instant::now();
}

/// An index built offline (BM25) is rebuilt with Shimmer once the sparse model
/// loads on its retry, without a source change or restart, for a local path and
/// a git URL alike.
///
/// Only the lexical leg changes kind here. The dense loader's "online" result
/// is a stub too, because a real `Model::Static` can't be built without the
/// model files; the dense `stub` → `static` rebuild is covered by
/// [`model_check_waits_for_the_revalidation_cooldown`].
#[test]
fn fallback_built_entry_is_rebuilt_once_the_models_recover() {
    for (name, source) in [("local", LOCAL), ("git", GIT)] {
        let mut cache = IndexCache::with_seam(RecoveringSeam::new(name));
        let offline = cache.get(source, None, CODE).unwrap();
        assert_eq!(offline.sparse_index.kind(), BM25, "{source}");

        // Back online, but the failure is remembered until its retry is due:
        // the live models still match the cached entry.
        cache.seam.online.set(true);
        expire(&mut cache, source);
        cache.get(source, None, CODE).unwrap();
        assert_eq!(cache.seam.builds.get(), 1, "{source}");

        // The retry loads the model, so the entry no longer matches → rebuilt.
        cache.seam.now.set(cache.seam.now.get() + RETRY_INTERVAL);
        expire(&mut cache, source);
        let recovered = cache.get(source, None, CODE).unwrap();
        assert_eq!(cache.seam.builds.get(), 2, "{source}");
        assert_eq!(recovered.sparse_index.kind(), SHIMMER, "{source}");

        // The rebuilt entry matches and is served from cache.
        expire(&mut cache, source);
        let again = cache.get(source, None, CODE).unwrap();
        assert!(Arc::ptr_eq(&recovered, &again), "{source}");
        assert_eq!(cache.seam.builds.get(), 2, "{source}");
    }
}

/// Seam whose live models the test sets directly, counting lookups. Builds are
/// stub + BM25.
struct SignatureSeam {
    live: RefCell<ModelSignature>,
    lookups: Cell<usize>,
    builds: Cell<usize>,
}

impl LoadOrBuild for SignatureSeam {
    fn load_or_build(
        &self,
        _source: &str,
        _content: &[ContentType],
        _git_ref: Option<&str>,
    ) -> Result<CspIndex, String> {
        self.builds.set(self.builds.get() + 1);
        Ok(index_with(make_stub_model(4), &Retriever::Bm25))
    }

    fn fingerprint(&self, source: &str, _content: &[ContentType]) -> Option<String> {
        (!is_git_url(source)).then(|| "fp".to_string())
    }

    fn live_models(&self) -> Option<ModelSignature> {
        self.lookups.set(self.lookups.get() + 1);
        Some(self.live.borrow().clone())
    }
}

/// The model check runs only once the entry's revalidation cooldown has
/// elapsed, so queries inside it never look the models up; past it, a dense
/// model that is now real rebuilds a stub-built entry.
#[test]
fn model_check_waits_for_the_revalidation_cooldown() {
    for source in [LOCAL, GIT] {
        let mut cache = IndexCache::with_seam(SignatureSeam {
            live: RefCell::new(ModelSignature {
                dense: "stub",
                retriever: BM25,
                sparse_model_id: None,
            }),
            lookups: Cell::new(0),
            builds: Cell::new(0),
        });
        cache.get(source, None, CODE).unwrap();
        cache.seam.live.borrow_mut().dense = "static";

        for _ in 0..3 {
            cache.get(source, None, CODE).unwrap();
        }
        assert_eq!(cache.seam.lookups.get(), 0, "{source}");
        assert_eq!(cache.seam.builds.get(), 1, "{source}");
        let key = cache.compute_key(source, None, CODE);
        assert!(
            cache.tasks.get(&key).unwrap().revalidate_cooldown >= Duration::from_secs(2),
            "{source}"
        );

        expire(&mut cache, source);
        cache.get(source, None, CODE).unwrap();
        assert_eq!(cache.seam.lookups.get(), 1, "{source}");
        assert_eq!(cache.seam.builds.get(), 2, "{source}");
    }
}
