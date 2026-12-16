//! Search: negamax alpha-beta with iterative deepening and a fixed-size
//! transposition table, principal variation search, late move reductions,
//! null-move pruning, check extensions, killer/history ordering, a
//! corrected quiescence search (no stand-pat while in check), repetition
//! and fifty-move awareness, and a multi-PV root that reports the top
//! candidate moves with predicted reply lines.
//!
//! All of this is classical "plain search": no neural network and no
//! multi-threading.

use crate::chess::board::{Board, NullUndo};
use crate::chess::movegen::{generate_legal_moves, in_check};
use crate::chess::types::*;
use crate::evaluation::{choose_plan, evaluate, Plan};
use std::time::{Duration, Instant};

pub const MATE_SCORE: i32 = 1_000_000;
const MATE_THRESHOLD: i32 = 900_000;
const INFINITY: i32 = 2_000_000;
const MAX_PLY: usize = 64;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Bound {
    Exact,
    Lower,
    Upper,
}

#[derive(Copy, Clone)]
struct TTEntry {
    depth: u16,
    score: i32,
    bound: Bound,
    best_move: Option<Move>,
    age: u8,
    occupied: bool,
}

impl Default for TTEntry {
    fn default() -> Self {
        TTEntry { depth: 0, score: 0, bound: Bound::Exact, best_move: None, age: 0, occupied: false }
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
        if e.occupied {
            Some(e)
        } else {
            None
        }
    }

