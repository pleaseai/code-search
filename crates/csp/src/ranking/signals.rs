//! Ranking signals: which ranking stages changed a chunk's score (csp addition,
//! #133).
//!
//! Recording is read-only: every traced stage appends to a [`SignalLog`] from
//! values it has already computed, so a traced run and an untraced run take the
//! same code path and return identical scores. A signal is logged only when it
//! changed the score. Stages run in pipeline order, so per-chunk lists come out
//! in that order.

use std::collections::HashMap;

/// A ranking stage that changed a chunk's score, in pipeline order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Signal {
    FileCoherence,
    Definition,
    StemMatch,
    EmbeddedSymbol,
    TestFilePenalty,
    ReexportPenalty,
    CompatExamplePenalty,
    DeclarationFilePenalty,
    FileSaturationDecay,
}

impl Signal {
    /// Stable wire name.
    pub fn name(self) -> &'static str {
        match self {
            Signal::FileCoherence => "file_coherence",
            Signal::Definition => "definition",
            Signal::StemMatch => "stem_match",
            Signal::EmbeddedSymbol => "embedded_symbol",
            Signal::TestFilePenalty => "test_file_penalty",
            Signal::ReexportPenalty => "reexport_penalty",
            Signal::DeclarationFilePenalty => "declaration_file_penalty",
            Signal::CompatExamplePenalty => "compat_example_penalty",
            Signal::FileSaturationDecay => "file_saturation_decay",
        }
    }
}

/// Per-chunk signals keyed by chunk index into the canonical chunk slice.
#[derive(Debug, Default, Clone)]
pub struct SignalLog {
    by_chunk: HashMap<usize, Vec<Signal>>,
}

impl SignalLog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append `signal` to chunk `idx`'s list (once per signal).
    pub fn record(&mut self, idx: usize, signal: Signal) {
        let list = self.by_chunk.entry(idx).or_default();
        if !list.contains(&signal) {
            list.push(signal);
        }
    }

    /// Signals recorded for chunk `idx`, in pipeline order (empty if none).
    pub fn signals_for(&self, idx: usize) -> Vec<Signal> {
        self.by_chunk.get(&idx).cloned().unwrap_or_default()
    }
}

/// Record `signal` for `idx` when a log is present.
pub(crate) fn record(log: &mut Option<&mut SignalLog>, idx: usize, signal: Signal) {
    if let Some(log) = log.as_deref_mut() {
        log.record(idx, signal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_stable_and_log_dedups() {
        assert_eq!(Signal::FileSaturationDecay.name(), "file_saturation_decay");
        let mut log = SignalLog::new();
        log.record(3, Signal::Definition);
        log.record(3, Signal::Definition);
        log.record(3, Signal::TestFilePenalty);
        assert_eq!(
            log.signals_for(3),
            vec![Signal::Definition, Signal::TestFilePenalty]
        );
        assert!(log.signals_for(9).is_empty());
    }

    #[test]
    fn path_penalty_components_name_each_applicable_rule() {
        use crate::ranking::penalties::{file_path_penalty, path_penalties};
        let cases: [(&str, &[Signal]); 7] = [
            ("src/lib.py", &[]),
            ("tests/test_lib.py", &[Signal::TestFilePenalty]),
            ("pkg/__init__.py", &[Signal::ReexportPenalty]),
            ("types/index.d.ts", &[Signal::DeclarationFilePenalty]),
            ("legacy/examples/demo.py", &[Signal::CompatExamplePenalty]),
            (
                "tests/compat/__init__.py",
                &[
                    Signal::TestFilePenalty,
                    Signal::ReexportPenalty,
                    Signal::CompatExamplePenalty,
                ],
            ),
            // Compat/examples is applied before the declaration penalty.
            (
                "src/examples/types/index.d.ts",
                &[Signal::CompatExamplePenalty, Signal::DeclarationFilePenalty],
            ),
        ];
        for (path, expected) in cases {
            let components = path_penalties(path);
            assert_eq!(components.signals(), expected, "{path}");
            assert_eq!(
                components.product().to_bits(),
                file_path_penalty(path).to_bits()
            );
        }
        // Historical multiplication order: test, re-export, compat.
        assert_eq!(
            file_path_penalty("tests/compat/__init__.py").to_bits(),
            (1.0_f64 * 0.3 * 0.5 * 0.3).to_bits()
        );
    }
}
