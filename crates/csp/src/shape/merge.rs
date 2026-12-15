//! Same-file span merging (#133, FR-2).
//!
//! Hits from one file that sit close together are folded into a single result
//! covering the whole span, so an agent reads one contiguous snippet instead of
//! several fragments. The merged content is rebuilt from the index's chunks
//! alone; no file is read from disk.
//!
//! Rules, per file: hits sorted by `(start_line, end_line, rank)` are swept
//! with a running end line. A hit joins the current span when
//! `hit.start_line <= running_end + MAX_GAP` and the span would stay within
//! `MAX_SPAN` lines; otherwise it opens a new span. A span with one member is
//! returned untouched.
//!
//! A merged result sits at its best-ranked member's position and takes that
//! member's score, signals and covering test. The other members are dropped;
//! the list is not refilled, so it can get shorter.

use std::collections::{HashMap, HashSet};

use crate::search::{LineRange, SearchResult};
use crate::types::Chunk;

/// Largest gap, in lines, between a span's running end and the next hit's
/// first line for the hit to join (last line to next first line).
pub const MAX_GAP: u32 = 40;
/// Largest merged span, in lines.
pub const MAX_SPAN: u32 = 80;

/// One span of two or more hits, planned before any result is rebuilt.
struct Span {
    start: u32,
    end: u32,
    /// Input positions of the members, in line order.
    members: Vec<usize>,
}

/// Merge same-file hits that are close together. `chunks` is the index's full
/// chunk list (the source of the rebuilt content).
pub fn merge_spans(results: Vec<SearchResult>, chunks: &[Chunk]) -> Vec<SearchResult> {
    let spans = plan_spans(&results);
    if spans.is_empty() {
        return results;
    }

    // Candidate chunks per merged file, in index order, from one pass.
    let merged_files: HashSet<&str> = spans
        .iter()
        .map(|s| results[s.members[0]].chunk.file_path.as_str())
        .collect();
    let mut by_file: HashMap<&str, Vec<&Chunk>> = HashMap::new();
    for chunk in chunks {
        if merged_files.contains(chunk.file_path.as_str()) {
            by_file
                .entry(chunk.file_path.as_str())
                .or_default()
                .push(chunk);
        }
    }

    // best position -> merged result; every other member is dropped.
    let mut merged: HashMap<usize, SearchResult> = HashMap::new();
    let mut dropped: HashSet<usize> = HashSet::new();
    for span in &spans {
        let best = *span.members.iter().min().expect("a span has members");
        let file = results[best].chunk.file_path.as_str();
        let mut candidates: Vec<&Chunk> = by_file
            .get(file)
            .map(|v| v.as_slice())
            .unwrap_or_default()
            .to_vec();
        // The members themselves guarantee their own lines even if a caller
        // passes a partial chunk list; duplicates are absorbed by the rebuild.
        candidates.extend(span.members.iter().map(|&i| &results[i].chunk));

        let mut result = results[best].clone();
        result.chunk.start_line = span.start;
        result.chunk.end_line = span.end;
        result.chunk.content = rebuild_content(span.start, span.end, &candidates);
        result.shape.merged_from = span
            .members
            .iter()
            .map(|&i| LineRange {
                start_line: results[i].chunk.start_line,
                end_line: results[i].chunk.end_line,
            })
            .collect();
        dropped.extend(span.members.iter().copied().filter(|&i| i != best));
        merged.insert(best, result);
    }

    results
        .into_iter()
        .enumerate()
        .filter_map(|(pos, result)| {
            if dropped.contains(&pos) {
                None
            } else {
                Some(merged.remove(&pos).unwrap_or(result))
            }
        })
        .collect()
}

/// Group hits into spans per file; only spans of two or more are returned.
fn plan_spans(results: &[SearchResult]) -> Vec<Span> {
    let mut by_file: HashMap<&str, Vec<usize>> = HashMap::new();
    for (pos, r) in results.iter().enumerate() {
        by_file
            .entry(r.chunk.file_path.as_str())
            .or_default()
            .push(pos);
    }

    let mut spans = Vec::new();
    for mut positions in by_file.into_values() {
        positions.sort_by_key(|&p| {
            let c = &results[p].chunk;
            (c.start_line, c.end_line, p)
        });
        let mut current: Option<Span> = None;
        for pos in positions {
            let c = &results[pos].chunk;
            let joins = current.as_ref().is_some_and(|s| {
                c.start_line <= s.end.saturating_add(MAX_GAP)
                    && s.end.max(c.end_line) - s.start < MAX_SPAN
            });
            if joins {
                let s = current.as_mut().expect("joins implies a span");
                s.end = s.end.max(c.end_line);
                s.members.push(pos);
            } else {
                if let Some(done) = current.take().filter(|s| s.members.len() > 1) {
                    spans.push(done);
                }
                current = Some(Span {
                    start: c.start_line,
                    end: c.end_line,
                    members: vec![pos],
                });
            }
        }
        if let Some(done) = current.filter(|s| s.members.len() > 1) {
            spans.push(done);
        }
    }
    // HashMap order is arbitrary; keep the plan deterministic.
    spans.sort_by_key(|s| s.members[0]);
    spans
}

/// Rebuild the text of lines `start..=end` from `chunks` (index order).
///
/// Chunk line numbers count `\n` only, so a chunk's content is split on `\n`
/// (not on bare `\r`, which `split_lines_keep_ends` would also break on): line
/// `k` of a chunk lands on line `start_line + k`. `\r\n` and bare `\r` stay in
/// the text verbatim.
///
/// A line another chunk already filled is handled by what the new text is:
/// - already contained in the existing text (a shared boundary line, or the
///   same line seen without its indentation): skipped, so it appears once;
/// - contains the existing text: replaces it (the more complete copy);
/// - otherwise, if the existing text does not end the line (`\n`), it is a
///   partial line, as when the chunker splits one long minified line into
///   several chunks that share a single line number: the new text is appended;
/// - otherwise the first writer wins.
///
/// Lines no chunk covers are blank. A line that does not end in `\n` but is
/// followed by another line gets one, so lines never run together. A blank gap
/// line and such a terminator are `\r\n` when the preceding line ends in
/// `\r\n`, else `\n`.
fn rebuild_content(start: u32, end: u32, chunks: &[&Chunk]) -> String {
    let len = (end - start + 1) as usize;
    let mut lines: Vec<Option<String>> = vec![None; len];
    for chunk in chunks {
        if chunk.end_line < start || chunk.start_line > end {
            continue;
        }
        for (k, text) in chunk.content.split_inclusive('\n').enumerate() {
            let Some(line) = chunk.start_line.checked_add(k as u32) else {
                break;
            };
            if line < start || line > end {
                continue;
            }
            place(&mut lines[(line - start) as usize], text);
        }
    }

    let mut out = String::new();
    let mut crlf = false;
    for (i, slot) in lines.iter().enumerate() {
        let last = i + 1 == len;
        let text = slot.as_deref().unwrap_or("");
        out.push_str(text);
        if text.ends_with("\r\n") {
            crlf = true;
        } else if text.ends_with('\n') {
            crlf = false;
        } else if !last {
            out.push_str(if crlf { "\r\n" } else { "\n" });
        }
    }
    out
}

fn place(slot: &mut Option<String>, text: &str) {
    match slot {
        None => *slot = Some(text.to_string()),
        Some(existing) => {
            if existing.contains(text) {
                // Shared boundary line: it appears once.
            } else if text.contains(existing.as_str()) {
                *existing = text.to_string();
            } else if !existing.ends_with('\n') {
                existing.push_str(text);
            }
        }
    }
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
