//! Search: negamax with alpha-beta pruning, iterative deepening, simple
//! move ordering (captures via MVV-LVA before quiet moves), quiescence
//! search at the leaves, and a transposition table keyed by Zobrist hash.
//!
//! Scope note (see docs/ARCHITECTURE.md): this is the "foundational search"
//! the project spec asks to get correct before any advanced optimizations
//! (null-move pruning, late-move reductions, aspiration windows, etc. are
//! explicitly NOT IMPLEMENTED yet).

use crate::chess::board::Board;
use crate::chess::movegen::{generate_legal_moves, in_check};
use crate::chess::types::*;
use crate::evaluation::evaluate;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const MATE_SCORE: i32 = 1_000_000;
const INFINITY: i32 = 2_000_000;

#[derive(Copy, Clone, PartialEq, Eq)]
enum Bound {
    Exact,
    Lower,
    Upper,
}

#[derive(Copy, Clone)]
struct TTEntry {
    depth: u32,
    score: i32,
    bound: Bound,
    best_move: Option<Move>,
}

pub struct TranspositionTable {
    map: HashMap<u64, TTEntry>,
    /// Soft cap on stored entries, derived from the match memory budget
    /// (see src/memory/mod.rs). A HashMap is used instead of a fixed
    /// array-of-slots table for simplicity in this first prototype;
    /// replacing it with a fixed-size always-replace table is a natural
    /// follow-up once the memory budget needs to be enforced exactly.
    max_entries: usize,
}

impl TranspositionTable {
    pub fn with_capacity_entries(max_entries: usize) -> Self {
        TranspositionTable { map: HashMap::new(), max_entries }
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }
}

pub struct SearchLimits {
    pub max_depth: u32,
    pub move_time: Option<Duration>,
}

pub struct SearchResult {
    pub best_move: Option<Move>,
    pub score: i32,
    pub depth_reached: u32,
    pub nodes: u64,
}

pub struct Searcher<'a> {
    tt: &'a mut TranspositionTable,
    nodes: u64,
    start: Instant,
    time_limit: Option<Duration>,
    stop: bool,
}

impl<'a> Searcher<'a> {
    pub fn new(tt: &'a mut TranspositionTable) -> Self {
        Searcher { tt, nodes: 0, start: Instant::now(), time_limit: None, stop: false }
    }

    pub fn search(&mut self, board: &Board, limits: SearchLimits) -> SearchResult {
        self.start = Instant::now();
        self.time_limit = limits.move_time;
        self.nodes = 0;
        self.stop = false;

        let mut best_overall: Option<Move> = None;
        let mut best_score = 0;
        let mut depth_reached = 0;

        let mut scratch = board.clone();
        for depth in 1..=limits.max_depth {
            if self.time_up() {
                break;
            }
            let (score, mv) = self.negamax_root(&mut scratch, depth);
            if self.stop && depth > 1 {
                break;
            }
            best_score = score;
            best_overall = mv;
            depth_reached = depth;
            println!(
                "info depth {} score cp {} nodes {} time {} pv {}",
                depth,
                score,
                self.nodes,
                self.start.elapsed().as_millis(),
                mv.map(|m| m.to_uci()).unwrap_or_default()
            );
        }

        SearchResult { best_move: best_overall, score: best_score, depth_reached, nodes: self.nodes }
    }

    fn time_up(&mut self) -> bool {
        if let Some(limit) = self.time_limit {
            if self.start.elapsed() >= limit {
                self.stop = true;
            }
        }
        self.stop
    }

