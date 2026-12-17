//! Call-graph query surface of the SDK: the camelCase `#[napi(object)]` shapes
//! behind `definitions` / `neighbors` / `impact`, and the plain-Rust dispatch
//! and conversions between them and the `csp::graph` core types.

use std::collections::BTreeMap;

use indexmap::IndexMap;
use napi_derive::napi;

use csp::graph::{
    CallEntry as CoreCallEntry, DefResult as CoreDefResult, FileNeighbors as CoreFileNeighbors,
    ImpactEntry as CoreImpactEntry, ImpactGroup as CoreImpactGroup,
    ImpactOptions as CoreImpactOptions, ImpactResult as CoreImpactResult,
    NeighborsGroup as CoreNeighborsGroup, NeighborsResult as CoreNeighborsResult,
    SymbolLocation as CoreSymbolLocation, SymbolTarget as CoreSymbolTarget, Via as CoreVia,
};
use csp::indexing::index::CspIndex as CoreIndex;

/// What a graph query is about: a symbol `name`, or a `filePath` and `line`
/// inside an indexed file. Pass exactly one of the two forms.
#[napi(object)]
pub struct SymbolTarget {
    pub name: Option<String>,
    pub file_path: Option<String>,
    pub line: Option<f64>,
}

/// Options for `neighbors`.
#[napi(object)]
pub struct NeighborsOptions {
    /// Maximum entries per list (default 50, at least 1).
    pub limit: Option<f64>,
}

/// Options for `impact`.
#[napi(object)]
pub struct ImpactOptions {
    /// How many caller hops to walk, 1 to 10 (default 3).
    pub depth: Option<f64>,
    /// Lowest edge confidence followed, 0 to 1 (default 0.8).
    pub min_confidence: Option<f64>,
    /// Maximum callers per definition (default 50, at least 1).
    pub limit: Option<f64>,
}

/// A symbol definition.
#[napi(object)]
pub struct SymbolLocation {
    pub name: String,
    pub kind: String,
    pub file_path: String,
    pub line: u32,
    pub start_line: u32,
    pub end_line: u32,
}

/// A caller, callee or test that reaches a symbol.
#[napi(object)]
pub struct CallEntry {
    pub name: Option<String>,
    pub kind: Option<String>,
    pub file_path: String,
    pub line: u32,
    pub start_line: u32,
    pub end_line: u32,
    pub call_line: u32,
    /// Every line on which the caller makes the call, ascending; the first is `callLine`.
    pub call_lines: Vec<u32>,
    pub confidence: f64,
}

/// Result of `definitions`.
#[napi(object)]
pub struct DefResult {
    pub name: String,
    pub definitions: Vec<SymbolLocation>,
    pub message: Option<String>,
}

/// One definition with its direct callers, callees, tests and imports.
#[napi(object)]
pub struct NeighborsGroup {
    pub definition: SymbolLocation,
    pub callers: Vec<CallEntry>,
    pub callees: Vec<CallEntry>,
    pub tests: Vec<CallEntry>,
    pub imports: Vec<String>,
    pub imported_by: Vec<String>,
    /// List name (`callers`, `callees`, `tests`, `imports`, `importedBy`) →
    /// entries cut by the limit; empty when nothing was cut.
    pub omitted: IndexMap<String, u32>,
}

/// A file's imports, for a location target that is not inside any symbol.
#[napi(object)]
pub struct FileNeighbors {
    pub file_path: String,
    pub imports: Vec<String>,
    pub imported_by: Vec<String>,
    /// Same keys as `NeighborsGroup.omitted` (`imports`, `importedBy`).
    pub omitted: IndexMap<String, u32>,
}

/// Result of `neighbors`.
#[napi(object)]
pub struct NeighborsResult {
    pub target: SymbolTarget,
    pub groups: Vec<NeighborsGroup>,
    pub file: Option<FileNeighbors>,
    pub message: Option<String>,
}

/// The symbol an impact entry reaches the target through.
#[napi(object)]
pub struct Via {
    pub name: String,
    pub file_path: String,
    pub line: u32,
}

/// A transitive caller: every `CallEntry` field plus its hop distance.
#[napi(object)]
pub struct ImpactEntry {
    pub name: Option<String>,
    pub kind: Option<String>,
    pub file_path: String,
    pub line: u32,
    pub start_line: u32,
    pub end_line: u32,
    pub call_line: u32,
    /// Every line on which the caller makes the call, ascending; the first is `callLine`.
    pub call_lines: Vec<u32>,
    pub confidence: f64,
    pub distance: u32,
    /// The caller lives in a test file.
    pub test: bool,
    pub via: Via,
}

