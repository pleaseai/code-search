//! Output shaping for search results (csp addition, #133). Only the opt-in
//! ranking signals shipped: span merge and the snippet budget failed the
//! FR-8 gate and were removed (ADR 0012).

/// Which shaping to apply. The default is all off: results are returned as
/// retrieved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShapeOptions {
    /// Report the ranking signals that changed each result's score.
    pub signals: bool,
}

#[cfg(test)]
mod shaped_tests;
