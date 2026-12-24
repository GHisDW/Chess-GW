//! Search: negamax alpha-beta with iterative deepening and a fixed-size
//! transposition table, principal variation search, late move reductions,
//! null-move pruning, check extensions, killer/history ordering, static
//! exchange evaluation (SEE) for capture ordering and quiescence pruning,
//! a corrected quiescence search (no stand-pat while in check), repetition
//! and fifty-move awareness, and a multi-PV root that reports the top
//! candidate moves with predicted reply lines.
//!
//! Pruning is kept conservative on purpose: strength tests showed that
//! aggressive futility/reverse-futility bounds and a king in exchange
//! chains cost far more accuracy than the saved nodes were worth.
//!
//! All of this is classical "plain search": no neural network and no
//! multi-threading.

use crate::chess::board::{Board, NullUndo};
use crate::chess::movegen::{generate_captures_into, generate_legal_moves, generate_pseudo_legal_moves_into, in_check, pinned_mask, MoveBuf, MAX_MOVES};
use crate::chess::types::*;
use crate::evaluation::{choose_plan, evaluate, Plan};
use std::mem::MaybeUninit;
use std::time::{Duration, Instant};

pub const MATE_SCORE: i32 = 1_000_000;
const MATE_THRESHOLD: i32 = 900_000;
const INFINITY: i32 = 2_000_000;
const MAX_PLY: usize = 128;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Bound {
    Exact,
    Lower,
    Upper,
}

#[derive(Copy, Clone)]
struct TTEntry {
    key: u64,
    depth: u16,
    score: i32,
    bound: Bound,
    best_move: Option<Move>,
    age: u8,
    occupied: bool,
}

impl Default for TTEntry {
    fn default() -> Self {
        TTEntry { key: 0, depth: 0, score: 0, bound: Bound::Exact, best_move: None, age: 0, occupied: false }
    }
}

pub struct TranspositionTable {
    entries: Vec<TTEntry>,
    mask: usize,
    age: u8,
}

impl TranspositionTable {
    pub fn with_capacity_entries(max_entries: usize) -> Self {
        // Round to a power of two so probing uses a mask instead of a division.
        let cap = max_entries.max(1).next_power_of_two();
        TranspositionTable { entries: vec![TTEntry::default(); cap], mask: cap - 1, age: 0 }
    }

    pub fn clear(&mut self) {
        for e in self.entries.iter_mut() {
            *e = TTEntry::default();
        }
        self.age = 0;
    }

    pub fn len(&self) -> usize {
        self.entries.iter().filter(|e| e.occupied).count()
    }

    fn new_search(&mut self) {
        self.age = self.age.wrapping_add(1);
        if self.age == 0 {
            for e in self.entries.iter_mut() {
                e.age = 0;
                e.occupied = false;
            }
            self.age = 1;
        }
    }

    #[inline]
    fn probe(&self, hash: u64) -> Option<TTEntry> {
        let e = self.entries[(hash as usize) & self.mask];
        // A full key check prevents wrong scores from hash collisions.
        if e.occupied && e.key == hash {
            Some(e)
        } else {
            None
        }
    }

    fn store(&mut self, hash: u64, depth: u32, score: i32, bound: Bound, mv: Option<Move>) {
        let idx = (hash as usize) & self.mask;
        let entry = &mut self.entries[idx];
        let replace = !entry.occupied
            || entry.key == hash
            || entry.age != self.age
            || entry.depth as u32 <= depth;
        if replace {
            *entry = TTEntry {
                key: hash,
                depth: depth.min(u16::MAX as u32) as u16,
                score,
                bound,
                best_move: mv,
                age: self.age,
                occupied: true,
            };
        } else if entry.best_move.is_none() && mv.is_some() {
            entry.best_move = mv;
        }
    }
}

pub struct SearchLimits {
    pub max_depth: u32,
    pub move_time: Option<Duration>,
}

/// A candidate root move with its score and predicted line (the opponent's
/// best reply is the second move in `pv`).
#[derive(Clone, Debug)]
pub struct RootLine {
    pub mv: Move,
    pub score: i32,
    pub pv: Vec<Move>,
}

pub struct SearchResult {
    pub best_move: Option<Move>,
    pub score: i32,
    pub depth_reached: u32,
    pub nodes: u64,
    pub lines: Vec<RootLine>,
    pub plan: Plan,
}

/// Extra options for one search. `Default` gives a plain single-PV search
/// with no book restriction and no learning adjustments.
#[derive(Clone)]
pub struct SearchOptions {
    pub multi_pv: usize,
    /// Earlier position hashes of the game (oldest first), used to detect
    /// repetitions inside the search.
    pub history: Vec<u64>,
    /// When non-empty, only these root moves are searched (opening book).
    pub book_moves: Vec<Move>,
    /// Root score adjustments from past learned games.
    pub root_bonus: Vec<(Move, i32)>,
    /// Centipawn window for choosing among near-equal book moves. 0 means
    /// always take the best-scoring move.
    pub variety: i32,
    /// Seed for the near-equal book choice.
    pub rng_state: u64,
}

