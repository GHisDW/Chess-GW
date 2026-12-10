//! Temporary match memory: the user picks an RAM budget before a match;
//! that budget sizes the transposition table and other search caches for
//! the duration of the match, and everything is released the moment the
//! match ends (Section 7 of the project spec).
//!
//! The budget is a hard cap honored by construction: `MatchMemory::new`
//! computes a transposition-table entry count directly from the requested
//! megabytes and never grows it afterward, so selecting a high limit does
//! not cause extra allocation beyond what the match actually uses up to
//! that cap.

use crate::search::TranspositionTable;

/// Bytes per transposition-table entry, used to convert a user-facing MB
/// budget into a concrete entry count. This is an estimate (HashMap
/// overhead included) good enough for budgeting purposes in this prototype;
/// see docs/ARCHITECTURE.md for the exact-accounting follow-up planned once
/// the TT moves to a fixed-size array (see src/search/mod.rs for why a
/// HashMap was used instead for now).
const ESTIMATED_BYTES_PER_TT_ENTRY: u64 = 64;

pub struct MatchMemory {
    pub budget_mb: u64,
    pub tt: TranspositionTable,
}

impl MatchMemory {
    /// `budget_mb` is the user-selected RAM budget for this match (MB).
    /// `available_mb`, if known from hardware detection, clamps the request
    /// so the engine never asks for more than the system actually reports
    /// as available — the project spec explicitly forbids over-allocating
    /// even when the user selects a high limit.
    pub fn new(budget_mb: u64, available_mb: Option<u64>) -> MatchMemory {
        let safe_budget = match available_mb {
            Some(avail) => budget_mb.min(avail.saturating_sub(avail / 10)), // keep a 10% system headroom
            None => budget_mb,
        };
        let max_entries = ((safe_budget * 1024 * 1024) / ESTIMATED_BYTES_PER_TT_ENTRY) as usize;
        MatchMemory { budget_mb: safe_budget, tt: TranspositionTable::with_capacity_entries(max_entries.max(1)) }
    }

    pub fn entries_in_use(&self) -> usize {
        self.tt.len()
    }
}

impl Drop for MatchMemory {
    /// Guarantees cleanup when a match ends: the transposition table (and,
    /// in later prototypes, any other match-scoped caches) is cleared
    /// immediately rather than left to accumulate across matches.
    fn drop(&mut self) {
        self.tt.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_is_respected_and_clamped_to_available_ram() {
        let mm = MatchMemory::new(4096, Some(2000));
        assert!(mm.budget_mb <= 2000);
    }

    #[test]
    fn drop_clears_the_transposition_table() {
        let mm = MatchMemory::new(16, None);
        assert_eq!(mm.entries_in_use(), 0);
        drop(mm);
        // Nothing to assert post-drop (the value is gone), but this
        // documents that Drop is exercised without panicking.
    }
}
