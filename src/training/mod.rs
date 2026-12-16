//! Self-play training loop.
//!
//! The engine plays games against itself using hill-climbing on evaluation
//! weights. Each iteration perturbs the current best parameters, plays a
//! match against the incumbent, and adopts the perturbation if it wins more
//! often. Learned weights are persisted to `data/trained_eval.json` and
//! automatically loaded on startup.

use crate::chess::board::Board;
use crate::chess::movegen::{generate_legal_moves, game_status, GameStatus};
use crate::chess::types::*;
use crate::evaluation::{set_params, EvalParams};
use crate::search::{SearchLimits, Searcher, TranspositionTable};

/// Simple xorshift64* PRNG — no external dependencies needed.
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Rng { state: seed }
    }

    fn next(&mut self) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state.wrapping_mul(0xFF51AFD7ED558CCD)
    }

    fn range(&mut self, min: i32, max: i32) -> i32 {
        min + (self.next() as u64 % (max - min) as u64) as i32
    }
}

#[derive(Clone, Copy, PartialEq)]
enum GameResult {
    WhiteWon,
    BlackWon,
    Draw,
}

/// Apply a small random perturbation to a copy of the params.
fn perturb(params: &EvalParams, rng: &mut Rng) -> EvalParams {
    let mut p = params.clone();

    let nudge = |v: i32, rng: &mut Rng| -> i32 {
        if v == 0 { return 0; }
        let delta = rng.range(-5, 6);
        v + (v * delta / 100)
    };

    for value in p.mg_value.iter_mut() {
        *value = nudge(*value, rng);
    }
    for value in p.eg_value.iter_mut() {
        *value = nudge(*value, rng);
    }
    p.bishop_pair_mg = nudge(p.bishop_pair_mg, rng);
    p.bishop_pair_eg = nudge(p.bishop_pair_eg, rng);
    p.doubled_mg = nudge(p.doubled_mg, rng);
    p.doubled_eg = nudge(p.doubled_eg, rng);
    p.isolated_mg = nudge(p.isolated_mg, rng);
    p.isolated_eg = nudge(p.isolated_eg, rng);
    p.rook_open_mg = nudge(p.rook_open_mg, rng);
    p.rook_open_eg = nudge(p.rook_open_eg, rng);
    p.rook_semi_mg = nudge(p.rook_semi_mg, rng);
    p.rook_semi_eg = nudge(p.rook_semi_eg, rng);
    p.mobility_mg = nudge(p.mobility_mg, rng);
    p.mobility_eg = nudge(p.mobility_eg, rng);
    p.king_shield_per_pawn = nudge(p.king_shield_per_pawn, rng);
    p.attack_weight = nudge(p.attack_weight, rng);
    p.tempo = nudge(p.tempo, rng);

    for table in p.mg_pst.iter_mut() {
        for entry in table.iter_mut() {
            *entry += rng.range(-3, 4);
        }
    }
    for table in p.eg_pst.iter_mut() {
        for entry in table.iter_mut() {
            *entry += rng.range(-3, 4);
        }
    }

    p
}

/// Play a single game: White uses `white_params`, Black uses `black_params`.
fn play_game(
    white_params: &EvalParams,
    black_params: &EvalParams,
    _rng: &mut Rng,
) -> GameResult {
    let mut board = Board::startpos();
    let mut move_count = 0u32;

    loop {
        move_count += 1;
        if move_count > 300 {
            return GameResult::Draw;
        }

        let side = board.side_to_move;
        let params = if side == Color::White {
            white_params
        } else {
            black_params
        };
        set_params(params.clone());

        let mut tt = TranspositionTable::with_capacity_entries(1 << 14);
        let mut searcher = Searcher::new(&mut tt);
        let limits = SearchLimits { max_depth: 4, move_time: None };
        let result = searcher.search(&board, limits);

        let mv = match result.best_move {
            Some(m) => m,
            None => return GameResult::Draw,
        };

        let legal_moves = generate_legal_moves(&board);
        if !legal_moves.iter().any(|m| m.to_uci() == mv.to_uci()) {
            return GameResult::Draw;
        }

        let undo = board.make_move(mv);

        match game_status(&board) {
            GameStatus::Checkmate(_loser) => {
                board.unmake_move(undo);
                if side == Color::White {
                    return GameResult::WhiteWon;
                } else {
                    return GameResult::BlackWon;
                }
            }
            GameStatus::Stalemate => {
                board.unmake_move(undo);
                return GameResult::Draw;
            }
            GameStatus::DrawByFiftyMoveRule => {
                board.unmake_move(undo);
                return GameResult::Draw;
            }
            _ => {}
        }

        board.unmake_move(undo);
        board.make_move(mv);
    }
}