impl Default for SearchOptions {
    fn default() -> Self {
        SearchOptions {
            multi_pv: 1,
            history: Vec::new(),
            book_moves: Vec::new(),
            root_bonus: Vec::new(),
            variety: 0,
            rng_state: 0x9E3779B97F4A7C15,
        }
    }
}

pub struct Searcher<'a> {
    tt: &'a mut TranspositionTable,
    nodes: u64,
    start: Instant,
    time_limit: Option<Duration>,
    stop: bool,
    killers: [[Option<Move>; 2]; MAX_PLY],
    history: [[i32; 64]; 64],
    /// Reply that recently refuted a move (indexed by the opponent's move).
    countermoves: [[Option<Move>; 64]; 64],
    path: Vec<u64>,
    pv: [[Option<Move>; MAX_PLY]; MAX_PLY],
    pv_len: [usize; MAX_PLY],
    extension_limit: u32,
}

fn xorshift(state: &mut u64) -> u64 {
    let mut x = *state;
    if x == 0 {
        x = 0x9E3779B97F4A7C15;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

impl<'a> Searcher<'a> {
    pub fn new(tt: &'a mut TranspositionTable) -> Self {
        Searcher {
            tt,
            nodes: 0,
            start: Instant::now(),
            time_limit: None,
            stop: false,
            killers: [[None; 2]; MAX_PLY],
            history: [[0; 64]; 64],
            countermoves: [[None; 64]; 64],
            path: Vec::new(),
            pv: [[None; MAX_PLY]; MAX_PLY],
            pv_len: [0; MAX_PLY],
            extension_limit: 0,
        }
    }

    pub fn search(&mut self, board: &Board, limits: SearchLimits) -> SearchResult {
        self.search_with_options(board, limits, SearchOptions::default())
    }

    pub fn search_with_options(&mut self, board: &Board, limits: SearchLimits, opts: SearchOptions) -> SearchResult {
        self.start = Instant::now();
        self.time_limit = limits.move_time;
        self.nodes = 0;
        self.stop = false;
        self.killers = [[None; 2]; MAX_PLY];
        self.history = [[0; 64]; 64];
        self.countermoves = [[None; 64]; 64];
        self.path.clear();
        // Only the recent game positions can repeat the search position, so
        // keep the tail of the game history that the move clock allows.
        let keep = (board.halfmove_clock as usize).saturating_add(1);
        let hist_start = opts.history.len().saturating_sub(keep);
        for h in &opts.history[hist_start..] {
            self.path.push(*h);
        }
        self.path.push(board.hash);
        for row in self.pv.iter_mut() {
            for cell in row.iter_mut() {
                *cell = None;
            }
        }
        self.pv_len = [0; MAX_PLY];
        self.extension_limit = limits.max_depth.saturating_mul(2).max(2);
        self.tt.new_search();

        let plan = choose_plan(board);
        let legal = generate_legal_moves(board);
        if legal.is_empty() {
            return SearchResult { best_move: None, score: 0, depth_reached: 0, nodes: 0, lines: Vec::new(), plan };
        }

        let root_moves: Vec<Move> = if opts.book_moves.is_empty() {
            legal.clone()
        } else {
            let filtered: Vec<Move> = legal.iter().copied().filter(|m| opts.book_moves.contains(m)).collect();
            if filtered.is_empty() { legal.clone() } else { filtered }
        };

        let mut k = opts.multi_pv.max(1).min(root_moves.len().max(1));
        if opts.variety > 0 && root_moves.len() > 1 {
            // Opening variety needs scores for more than one book move,
            // even when the GUI asked for a single-PV report.
            k = k.max(3.min(root_moves.len()));
        }
        let mut best_lines: Vec<RootLine> = Vec::new();
        let mut best_score = 0;
        let mut depth_reached = 0;
        let mut rng = opts.rng_state;
        let mut final_pick: Option<RootLine> = None;
        let mut prev_scores: Vec<(Move, i32)> = Vec::new();

        for depth in 1..=limits.max_depth {
            if self.time_up() {
                break;
            }
            // Dynamic PV count: use all requested lines while shallow, but
            // spend deep iterations on fewer lines. This keeps the deep search
            // focused and faster without losing the multi-line report early.
            let k_this = if depth >= 16 {
                k.min(3).max(1)
            } else if depth >= 12 {
                k.min(5).max(1)
            } else {
                k
            };
            let mut lines = self.search_root_at_depth(board, depth, &root_moves, k_this, &opts, &prev_scores);
            if self.stop && depth > 1 {
                break;
            }
            if lines.is_empty() {
                break;
            }
            // Prefer a PV read back from the transposition table (it is
            // complete even when sub-searches ended in a table cutoff).
            for line in lines.iter_mut() {
                let tt_pv = self.extract_pv(board, line.mv, 12);
                if tt_pv.len() > 1 || line.pv.len() <= 1 {
                    line.pv = tt_pv;
                }
            }
            depth_reached = depth;
            best_lines = lines;
            prev_scores = best_lines.iter().map(|l| (l.mv, l.score)).collect();

            // Report the requested number of branch lines (top candidates
            // with predicted opponent replies).
            for (i, line) in best_lines.iter().enumerate().take(opts.multi_pv.max(1)) {
                println!(
                    "info depth {} multipv {} score cp {} nodes {} time {} pv {}",
                    depth,
                    i + 1,
                    line.score,
                    self.nodes,
                    self.start.elapsed().as_millis(),
                    pv_to_string(&line.pv)
                );
            }
            // One summary line for the best move, without `multipv`, so
            // simple parsers still read the best score and line.
            let best = if opts.variety > 0 && best_lines.len() > 1 {
                let top = best_lines[0].score;
                let near: Vec<&RootLine> = best_lines.iter().filter(|l| top - l.score <= opts.variety).collect();
                if near.len() > 1 {
                    let pick = (xorshift(&mut rng) as usize) % near.len();
                    near[pick].clone()
                } else {
                    best_lines[0].clone()
                }
            } else {
                best_lines[0].clone()
            };
            best_score = best.score;
            final_pick = Some(best.clone());
            println!(
                "info depth {} score cp {} nodes {} time {} pv {}",
                depth,
                best.score,
                self.nodes,
                self.start.elapsed().as_millis(),
                pv_to_string(&best.pv)
            );
        }

        let best_move = final_pick.map(|l| l.mv);

        SearchResult {
            best_move: best_move.or_else(|| root_moves.first().copied()),
            score: best_score,
            depth_reached,
            nodes: self.nodes,
            lines: best_lines,
            plan,
        }
    }

    /// Build a principal variation from the transposition table, starting
    /// with `first`. Only legal moves are followed, so reported branch
    /// lines are always real move sequences.
    fn extract_pv(&self, board: &Board, first: Move, max_len: usize) -> Vec<Move> {
        let mut pv = vec![first];
        let mut b = board.clone();
        b.make_move(first);
        while pv.len() < max_len {
            if b.halfmove_clock >= 100 {
                break;
            }
            let Some(entry) = self.tt.probe(b.hash) else { break };
            let Some(mv) = entry.best_move else { break };
            if !generate_legal_moves(&b).contains(&mv) {
                break;
            }
            pv.push(mv);
            b.make_move(mv);
        }
        pv
    }

    /// True when the current position (the last entry in `path`) already
    /// occurred earlier in the game. A position can only repeat inside the
    /// reversible window, so the scan stops at the move clock. This keeps
    /// the check short even when the game history is long.
    #[inline]
    fn is_repetition(&self, board: &Board) -> bool {
        let len = self.path.len();
        let window = board.halfmove_clock as usize;
        if len < 2 || window == 0 {
            return false;
        }
        let start = (len - 1).saturating_sub(window);
        self.path[start..len - 1].iter().any(|&h| h == board.hash)
    }

    fn time_up(&mut self) -> bool {
        if let Some(limit) = self.time_limit {
            if self.start.elapsed() >= limit {
                self.stop = true;
            }
        }
        self.stop
    }

    fn bonus_for(&self, mv: Move, opts: &SearchOptions) -> i32 {
        opts.root_bonus.iter().find(|(m, _)| *m == mv).map(|(_, b)| *b).unwrap_or(0)
    }

    /// One pass of the root loop: search every allowed move with [alpha, beta]
    /// and return the best one.
    #[allow(clippy::too_many_arguments)]
    fn root_search_once(
        &mut self,
        board: &Board,
        depth: u32,
        root_moves: &[Move],
        excluded: &[Move],
        opts: &SearchOptions,
        prev_scores: &[(Move, i32)],
        order_by_prev: bool,
        alpha_in: i32,
        beta_in: i32,
    ) -> Option<RootLine> {
        let mut scratch = board.clone();
        let mut moves: Vec<Move> = root_moves.iter().copied().filter(|m| !excluded.contains(m)).collect();
        if moves.is_empty() {
            return None;
        }
        if order_by_prev && !prev_scores.is_empty() {
            moves.sort_by_key(|m| {
                std::cmp::Reverse(prev_scores.iter().find(|(pm, _)| pm == m).map(|(_, s)| *s).unwrap_or(i32::MIN))
            });
        } else {
            let tt_move = self.tt.probe(board.hash).and_then(|e| e.best_move);
            order_moves(&scratch, &mut moves, tt_move, self.killers[0], None, &self.history);
        }

        let mut alpha = alpha_in;
        let beta = beta_in;
        let mut best_score = -INFINITY;
        let mut best_mv: Option<Move> = None;
        let mut best_pv: Vec<Move> = Vec::new();
        let mut first = true;

        for mv in moves {
            let bonus = self.bonus_for(mv, opts);
            let undo = scratch.make_move(mv);
            let child_hash = scratch.hash;
            self.path.push(child_hash);
            let repeated = self.is_repetition(&scratch);
            let raw_score = if first {
                -self.negamax(&mut scratch, depth.saturating_sub(1), -beta, -alpha, 1, true, Some(mv))
            } else {
                let reduced = -self.negamax(&mut scratch, depth.saturating_sub(1), -alpha - 1, -alpha, 1, true, Some(mv));
                if reduced > alpha && !self.stop {
                    -self.negamax(&mut scratch, depth.saturating_sub(1), -beta, -alpha, 1, true, Some(mv))
                } else {
                    reduced
                }
            };
            // The child's PV is only valid when the move raised alpha
            // (exact search) or when it was the first move (full window).
            let improved = first || raw_score > alpha;
            let mut child_pv: Vec<Move> = Vec::new();
            if improved {
                let child_len = self.pv_len[1];
                for i in 0..child_len {
                    if let Some(m) = self.pv[1][i] {
                        child_pv.push(m);
                    }
                }
            }
            self.path.pop();
            scratch.unmake_move(undo);

            if self.stop && depth > 1 {
                break;
            }
            let mut adjusted = raw_score + bonus;
            if repeated {
                // A repetition is a draw (score 0). We prefer a real
                // continuation: treat the repeated move as slightly worse
                // than a draw so the engine only takes it when all other
                // moves are even worse.
                adjusted = -30;
            }
            if adjusted > best_score {
                best_score = adjusted;
                best_mv = Some(mv);
                let mut pv = vec![mv];
                pv.extend(child_pv.iter().copied());
                best_pv = pv;
            }
            if raw_score > alpha {
                alpha = raw_score;
            }
            // Beta cutoff at the root: stop at once when the move beats the
            // window.  Continuing with alpha >= beta would search the other
            // root moves with an invalid window and can pick a wrong move.
            if raw_score >= beta {
                if best_mv != Some(mv) {
                    best_score = adjusted;
                    best_mv = Some(mv);
                    let mut pv = vec![mv];
                    pv.extend(child_pv.iter().copied());
                    best_pv = pv;
                }
                break;
            }
            first = false;
            if self.time_up() {
                break;
            }
        }

        best_mv.map(|mv| RootLine { mv, score: best_score, pv: best_pv })
    }

    /// Multi-PV root search at one depth: repeat the root loop, excluding
    /// already-chosen moves, to get exact scores for the top K moves.
    /// With one PV, an aspiration window around the previous score keeps
    /// the deep search narrow; it is widened when the score leaves it.
    fn search_root_at_depth(
        &mut self,
        board: &Board,
        depth: u32,
        root_moves: &[Move],
        k: usize,
        opts: &SearchOptions,
        prev_scores: &[(Move, i32)],
    ) -> Vec<RootLine> {
        let mut chosen: Vec<RootLine> = Vec::new();
        let mut excluded: Vec<Move> = Vec::new();
        let order_by_prev = !prev_scores.is_empty();

        for pass in 0..k {
            // Aspiration window: the previous iteration (pass 0) or the
            // previous MultiPV line (later passes) predicts the score, so
            // search a narrow window first and widen it only on a miss.
            let center = if pass == 0 {
                if !prev_scores.is_empty() && depth >= 3 { Some(prev_scores[0].1) } else { None }
            } else {
                chosen.last().map(|l| l.score)
            };
            let line = if let Some(center) = center.filter(|_| depth >= 4) {
                let center = center.clamp(-MATE_THRESHOLD + 1, MATE_THRESHOLD - 1);
                let mut delta = 40i32;
                loop {
                    let lo = if delta >= MATE_THRESHOLD { -INFINITY } else { center - delta };
                    let hi = if delta >= MATE_THRESHOLD { INFINITY } else { center + delta };
                    let Some(line) = self.root_search_once(
                        board, depth, root_moves, &excluded, opts, prev_scores, pass == 0 && order_by_prev, lo, hi,
                    ) else {
                        break None;
                    };
                    if self.stop {
                        break Some(line);
                    }
                    let fail_low = line.score <= lo && lo > -INFINITY;
                    let fail_high = line.score >= hi && hi < INFINITY;
                    if !fail_low && !fail_high {
                        break Some(line);
                    }
                    delta = delta.saturating_mul(2);
                }
            } else {
                self.root_search_once(
                    board, depth, root_moves, &excluded, opts, prev_scores, pass == 0 && order_by_prev, -INFINITY, INFINITY,
                )
            };

            match line {
                Some(line) => {
                    excluded.push(line.mv);
                    chosen.push(line);
                }
                None => break,
            }
            if self.stop {
                break;
            }
        }
        chosen
    }

    fn negamax(&mut self, board: &mut Board, depth: u32, alpha: i32, beta: i32, ply: u32, allow_null: bool, prev_move: Option<Move>) -> i32 {
        self.nodes += 1;
        if (ply as usize) < MAX_PLY {
            self.pv_len[ply as usize] = 0;
        }
        if self.nodes % 2048 == 0 && self.time_up() {
            return 0;
        }
        if ply as usize >= MAX_PLY - 1 {
            return evaluate(board);
        }

        // Repetition and fifty-move draws: the current position is on the
        // path (pushed by the caller), so an earlier equal hash is a repeat.
        if ply > 0 {
            if board.halfmove_clock >= 100 {
                return 0;
            }
            if self.is_repetition(board) {
                return 0;
            }
        }

        let alpha_orig = alpha;
        let in_chk = in_check(board, board.side_to_move);
        let mut tt_move: Option<Move> = None;
        if let Some(entry) = self.tt.probe(board.hash) {
            tt_move = entry.best_move;
            // Do not cut off with a stored score when the side to move is in
            // check: the check extension changes the effective depth, so a
            // shallow check entry can freeze a wrong score one iteration
            // early. The stored move is still used for ordering.
            if !in_chk && entry.depth as u32 >= depth {
                let mut score = entry.score;
                if score > MATE_THRESHOLD {
                    score -= ply as i32;
                } else if score < -MATE_THRESHOLD {
                    score += ply as i32;
                }
                match entry.bound {
                    Bound::Exact => return score,
                    Bound::Lower if score >= beta => return score,
                    Bound::Upper if score <= alpha => return score,
                    _ => {}
                }
            }
        }

        if depth == 0 {
            return self.quiescence(board, alpha, beta, ply);
        }

        // Check extension with a cap.
        let depth = if in_chk && ply < self.extension_limit && depth < 32 { depth + 1 } else { depth };

        // Static evaluation (side-to-move view), used by null-move pruning.
        let static_eval = if !in_chk { evaluate(board) } else { -INFINITY };

        // Null-move pruning: if passing the turn still beats beta, cut off.
        if allow_null && !in_chk && depth >= 2 && ply > 0 && beta < MATE_THRESHOLD && has_non_pawn_material(board, board.side_to_move) {
            if static_eval >= beta {
                let reduction = if depth >= 6 { 4 + depth / 5 } else { 2 + depth / 4 };
                let null_depth = depth.saturating_sub(1).saturating_sub(reduction);
                self.path.push(0); // null move placeholder; do not treat as repetition
                let undo: NullUndo = board.make_null_move();
                let score = -self.negamax(board, null_depth, -beta, -beta + 1, ply + 1, false, None);
                board.unmake_null_move(undo);
                self.path.pop();
                if self.stop {
                    return 0;
                }
                if score >= beta && score < MATE_THRESHOLD {
                    return score;
                }
            }
        }

        let mut move_buf = MoveBuf::new();
        generate_pseudo_legal_moves_into(board, board.side_to_move, &mut move_buf);
        let moves = move_buf.as_mut_slice();
        if moves.is_empty() {
            return if in_chk { -(MATE_SCORE - ply as i32) } else { 0 };
        }
        let killers = if (ply as usize) < MAX_PLY { self.killers[ply as usize] } else { [None; 2] };
        let counter = prev_move.and_then(|pm| self.countermoves[pm.from as usize][pm.to as usize]);
        order_moves(board, moves, tt_move, killers, counter, &self.history);

        let us = board.side_to_move;
        // When not in check, only king moves, pinned pieces and en passant
        // can be illegal; everything else skips the make/check round trip.
        let pinned = if in_chk { 0 } else { pinned_mask(board, us) };
        let king_sq = board.king_square(us);
        let mut best_score = -INFINITY;
        let mut best_move = moves[0];
        let mut local_alpha = alpha;
        let mut quiets_tried: [MaybeUninit<Move>; 64] = [MaybeUninit::uninit(); 64];
        let mut quiet_count = 0usize;
        let mut any_legal = false;
        // Number of legal moves already searched at this node (pseudo-legal
        // lists can start with illegal moves from pinned pieces).
        let mut searched_legal = 0usize;
        // Futility: when the static score is far below alpha at a shallow
        // node, quiet moves cannot raise alpha, so skip them.
        let futile = !in_chk && depth <= 4 && static_eval + 120 * depth as i32 <= alpha;

        for &mv in moves.iter() {
            let is_quiet = !mv.is_capture() && mv.promotion().is_none();
            if is_quiet && i_skip(&mut searched_legal, &mut any_legal, futile, depth, !in_chk) {
                continue;
            }
            // Drop captures that lose too much material at shallow depth. This
            // trims the tree while leaving the search's stronger moves intact.
            if mv.is_capture() && mv.promotion().is_none() && !in_chk && depth <= 3
                && searched_legal > 0 && see(board, mv) < -120 * depth as i32 {
                continue;
            }
            let needs_check = in_chk
                || mv.flag == MoveFlag::EnPassantCapture
                || king_sq == Some(mv.from)
                || (pinned >> mv.from) & 1 != 0;
            let undo = board.make_move(mv);
            if needs_check && in_check(board, us) {
                // Illegal: leaves our own king in check.
                board.unmake_move(undo);
                continue;
            }
            any_legal = true;
            let child_hash = board.hash;

            let i = searched_legal;
            searched_legal += 1;
            self.path.push(child_hash);
            let repeated = self.is_repetition(board);
            let mut score;
            if i == 0 {
                score = -self.negamax(board, depth - 1, -beta, -local_alpha, ply + 1, true, Some(mv));
            } else {
                let mut reduction = 0u32;
                if depth >= 3 && i >= 2 && is_quiet && !in_chk {
                    // No extra check scan here: a reduced move that turns out
                    // good is re-searched at full depth below.
                    let d = depth as f32;
                    let idx = i as f32;
                    reduction = (0.9 + d.ln() * idx.ln() / 1.6) as u32;
                    reduction = reduction.clamp(1, depth.saturating_sub(1));
                } else if depth == 2 && i >= 5 && is_quiet && !in_chk {
                    reduction = 1;
                }
                score = -self.negamax(board, depth - 1 - reduction, -local_alpha - 1, -local_alpha, ply + 1, true, Some(mv));
                if score > local_alpha && !self.stop {
                    score = -self.negamax(board, depth - 1, -beta, -local_alpha, ply + 1, true, Some(mv));
                }
            }
            if repeated && score > 0 {
                score = 0;
            }
            self.path.pop();
            board.unmake_move(undo);

            if self.stop {
                break;
            }
            if score > best_score {
                best_score = score;
                best_move = mv;
            }
            if score > local_alpha {
                local_alpha = score;
                let p = ply as usize;
                self.pv[p][0] = Some(mv);
                let mut n = 1;
                let child_base = (ply + 1) as usize;
                let child_len = self.pv_len[child_base];
                for j in 0..child_len {
                    if let Some(m) = self.pv[child_base][j] {
                        if n < MAX_PLY {
                            self.pv[p][n] = Some(m);
                            n += 1;
                        }
                    }
                }
                for cell in self.pv[p][n..].iter_mut() {
                    *cell = None;
                }
                self.pv_len[p] = n;
            }
            if local_alpha >= beta {
                if is_quiet {
                    if let Some(pm) = prev_move {
                        self.countermoves[pm.from as usize][pm.to as usize] = Some(mv);
                    }
                    self.store_killer(ply as usize, mv);
                    let b = (depth as i32) * (depth as i32);
                    {
                        let h = &mut self.history[mv.from as usize][mv.to as usize];
                        *h = (*h + b).min(100_000);
                    }
                    for q in quiets_tried[..quiet_count].iter() {
                        let q = unsafe { q.assume_init() };
                        if q != mv {
                            let h = &mut self.history[q.from as usize][q.to as usize];
                            *h = (*h - b).max(-100_000);
                        }
                    }
                }
                break;
            }
            if is_quiet && quiet_count < quiets_tried.len() {
                quiets_tried[quiet_count].write(mv);
                quiet_count += 1;
            }
        }

        if self.stop {
            return 0;
        }
        if !any_legal {
            return if in_chk { -(MATE_SCORE - ply as i32) } else { 0 };
        }

        let bound = if best_score <= alpha_orig {
            Bound::Upper
        } else if best_score >= beta {
            Bound::Lower
        } else {
            Bound::Exact
        };
        let store_score = if best_score > MATE_THRESHOLD {
            best_score + ply as i32
        } else if best_score < -MATE_THRESHOLD {
            best_score - ply as i32
        } else {
            best_score
        };
        self.tt.store(board.hash, depth, store_score, bound, Some(best_move));
        best_score
    }

    fn store_killer(&mut self, ply: usize, mv: Move) {
        if ply >= MAX_PLY {
            return;
        }
        if self.killers[ply][0] != Some(mv) {
            self.killers[ply][1] = self.killers[ply][0];
            self.killers[ply][0] = Some(mv);
        }
    }

    /// Quiescence search: captures and promotions (plus all legal moves
    /// when in check, without a stand-pat option). Delta pruning and SEE
    /// skip captures that cannot improve alpha.
    fn quiescence(&mut self, board: &mut Board, mut alpha: i32, beta: i32, ply: u32) -> i32 {
        self.nodes += 1;
        if (ply as usize) < MAX_PLY {
            self.pv_len[ply as usize] = 0;
        }
        if self.nodes % 2048 == 0 && self.time_up() {
            return 0;
        }
        if ply as usize >= MAX_PLY - 1 {
            return evaluate(board);
        }
        if board.halfmove_clock >= 100 {
            return 0;
        }
        if ply > 0 && self.is_repetition(board) {
            return 0;
        }
        let in_chk = in_check(board, board.side_to_move);
        let mut best_score;
        if !in_chk {
            let stand_pat = evaluate(board);
            if stand_pat >= beta {
                return stand_pat;
            }
            if stand_pat > alpha {
                alpha = stand_pat;
            }
            best_score = stand_pat;
        } else {
            best_score = -INFINITY;
        }

        let mut move_buf = MoveBuf::new();
        let mut scored_uninit: [MaybeUninit<(i32, Move)>; MAX_MOVES] = [MaybeUninit::uninit(); MAX_MOVES];
        let n;
        if in_chk {
            generate_pseudo_legal_moves_into(board, board.side_to_move, &mut move_buf);
            if move_buf.len() == 0 {
                return -(MATE_SCORE - ply as i32);
            }
            let moves = move_buf.as_slice();
            n = moves.len().min(MAX_MOVES);
            for (i, &m) in moves.iter().enumerate().take(n) {
                scored_uninit[i].write((0, m));
            }
        } else {
            // Captures and promotions only. Delta pruning and ordering happen
            // in one pass, without a second move buffer.
            generate_captures_into(board, board.side_to_move, &mut move_buf);
            let delta = 200;
            let squares = &board.squares;
            let mut count = 0usize;
            for &m in move_buf.as_slice() {
                let is_cap = m.is_capture();
                let is_promo = m.promotion().is_some();
                if !is_cap && !is_promo {
                    continue;
                }
                let key = if is_cap {
                    let victim = if m.flag == MoveFlag::EnPassantCapture {
                        100
                    } else {
                        squares[m.to as usize].map(|p| value_for_ordering(p.kind)).unwrap_or(0)
                    };
                    if !is_promo && best_score + victim + delta < alpha {
                        continue;
                    }
                    let attacker = squares[m.from as usize].map(|p| value_for_ordering(p.kind)).unwrap_or(0);
                    victim * 10 - attacker + if is_promo { 100_000 } else { 0 }
                } else {
                    90_000 // non-capture promotions
                };
                if count < MAX_MOVES {
                    scored_uninit[count].write((key, m));
                    count += 1;
                }
            }
            if count == 0 {
                return best_score;
            }
            n = count;
        }
        let scored = unsafe { std::slice::from_raw_parts_mut(scored_uninit.as_mut_ptr() as *mut (i32, Move), n) };
        scored.sort_unstable_by(|a, b| b.0.cmp(&a.0));

        let us = board.side_to_move;
        let mut any_legal = false;
        for &(_key, mv) in scored.iter() {
            if !in_chk && mv.is_capture() && mv.promotion().is_none() {
                // Cheap captures (victim value >= attacker value) are never
                // losing; only ask SEE for the others.
                let victim = if mv.flag == MoveFlag::EnPassantCapture {
                    100
                } else {
                    board.squares[mv.to as usize].map(|p| value_for_ordering(p.kind)).unwrap_or(0)
                };
                let attacker = board.squares[mv.from as usize].map(|p| value_for_ordering(p.kind)).unwrap_or(0);
                if victim < attacker && see(board, mv) < 0 {
                    continue;
                }
            }
            let undo = board.make_move(mv);
            if in_check(board, us) {
                board.unmake_move(undo);
                continue;
            }
            any_legal = true;
            self.path.push(board.hash);
            let score = -self.quiescence(board, -beta, -alpha, ply + 1);
            self.path.pop();
            board.unmake_move(undo);
            if score > best_score {
                best_score = score;
            }
            if score > alpha {
                alpha = score;
            }
            if alpha >= beta {
                break;
            }
            if self.stop {
                break;
            }
        }
        if in_chk && !any_legal {
            return -(MATE_SCORE - ply as i32);
        }
        best_score
    }
}

/// Quiet-move pruning at shallow depth: futility (static score far below
/// alpha) and late-move pruning (many quiet moves already searched).
/// Never skips before one legal move is searched, so mate/stalemate is seen.
#[inline]
fn i_skip(searched_legal: &mut usize, any_legal: &mut bool, futile: bool, depth: u32, not_in_check: bool) -> bool {
    if !not_in_check || !*any_legal {
        return false;
    }
    if futile {
        return true;
    }
    depth <= 4 && *searched_legal >= 4 + 3 * depth as usize * depth as usize
}

fn has_non_pawn_material(board: &Board, color: Color) -> bool {
    let pcs = board.color_pieces(color);
    pcs[1] | pcs[2] | pcs[3] | pcs[4] != 0
}

fn pv_to_string(pv: &[Move]) -> String {
    pv.iter().map(|m| m.to_uci()).collect::<Vec<_>>().join(" ")
}

fn piece_value(kind: PieceType) -> i32 {
    match kind {
        PieceType::Pawn => 100,
        PieceType::Knight => 320,
        PieceType::Bishop => 330,
        PieceType::Rook => 500,
        PieceType::Queen => 900,
        PieceType::King => 0,
    }
}

/// Static exchange evaluation: expected material gain (centipawns) for the
/// side making `mv`, assuming both sides keep capturing on the target square
/// with their least valuable piece. Negative means a losing capture.
/// Uses the precomputed bitboard attack tables, so each exchange step is a
/// few bit operations instead of a board scan.
pub fn see(board: &Board, mv: Move) -> i32 {
    if !mv.is_capture() && mv.promotion().is_none() {
        return 0;
    }
    let Some(mover) = board.squares[mv.from as usize] else { return 0 };
    let mut pieces = *board.all_pieces();
    let mut occ_all = board.occupied();
    let ci = if mover.color == Color::White { 0 } else { 1 };
    let cap_sq = if mv.flag == MoveFlag::EnPassantCapture {
        sq(file_of(mv.to), rank_of(mv.from))
    } else {
        mv.to
    };
    let captured = board.squares[cap_sq as usize].map(|p| piece_value(p.kind)).unwrap_or(0);
    if let Some(cap) = board.squares[cap_sq as usize] {
        pieces[1 - ci][cap.kind.index()] &= !(1u64 << cap_sq);
    }
    occ_all &= !(1u64 << cap_sq);
    pieces[ci][mover.kind.index()] &= !(1u64 << mv.from);
    occ_all &= !(1u64 << mv.from);
    let placed_kind = mv.promotion().unwrap_or(mover.kind);
    pieces[ci][placed_kind.index()] |= 1u64 << mv.to;
    occ_all |= 1u64 << mv.to;
    let promo_gain = piece_value(placed_kind) - piece_value(mover.kind);

    let mut gain = [0i32; 34];
    gain[0] = captured + promo_gain;
    let mut d = 0usize;
    let mut side = mover.color.opposite();
    let mut on_kind = placed_kind;
    loop {
        let Some((from, kind)) = crate::chess::movegen::least_attacker(&pieces, occ_all, mv.to, side) else {
            break;
        };
        d += 1;
        gain[d] = piece_value(on_kind) - gain[d - 1];
        let sci = if side == Color::White { 0 } else { 1 };
        // The attacker leaves its square; the piece on `to` is captured.
        pieces[sci][kind.index()] &= !(1u64 << from);
        pieces[sci][kind.index()] |= 1u64 << mv.to;
        pieces[1 - sci][on_kind.index()] &= !(1u64 << mv.to);
        occ_all &= !(1u64 << from);
        on_kind = kind;
        side = side.opposite();
        if d >= 32 {
            break;
        }
    }
    while d > 0 {
        d -= 1;
        gain[d] = -(-gain[d]).max(gain[d + 1]);
    }
    gain[0]
}

/// Move ordering: transposition-table move first, then good captures via
/// MVV-LVA (SEE >= 0), promotions, killer moves, quiets by history, and
/// losing captures last (SEE < 0).
fn order_moves(board: &Board, moves: &mut [Move], tt_move: Option<Move>, killers: [Option<Move>; 2], counter: Option<Move>, history: &[[i32; 64]; 64]) {
    let score_of = |mv: &Move| -> i32 {
        if Some(*mv) == tt_move {
            return 1_000_000;
        }
        if mv.is_capture() {
            let victim_value = match mv.flag {
                MoveFlag::EnPassantCapture => 100,
                _ => board.squares[mv.to as usize].map(|p| value_for_ordering(p.kind)).unwrap_or(0),
            };
            let attacker_value = board.squares[mv.from as usize].map(|p| value_for_ordering(p.kind)).unwrap_or(0);
            let base = 100_000 + victim_value * 10 - attacker_value;
            // Clearly winning captures need no exchange search to sort well.
            if victim_value >= attacker_value {
                return base;
            }
            return if see(board, *mv) >= 0 { base } else { -50_000 + base / 100 };
        }
        if let Some(promo) = mv.promotion() {
            return 90_000 + value_for_ordering(promo);
        }
        if Some(*mv) == killers[0] {
            return 80_000;
        }
        if Some(*mv) == killers[1] {
            return 79_000;
        }
        if Some(*mv) == counter {
            return 70_000;
        }
        history[mv.from as usize][mv.to as usize].min(60_000)
    };
    // Compute each move's key once (sort_by_key would recompute SEE per
    // comparison) and sort a stack array: no heap allocation per node.
    let n = moves.len().min(MAX_MOVES);
    let mut keyed_uninit: [MaybeUninit<(i32, Move)>; MAX_MOVES] = [MaybeUninit::uninit(); MAX_MOVES];
    for (i, &m) in moves.iter().enumerate().take(n) {
        keyed_uninit[i].write((score_of(&m), m));
    }
    let keyed = unsafe { std::slice::from_raw_parts_mut(keyed_uninit.as_mut_ptr() as *mut (i32, Move), n) };
    keyed.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    for (i, &(_, m)) in keyed.iter().enumerate() {
        moves[i] = m;
    }
}

fn value_for_ordering(kind: PieceType) -> i32 {
    match kind {
        PieceType::Pawn => 100,
        PieceType::Knight => 320,
        PieceType::Bishop => 330,
        PieceType::Rook => 500,
        PieceType::Queen => 900,
        PieceType::King => 20_000,
    }
}
