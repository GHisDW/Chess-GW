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
use crate::chess::movegen::{generate_legal_moves, generate_pseudo_legal_moves, in_check};
use crate::chess::types::*;
use crate::evaluation::{choose_plan, evaluate, Plan};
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
    age: u8,
}

impl TranspositionTable {
    pub fn with_capacity_entries(max_entries: usize) -> Self {
        TranspositionTable { entries: vec![TTEntry::default(); max_entries.max(1)], age: 0 }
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

    fn probe(&self, hash: u64) -> Option<TTEntry> {
        let e = self.entries[(hash as usize) % self.entries.len()];
        // A full key check prevents wrong scores from hash collisions.
        if e.occupied && e.key == hash {
            Some(e)
        } else {
            None
        }
    }

    fn store(&mut self, hash: u64, depth: u32, score: i32, bound: Bound, mv: Option<Move>) {
        let idx = (hash as usize) % self.entries.len();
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
        self.path.clear();
        for h in &opts.history {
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
            let mut lines = self.search_root_at_depth(board, depth, &root_moves, k, &opts, &prev_scores);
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

    /// Multi-PV root search at one depth: repeat the root loop, excluding
    /// already-chosen moves, to get exact scores for the top K moves.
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
        let mut scratch = board.clone();

        for pass in 0..k {
            let mut moves: Vec<Move> = root_moves.iter().copied().filter(|m| !excluded.contains(m)).collect();
            if moves.is_empty() {
                break;
            }
            if pass == 0 && !prev_scores.is_empty() {
                moves.sort_by_key(|m| {
                    std::cmp::Reverse(prev_scores.iter().find(|(pm, _)| pm == m).map(|(_, s)| *s).unwrap_or(i32::MIN))
                });
            } else {
                let tt_move = self.tt.probe(board.hash).and_then(|e| e.best_move);
                order_moves(&scratch, &mut moves, tt_move, self.killers[0], &self.history);
            }

            let mut alpha = -INFINITY;
            let beta = INFINITY;
            let mut best_score = -INFINITY;
            let mut best_mv: Option<Move> = None;
            let mut best_pv: Vec<Move> = Vec::new();
            let mut first = true;

            for mv in moves {
                let bonus = self.bonus_for(mv, opts);
                let undo = scratch.make_move(mv);
                let child_hash = scratch.hash;
                let repeated = self.path.contains(&child_hash);
                self.path.push(child_hash);
                let raw_score = if first {
                    -self.negamax(&mut scratch, depth.saturating_sub(1), -beta, -alpha, 1, true)
                } else {
                    let reduced = -self.negamax(&mut scratch, depth.saturating_sub(1), -alpha - 1, -alpha, 1, true);
                    if reduced > alpha && !self.stop {
                        -self.negamax(&mut scratch, depth.saturating_sub(1), -beta, -alpha, 1, true)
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
                    // continuation: treat the repeated move as slightly
                    // worse than a draw so the engine only takes it when all
                    // other moves are even worse.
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
                first = false;
                if self.time_up() {
                    break;
                }
            }

            if let Some(mv) = best_mv {
                chosen.push(RootLine { mv, score: best_score, pv: best_pv });
                excluded.push(mv);
            } else {
                break;
            }
            if self.stop {
                break;
            }
        }
        chosen
    }

    fn negamax(&mut self, board: &mut Board, depth: u32, alpha: i32, beta: i32, ply: u32, allow_null: bool) -> i32 {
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
            let cur = board.hash;
            if self.path.len() >= 2 && self.path[..self.path.len() - 1].iter().any(|&h| h == cur) {
                return 0;
            }
        }

        let alpha_orig = alpha;
        let in_chk = in_check(board, board.side_to_move);
        let mut tt_move: Option<Move> = None;
        if let Some(entry) = self.tt.probe(board.hash) {
            tt_move = entry.best_move;
            if entry.depth as u32 >= depth {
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
        if allow_null && !in_chk && depth >= 3 && ply > 0 && beta < MATE_THRESHOLD && has_non_pawn_material(board, board.side_to_move) {
            if static_eval >= beta {
                let reduction = 2 + depth / 6;
                let null_depth = depth.saturating_sub(1).saturating_sub(reduction);
                self.path.push(0); // null move placeholder; do not treat as repetition
                let undo: NullUndo = board.make_null_move();
                let score = -self.negamax(board, null_depth, -beta, -beta + 1, ply + 1, false);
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

        let mut moves = generate_pseudo_legal_moves(board);
        if moves.is_empty() {
            return if in_chk { -(MATE_SCORE - ply as i32) } else { 0 };
        }
        let killers = if (ply as usize) < MAX_PLY { self.killers[ply as usize] } else { [None; 2] };
        order_moves(board, &mut moves, tt_move, killers, &self.history);

        let us = board.side_to_move;
        let mut best_score = -INFINITY;
        let mut best_move = moves[0];
        let mut local_alpha = alpha;
        let mut quiets_tried: Vec<Move> = Vec::new();
        let mut any_legal = false;
        // Number of legal moves already searched at this node (pseudo-legal
        // lists can start with illegal moves from pinned pieces).
        let mut searched_legal = 0usize;

        for &mv in moves.iter() {
            let is_quiet = !mv.is_capture() && mv.promotion().is_none();
            let undo = board.make_move(mv);
            if in_check(board, us) {
                // Illegal: leaves our own king in check.
                board.unmake_move(undo);
                continue;
            }
            any_legal = true;
            let child_hash = board.hash;
            let repeated = self.path.contains(&child_hash);

            let i = searched_legal;
            searched_legal += 1;
            self.path.push(child_hash);
            let mut score;
            if i == 0 {
                score = -self.negamax(board, depth - 1, -beta, -local_alpha, ply + 1, true);
            } else {
                let mut reduction = 0u32;
                if depth >= 3 && i >= 3 && is_quiet && !in_chk {
                    let child_in_check = in_check(board, board.side_to_move);
                    if !child_in_check {
                        reduction = 1;
                        if i >= 8 && depth >= 5 {
                            reduction += 1;
                        }
                        if i >= 16 && depth >= 7 {
                            reduction += 1;
                        }
                        reduction = reduction.min(depth.saturating_sub(2));
                    }
                }
                score = -self.negamax(board, depth - 1 - reduction, -local_alpha - 1, -local_alpha, ply + 1, true);
                if score > local_alpha && !self.stop {
                    score = -self.negamax(board, depth - 1, -beta, -local_alpha, ply + 1, true);
                }
            }
            if repeated && score > 0 {
                score = 0;
            }
            let child_len = self.pv_len[(ply + 1) as usize];
            let mut child_pv: Vec<Move> = Vec::with_capacity(child_len);
            for j in 0..child_len {
                if let Some(m) = self.pv[(ply + 1) as usize][j] {
                    child_pv.push(m);
                }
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
                for m in child_pv.into_iter().take(MAX_PLY - 1) {
                    self.pv[p][n] = Some(m);
                    n += 1;
                }
                for cell in self.pv[p][n..].iter_mut() {
                    *cell = None;
                }
                self.pv_len[p] = n;
            }
            if local_alpha >= beta {
                if is_quiet {
                    self.store_killer(ply as usize, mv);
                    let b = (depth as i32) * (depth as i32);
                    {
                        let h = &mut self.history[mv.from as usize][mv.to as usize];
                        *h = (*h + b).min(100_000);
                    }
                    for q in &quiets_tried {
                        if *q != mv {
                            let h = &mut self.history[q.from as usize][q.to as usize];
                            *h = (*h - b).max(-100_000);
                        }
                    }
                }
                break;
            }
            if is_quiet {
                quiets_tried.push(mv);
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
        let cur = board.hash;
        if ply > 0 && self.path.len() >= 2 && self.path[..self.path.len() - 1].iter().any(|&h| h == cur) {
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

        let mut moves: Vec<Move> = generate_pseudo_legal_moves(board);
        if in_chk {
            if moves.is_empty() {
                return -(MATE_SCORE - ply as i32);
            }
        } else {
            let delta = 200;
            let squares = board.squares;
            moves.retain(|m| {
                let is_cap = m.is_capture();
                let is_promo = m.promotion().is_some();
                if !is_cap && !is_promo {
                    return false;
                }
                if is_cap && !is_promo {
                    let victim = if m.flag == MoveFlag::EnPassantCapture {
                        100
                    } else {
                        squares[m.to as usize].map(|p| piece_value(p.kind)).unwrap_or(0)
                    };
                    if best_score + victim + delta < alpha {
                        return false;
                    }
                }
                true
            });
            if moves.is_empty() {
                return best_score;
            }
        }

        let mut scored: Vec<(i32, i32, Move)> = moves
            .iter()
            .map(|&m| {
                let s = see(board, m);
                let key = if m.is_capture() {
                    let victim = if m.flag == MoveFlag::EnPassantCapture {
                        100
                    } else {
                        board.squares[m.to as usize].map(|p| value_for_ordering(p.kind)).unwrap_or(0)
                    };
                    let attacker = board.squares[m.from as usize].map(|p| value_for_ordering(p.kind)).unwrap_or(0);
                    victim * 10 - attacker
                } else {
                    0
                };
                (s, key, m)
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));

        let us = board.side_to_move;
        let mut any_legal = false;
        for (see_value, _key, mv) in scored {
            if !in_chk && mv.is_capture() && see_value < 0 {
                continue;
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

fn has_non_pawn_material(board: &Board, color: Color) -> bool {
    board.squares.iter().any(|slot| {
        matches!(slot, Some(p) if p.color == color && !matches!(p.kind, PieceType::Pawn | PieceType::King))
    })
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

fn in_board(f: i32, r: i32) -> bool {
    (0..8).contains(&f) && (0..8).contains(&r)
}

/// Least valuable piece of `by` that attacks `to` on the given occupancy.
fn least_valuable_attacker(occ: &[Option<Piece>; 64], to: Square, by: Color) -> Option<(Square, PieceType)> {
    let tf = file_of(to) as i32;
    let tr = rank_of(to) as i32;
    let mut best: Option<(i32, Square, PieceType)> = None;
    let consider = |from: Square, kind: PieceType, best: &mut Option<(i32, Square, PieceType)>| {
        let v = piece_value(kind);
        if best.map_or(true, |(bv, _, _)| v < bv) {
            *best = Some((v, from, kind));
        }
    };

    // Pawns.
    let pr = if by == Color::White { tr - 1 } else { tr + 1 };
    for df in [-1i32, 1] {
        let f = tf + df;
        if in_board(f, pr) {
            let from = sq(f as u8, pr as u8);
            if let Some(p) = occ[from as usize] {
                if p.color == by && p.kind == PieceType::Pawn {
                    consider(from, PieceType::Pawn, &mut best);
                }
            }
        }
    }
    // Knights.
    const KNIGHT_OFFSETS: [(i32, i32); 8] = [
        (1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2),
    ];
    for (df, dr) in KNIGHT_OFFSETS {
        let (f, r) = (tf + df, tr + dr);
        if in_board(f, r) {
            let from = sq(f as u8, r as u8);
            if let Some(p) = occ[from as usize] {
                if p.color == by && p.kind == PieceType::Knight {
                    consider(from, PieceType::Knight, &mut best);
                }
            }
        }
    }
    // Kings are ignored on purpose: a king "capture" is illegal when the
    // square is defended, and treating it as a cheap attacker would make
    // SEE overestimate exchanges next to a king.
    // Sliding pieces: bishops/queens on diagonals, rooks/queens on lines.
    const DIAGS: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
    const LINES: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    for (dirs, diagonal) in [(DIAGS, true), (LINES, false)] {
        for (df, dr) in dirs {
            let mut f = tf + df;
            let mut r = tr + dr;
            while in_board(f, r) {
                let from = sq(f as u8, r as u8);
                if let Some(p) = occ[from as usize] {
                    if p.color == by {
                        let ok = if diagonal {
                            p.kind == PieceType::Bishop || p.kind == PieceType::Queen
                        } else {
                            p.kind == PieceType::Rook || p.kind == PieceType::Queen
                        };
                        if ok {
                            consider(from, p.kind, &mut best);
                        }
                    }
                    break;
                }
                f += df;
                r += dr;
            }
        }
    }
    best.map(|(_, from, kind)| (from, kind))
}

fn see_rec(mut occ: [Option<Piece>; 64], to: Square, on_kind: PieceType, side: Color, depth: u32) -> i32 {
    if depth == 0 {
        return 0;
    }
    let Some((from, kind)) = least_valuable_attacker(&occ, to, side) else {
        return 0;
    };
    let gain = piece_value(on_kind);
    occ[from as usize] = None;
    occ[to as usize] = Some(Piece { color: side, kind });
    let rec = see_rec(occ, to, kind, side.opposite(), depth - 1);
    (gain - rec).max(0)
}

/// Static exchange evaluation: expected material gain (centipawns) for the
/// side making `mv`, assuming both sides keep capturing on the target square
/// with their least valuable piece. Negative means a losing capture.
pub fn see(board: &Board, mv: Move) -> i32 {
    if !mv.is_capture() && mv.promotion().is_none() {
        return 0;
    }
    let Some(mover) = board.squares[mv.from as usize] else { return 0 };
    let mut occ = board.squares;
    let cap_sq = if mv.flag == MoveFlag::EnPassantCapture {
        sq(file_of(mv.to), rank_of(mv.from))
    } else {
        mv.to
    };
    let captured = occ[cap_sq as usize].map(|p| piece_value(p.kind)).unwrap_or(0);
    occ[mv.from as usize] = None;
    if mv.flag == MoveFlag::EnPassantCapture {
        occ[cap_sq as usize] = None;
    }
    let placed_kind = mv.promotion().unwrap_or(mover.kind);
    occ[mv.to as usize] = Some(Piece { color: mover.color, kind: placed_kind });
    let promo_gain = piece_value(placed_kind) - piece_value(mover.kind);
    let rec = see_rec(occ, mv.to, placed_kind, mover.color.opposite(), 24);
    captured + promo_gain - rec
}

/// Move ordering: transposition-table move first, then good captures via
/// MVV-LVA (SEE >= 0), promotions, killer moves, quiets by history, and
/// losing captures last (SEE < 0).
fn order_moves(board: &Board, moves: &mut [Move], tt_move: Option<Move>, killers: [Option<Move>; 2], history: &[[i32; 64]; 64]) {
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
        history[mv.from as usize][mv.to as usize].min(60_000)
    };
    moves.sort_by_key(|m| std::cmp::Reverse(score_of(m)));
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