/// Play a match: best vs candidate, alternating colors.
fn play_match(
    best: &EvalParams,
    candidate: &EvalParams,
    games_per_side: u32,
    rng: &mut Rng,
) -> (u32, u32, u32) {
    let mut candidate_wins = 0u32;
    let mut best_wins = 0u32;
    let mut draws = 0u32;

    for i in 0..games_per_side {
        match play_game(candidate, best, rng) {
            GameResult::WhiteWon => candidate_wins += 1,
            GameResult::BlackWon => best_wins += 1,
            GameResult::Draw => draws += 1,
        }

        match play_game(best, candidate, rng) {
            GameResult::WhiteWon => best_wins += 1,
            GameResult::BlackWon => candidate_wins += 1,
            GameResult::Draw => draws += 1,
        }

        if (i + 1) % 5 == 0 {
            println!(
                "  Match progress: {}/{} games, candidate wins: {}, best wins: {}, draws: {}",
                (i + 1) * 2,
                games_per_side * 2,
                candidate_wins,
                best_wins,
                draws
            );
        }
    }

    (candidate_wins, best_wins, draws)
}

/// Run self-play training for `iterations` rounds.
pub fn train(iterations: u32, games_per_match: u32) {
    let mut best = EvalParams::load();
    let mut rng = Rng::new(0x9E3779B97F4A7C15);

    println!("ChessGW Self-Play Training");
    println!("==========================");
    println!("Iterations: {}", iterations);
    println!("Games per match: {}", games_per_match);
    println!();

    for iteration in 0..iterations {
        let candidate = perturb(&best, &mut rng);

        println!(
            "Iteration {}/{}: testing perturbed params...",
            iteration + 1,
            iterations
        );

        let (cand_wins, best_wins, draws) = play_match(&best, &candidate, games_per_match, &mut rng);
        let total = cand_wins + best_wins + draws;
        let win_rate = if total > 0 { cand_wins as f64 / total as f64 } else { 0.0 };

        println!(
            "  Result: candidate won {}, best won {}, draws {} (win rate: {:.1}%)",
            cand_wins, best_wins, draws, win_rate * 100.0
        );

        if win_rate > 0.55 {
            println!("  >> Candidate adopted as new best!");
            best = candidate;
            if let Err(e) = best.save() {
                eprintln!("  >> Failed to save params: {}", e);
            } else {
                println!("  >> Params saved to {}", EvalParams::PATH);
            }
        } else {
            println!("  >> Candidate rejected, keeping incumbent.");
        }
        println!();
    }

    println!("Training complete. Best params saved to {}", EvalParams::PATH);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perturb_changes_some_weights() {
        let base = EvalParams::default();
        let mut rng = Rng::new(42);
        let perturbed = perturb(&base, &mut rng);
        let changed = base.mg_value != perturbed.mg_value
            || base.eg_value != perturbed.eg_value
            || base.bishop_pair_mg != perturbed.bishop_pair_mg;
        assert!(changed, "perturbation should change at least one weight");
    }

    #[test]
    fn play_game_terminates() {
        let params = EvalParams::default();
        let mut rng = Rng::new(123);
        let result = play_game(&params, &params, &mut rng);
        assert!(
            result == GameResult::WhiteWon
                || result == GameResult::BlackWon
                || result == GameResult::Draw,
            "game should terminate"
        );
    }
}