/// One definition with its transitive callers.
#[napi(object)]
pub struct ImpactGroup {
    pub definition: SymbolLocation,
    pub callers: Vec<ImpactEntry>,
    /// Callers cut by the limit; 0 when nothing was cut.
    pub omitted: u32,
}

/// Result of `impact`, with the defaults filled in.
#[napi(object)]
pub struct ImpactResult {
    pub target: SymbolTarget,
    pub depth: u32,
    pub min_confidence: f64,
    pub limit: i64,
    pub groups: Vec<ImpactGroup>,
    pub message: Option<String>,
}

// --- graph query dispatch and conversions (plain Rust, unit-testable) ---

const TARGET_MESSAGE: &str = "Pass either name, or filePath and line.";

pub(crate) fn neighbors_for(
    index: &CoreIndex,
    target: SymbolTarget,
    options: Option<NeighborsOptions>,
) -> std::result::Result<NeighborsResult, String> {
    let target = to_core_target(target)?;
    let limit = to_core_limit(options.and_then(|o| o.limit))?;
    index.neighbors(&target, limit).map(to_js_neighbors_result)
}

pub(crate) fn impact_for(
    index: &CoreIndex,
    target: SymbolTarget,
    options: Option<ImpactOptions>,
) -> std::result::Result<ImpactResult, String> {
    let target = to_core_target(target)?;
    let options = options.unwrap_or(ImpactOptions {
        depth: None,
        min_confidence: None,
        limit: None,
    });
    let core_options = CoreImpactOptions {
        depth: options.depth.map(to_core_depth).transpose()?,
        min_confidence: options.min_confidence,
        limit: to_core_limit(options.limit)?,
    };
    index
        .impact(&target, &core_options)
        .map(to_js_impact_result)
}

/// Exactly `{ name }` alone, or `{ filePath, line }` together.
pub(crate) fn to_core_target(
    target: SymbolTarget,
) -> std::result::Result<CoreSymbolTarget, String> {
    match (target.name, target.file_path, target.line) {
        (Some(name), None, None) => Ok(CoreSymbolTarget::Name(name)),
        (None, Some(file_path), Some(line)) => Ok(CoreSymbolTarget::Location {
            file_path,
            line: to_integer("line", line)?,
        }),
        _ => Err(TARGET_MESSAGE.to_string()),
    }
}

/// Largest integer a JS number holds exactly (`Number.MAX_SAFE_INTEGER`).
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// A JS number accepted as an integer: rejects NaN, infinities, fractions and
/// magnitudes beyond `Number.MAX_SAFE_INTEGER` instead of silently truncating,
/// zeroing or saturating them. Messages spell NaN and ±Infinity the way JS
/// does; other values print in plain decimal. A whole number beyond the safe
/// range gets a bound message ("at most" / "at least") rather than the
/// misleading "must be an integer".
pub(crate) fn to_integer(name: &str, value: f64) -> std::result::Result<i64, String> {
    if value.is_finite() && value.fract() == 0.0 && value.abs() <= MAX_SAFE_INTEGER {
        return Ok(value as i64);
    }
    if value.is_finite() && value.fract() == 0.0 {
        return Err(if value > 0.0 {
            format!("{name} must be at most {MAX_SAFE_INTEGER:.0}, got {value}")
        } else {
            format!("{name} must be at least -{MAX_SAFE_INTEGER:.0}, got {value}")
        });
    }
    let shown = if value.is_nan() {
        "NaN".to_string()
    } else if value.is_infinite() {
        if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string()
    } else {
        value.to_string()
    };
    Err(format!("{name} must be an integer, got {shown}"))
}

/// A whole `depth` beyond the safe range is still outside the core's 1..=10,
/// so it gets the core's range message, not `to_integer`'s safe-integer bound.
pub(crate) fn to_core_depth(depth: f64) -> std::result::Result<i64, String> {
    if depth.is_finite() && depth.fract() == 0.0 && depth.abs() > MAX_SAFE_INTEGER {
        return Err(format!("depth must be between 1 and 10, got {depth}"));
    }
    to_integer("depth", depth)
}

/// A `limit` taken as a signed integer so a negative one is rejected, not
/// wrapped to a huge unsigned value. Any whole negative, however large, gets
/// the real lower bound. 0 passes through; the core rejects it.
pub(crate) fn to_core_limit(limit: Option<f64>) -> std::result::Result<Option<usize>, String> {
    let Some(value) = limit else {
        return Ok(None);
    };
    if value.is_finite() && value.fract() == 0.0 && value < 0.0 {
        return Err(format!("limit must be at least 1, got {value}"));
    }
    to_integer("limit", value).map(|n| Some(n as usize))
}