    fn negamax_root(&mut self, board: &mut Board, depth: u32) -> (i32, Option<Move>) {
        let mut moves = generate_legal_moves(board);
        if moves.is_empty() {
            let score = if in_check(board, board.side_to_move) { -MATE_SCORE } else { 0 };
            return (score, None);
        }
        order_moves(board, &mut moves, None);

        let mut best_move = moves[0];
        let mut best_score = -INFINITY;
        let mut alpha = -INFINITY;
        let beta = INFINITY;

        for mv in moves {
            let undo = board.make_move(mv);
            let score = -self.negamax(board, depth - 1, -beta, -alpha, 1);
            board.unmake_move(undo);

            if score > best_score {
                best_score = score;
                best_move = mv;
            }
            if score > alpha {
                alpha = score;
            }
            if self.time_up() {
                break;
            }
        }

        (best_score, Some(best_move))
    }

    fn negamax(&mut self, board: &mut Board, depth: u32, mut alpha: i32, beta: i32, ply: u32) -> i32 {
        self.nodes += 1;
        if self.nodes % 2048 == 0 && self.time_up() {
            return 0;
        }

        let alpha_orig = alpha;
        if let Some(entry) = self.tt.map.get(&board.hash) {
            if entry.depth >= depth {
                match entry.bound {
                    Bound::Exact => return entry.score,
                    Bound::Lower if entry.score > alpha => alpha = entry.score,
                    Bound::Upper if entry.score < beta => {
                        if entry.score <= alpha {
                            return entry.score;
                        }
                    }
                    _ => {}
                }
            }
        }

        if depth == 0 {
            return self.quiescence(board, alpha, beta);
        }

        let mut moves = generate_legal_moves(board);
        if moves.is_empty() {
            return if in_check(board, board.side_to_move) {
                -(MATE_SCORE - ply as i32)
            } else {
                0
            };
        }

        let tt_move = self.tt.map.get(&board.hash).and_then(|e| e.best_move);
        order_moves(board, &mut moves, tt_move);

        let mut best_score = -INFINITY;
        let mut best_move = moves[0];
        let mut local_alpha = alpha;

        for mv in moves {
            let undo = board.make_move(mv);
            let score = -self.negamax(board, depth - 1, -beta, -local_alpha, ply + 1);
            board.unmake_move(undo);

            if score > best_score {
                best_score = score;
                best_move = mv;
            }
            if score > local_alpha {
                local_alpha = score;
            }
            if local_alpha >= beta {
                break; // beta cutoff
            }
            if self.time_up() {
                break;
            }
        }

        let bound = if best_score <= alpha_orig {
            Bound::Upper
        } else if best_score >= beta {
            Bound::Lower
        } else {
            Bound::Exact
        };
        if self.tt.map.len() < self.tt.max_entries || self.tt.map.contains_key(&board.hash) {
            self.tt.map.insert(
                board.hash,
                TTEntry { depth, score: best_score, bound, best_move: Some(best_move) },
            );
        }

        best_score
    }

    /// Quiescence search: only explores captures (and check evasions),
    /// with a "stand pat" option, to avoid the horizon effect at leaf nodes.
    fn quiescence(&mut self, board: &mut Board, mut alpha: i32, beta: i32) -> i32 {
        self.nodes += 1;
        let stand_pat = evaluate(board);
        if stand_pat >= beta {
            return beta;
        }
        if stand_pat > alpha {
            alpha = stand_pat;
        }

        let mut moves: Vec<Move> = generate_legal_moves(board).into_iter().filter(|m| m.is_capture()).collect();
        order_moves(board, &mut moves, None);

        for mv in moves {
            let undo = board.make_move(mv);
            let score = -self.quiescence(board, -beta, -alpha);
            board.unmake_move(undo);

            if score >= beta {
                return beta;
            }
            if score > alpha {
                alpha = score;
            }
        }
        alpha
    }
}

fn piece_at(board: &Board, s: Square) -> Option<Piece> {
    board.squares[s as usize]
}

/// Simple MVV-LVA (Most Valuable Victim, Least Valuable Attacker) ordering
/// for captures, with any transposition-table move searched first.
fn order_moves(board: &Board, moves: &mut [Move], tt_move: Option<Move>) {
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
            10_000 + victim_value * 10 - attacker_value
        } else if mv.promotion().is_some() {
            5_000
        } else {
            0
        }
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