    fn store(&mut self, hash: u64, depth: u32, score: i32, bound: Bound, mv: Option<Move>) {
        let idx = (hash as usize) % self.entries.len();
        let entry = &mut self.entries[idx];
        let replace = !entry.occupied || entry.age != self.age || entry.depth as u32 <= depth;
        if replace {
            *entry = TTEntry {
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

        let k = opts.multi_pv.max(1).min(root_moves.len().max(1));
        let mut best_lines: Vec<RootLine> = Vec::new();
        let mut best_score = 0;
        let mut depth_reached = 0;
        let mut rng = opts.rng_state;
        let mut final_pick: Option<RootLine> = None;

        for depth in 1..=limits.max_depth {
            if self.time_up() {
                break;
            }
            let lines = self.search_root_at_depth(board, depth, &root_moves, k, &opts);
            if self.stop && depth > 1 {
                break;
            }
            if lines.is_empty() {
                break;
            }
            depth_reached = depth;
            best_lines = lines;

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
    fn search_root_at_depth(&mut self, board: &Board, depth: u32, root_moves: &[Move], k: usize, opts: &SearchOptions) -> Vec<RootLine> {
        let mut chosen: Vec<RootLine> = Vec::new();
        let mut excluded: Vec<Move> = Vec::new();
        let mut scratch = board.clone();

        for _pass in 0..k {
            let mut moves: Vec<Move> = root_moves.iter().copied().filter(|m| !excluded.contains(m)).collect();
            if moves.is_empty() {
                break;
            }
            let tt_move = self.tt.probe(board.hash).and_then(|e| e.best_move);
            order_moves(&scratch, &mut moves, tt_move, self.killers[0], &self.history);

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
                // Collect the principal variation of the child node found by
                // the full-window search before unmaking.
                let child_len = self.pv_len[1];
                let mut child_pv: Vec<Move> = Vec::with_capacity(child_len);
                for i in 0..child_len {
                    if let Some(m) = self.pv[1][i] {
                        child_pv.push(m);
                    }
                }
                self.path.pop();
                scratch.unmake_move(undo);

                if self.stop && depth > 1 {
                    break;
                }
                let mut adjusted = raw_score + bonus;
                if repeated && adjusted <= 0 {
                    // Strongly avoid walking into a draw by repetition when
                    // the position is not clearly winning.
                    adjusted -= 80;
                }
                if adjusted > best_score {
                    best_score = adjusted;
                    best_mv = Some(mv);
                    let mut pv = vec![mv];
                    if raw_score > alpha || first {
                        pv.extend(child_pv.iter().copied());
                    } else {
                        pv.extend(std::iter::once(()).flat_map(|_| child_pv.iter().copied()));
                    }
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

        // Null-move pruning: if passing the turn still beats beta, cut off.
        if allow_null && !in_chk && depth >= 3 && ply > 0 && beta < MATE_THRESHOLD && has_non_pawn_material(board, board.side_to_move) {
            let eval = evaluate(board);
            if eval >= beta {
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

        let mut moves = generate_legal_moves(board);
        if moves.is_empty() {
            return if in_chk { -(MATE_SCORE - ply as i32) } else { 0 };
        }
        let killers = if (ply as usize) < MAX_PLY { self.killers[ply as usize] } else { [None; 2] };
        order_moves(board, &mut moves, tt_move, killers, &self.history);

        let mut best_score = -INFINITY;
        let mut best_move = moves[0];
        let mut local_alpha = alpha;
        let mut quiets_tried: Vec<Move> = Vec::new();

        for (i, &mv) in moves.iter().enumerate() {
            let is_quiet = !mv.is_capture() && mv.promotion().is_none();
            let undo = board.make_move(mv);
            let child_hash = board.hash;
            let repeated = self.path.contains(&child_hash);
            self.path.push(child_hash);

            let mut score;
            if i == 0 {
                score = -self.negamax(board, depth - 1, -beta, -local_alpha, ply + 1, true);
            } else {
                let mut reduction = 0u32;
                if depth >= 3 && i >= 3 && is_quiet && !in_chk {
                    reduction = 1;
                    if i >= 6 && depth >= 4 {
                        reduction += 1;
                    }
                    if ply >= 1 && depth >= 5 {
                        reduction += 1;
                    }
                    // Do not reduce past the horizon too much.
                    reduction = reduction.min(depth.saturating_sub(2));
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

        if best_score > alpha_orig && best_score < beta {
            for q in &quiets_tried {
                if *q != best_move {
                    let h = &mut self.history[q.from as usize][q.to as usize];
                    *h = (*h - depth as i32).max(-100_000);
                }
            }
            let h = &mut self.history[best_move.from as usize][best_move.to as usize];
            *h = (*h + (depth as i32) * (depth as i32)).min(100_000);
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
    /// when in check, without a stand-pat option).
    fn quiescence(&mut self, board: &mut Board, mut alpha: i32, beta: i32, ply: u32) -> i32 {
        self.nodes += 1;
        if self.nodes % 2048 == 0 && self.time_up() {
            return 0;
        }
        if ply as usize >= MAX_PLY - 1 {
            return evaluate(board);
        }
        let in_chk = in_check(board, board.side_to_move);
        let mut best_score;
        if !in_chk {
            // Draw by fifty-move rule is evaluated as a draw at the leaf.
            if board.halfmove_clock >= 100 {
                return 0;
            }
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

        let mut moves: Vec<Move> = generate_legal_moves(board);
        if in_chk {
            if moves.is_empty() {
                return -(MATE_SCORE - ply as i32);
            }
        } else {
            moves.retain(|m| m.is_capture() || m.promotion().is_some());
        }
        if moves.is_empty() {
            return best_score;
        }
        let killers = if (ply as usize) < MAX_PLY { self.killers[ply as usize] } else { [None; 2] };
        order_moves(board, &mut moves, None, killers, &self.history);

        for mv in moves {
            let undo = board.make_move(mv);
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

fn piece_at(board: &Board, s: Square) -> Option<Piece> {
    board.squares[s as usize]
}

/// Move ordering: transposition-table move first, then captures via
/// MVV-LVA, promotions, killer moves and the history heuristic.
fn order_moves(board: &Board, moves: &mut [Move], tt_move: Option<Move>, killers: [Option<Move>; 2], history: &[[i32; 64]; 64]) {
    let score_of = |mv: &Move| -> i32 {
        if Some(*mv) == tt_move {
            return 1_000_000;
        }
        if mv.is_capture() {
            let victim_value = match mv.flag {
                MoveFlag::EnPassantCapture => 100,
                _ => piece_at(board, mv.to).map(|p| value_for_ordering(p.kind)).unwrap_or(0),
            };
            let attacker_value = piece_at(board, mv.from).map(|p| value_for_ordering(p.kind)).unwrap_or(0);
            return 100_000 + victim_value * 10 - attacker_value;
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