/// Core `omitted` keys are snake_case list names; JS uses `importedBy`.
pub(crate) fn to_js_omitted(omitted: BTreeMap<String, usize>) -> IndexMap<String, u32> {
    omitted
        .into_iter()
        .map(|(key, count)| {
            let key = if key == "imported_by" {
                "importedBy".to_string()
            } else {
                key
            };
            (key, count as u32)
        })
        .collect()
}

pub(crate) fn to_js_target(target: CoreSymbolTarget) -> SymbolTarget {
    match target {
        CoreSymbolTarget::Name(name) => SymbolTarget {
            name: Some(name),
            file_path: None,
            line: None,
        },
        CoreSymbolTarget::Location { file_path, line } => SymbolTarget {
            name: None,
            file_path: Some(file_path),
            line: Some(line as f64),
        },
    }
}

fn to_js_location(location: CoreSymbolLocation) -> SymbolLocation {
    SymbolLocation {
        name: location.name,
        kind: location.kind,
        file_path: location.file_path,
        line: location.line,
        start_line: location.start_line,
        end_line: location.end_line,
    }
}

fn to_js_call_entry(entry: CoreCallEntry) -> CallEntry {
    CallEntry {
        name: entry.name,
        kind: entry.kind,
        file_path: entry.file_path,
        line: entry.line,
        start_line: entry.start_line,
        end_line: entry.end_line,
        call_line: entry.call_line,
        call_lines: entry.call_lines,
        confidence: entry.confidence,
    }
}

pub(crate) fn to_js_def_result(result: CoreDefResult) -> DefResult {
    DefResult {
        name: result.name,
        definitions: result.definitions.into_iter().map(to_js_location).collect(),
        message: result.message,
    }
}

fn to_js_neighbors_group(group: CoreNeighborsGroup) -> NeighborsGroup {
    NeighborsGroup {
        definition: to_js_location(group.definition),
        callers: group.callers.into_iter().map(to_js_call_entry).collect(),
        callees: group.callees.into_iter().map(to_js_call_entry).collect(),
        tests: group.tests.into_iter().map(to_js_call_entry).collect(),
        imports: group.imports,
        imported_by: group.imported_by,
        omitted: to_js_omitted(group.omitted),
    }
}

fn to_js_file_neighbors(file: CoreFileNeighbors) -> FileNeighbors {
    FileNeighbors {
        file_path: file.file_path,
        imports: file.imports,
        imported_by: file.imported_by,
        omitted: to_js_omitted(file.omitted),
    }
}

pub(crate) fn to_js_neighbors_result(result: CoreNeighborsResult) -> NeighborsResult {
    NeighborsResult {
        target: to_js_target(result.target),
        groups: result
            .groups
            .into_iter()
            .map(to_js_neighbors_group)
            .collect(),
        file: result.file.map(to_js_file_neighbors),
        message: result.message,
    }
}

fn to_js_via(via: CoreVia) -> Via {
    Via {
        name: via.name,
        file_path: via.file_path,
        line: via.line,
    }
}

fn to_js_impact_entry(entry: CoreImpactEntry) -> ImpactEntry {
    let caller = entry.caller;
    ImpactEntry {
        name: caller.name,
        kind: caller.kind,
        file_path: caller.file_path,
        line: caller.line,
        start_line: caller.start_line,
        end_line: caller.end_line,
        call_line: caller.call_line,
        call_lines: caller.call_lines,
        confidence: caller.confidence,
        distance: entry.distance,
        test: entry.test,
        via: to_js_via(entry.via),
    }
}

fn to_js_impact_group(group: CoreImpactGroup) -> ImpactGroup {
    ImpactGroup {
        definition: to_js_location(group.definition),
        callers: group.callers.into_iter().map(to_js_impact_entry).collect(),
        omitted: group.omitted as u32,
    }
}

pub(crate) fn to_js_impact_result(result: CoreImpactResult) -> ImpactResult {
    ImpactResult {
        target: to_js_target(result.target),
        depth: result.depth,
        min_confidence: result.min_confidence,
        limit: i64::try_from(result.limit).unwrap_or(i64::MAX),
        groups: result.groups.into_iter().map(to_js_impact_group).collect(),
        message: result.message,
    }
}
