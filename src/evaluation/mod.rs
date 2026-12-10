//! Handcrafted, explainable numerical evaluation.
//!
//! Every term below is a plain arithmetic formula over the board — no
//! learned weights, no neural network, nothing opaque. Per the project
//! spec (Section 5), this file deliberately does NOT attempt to "detect
//! forks/pins/threats" by pattern-labeling; tactical value falls out of
//! material + search, which is the only way to validate it against real
//! legal positions.
//!
//! Scores are in centipawns from White's perspective; `evaluate()` then
//! flips sign for the side to move as negamax expects.

use crate::chess::board::Board;
use crate::chess::movegen::generate_pseudo_legal_moves;
use crate::chess::types::*;

const PAWN_VALUE: i32 = 100;
const KNIGHT_VALUE: i32 = 320;
const BISHOP_VALUE: i32 = 330;
const ROOK_VALUE: i32 = 500;
const QUEEN_VALUE: i32 = 900;
const KING_VALUE: i32 = 20_000;

fn piece_value(kind: PieceType) -> i32 {
    match kind {
        PieceType::Pawn => PAWN_VALUE,
        PieceType::Knight => KNIGHT_VALUE,
        PieceType::Bishop => BISHOP_VALUE,
        PieceType::Rook => ROOK_VALUE,
        PieceType::Queen => QUEEN_VALUE,
        PieceType::King => KING_VALUE,
    }
}

// Standard piece-square tables, White's perspective, a1=index 0 .. h8=index 63
// (rank-major, matching Board::squares indexing). Black uses the
// vertically-mirrored square. Values are classic, widely published
// formula-style tables (not learned), encouraging central control and
// good development without any engine-specific tuning.
#[rustfmt::skip]
const PAWN_PST: [i32; 64] = [
     0,  0,  0,  0,  0,  0,  0,  0,
     5, 10, 10,-20,-20, 10, 10,  5,
     5, -5,-10,  0,  0,-10, -5,  5,
     0,  0,  0, 20, 20,  0,  0,  0,
     5,  5, 10, 25, 25, 10,  5,  5,
    10, 10, 20, 30, 30, 20, 10, 10,
    50, 50, 50, 50, 50, 50, 50, 50,
     0,  0,  0,  0,  0,  0,  0,  0,
];
#[rustfmt::skip]
const KNIGHT_PST: [i32; 64] = [
    -50,-40,-30,-30,-30,-30,-40,-50,
    -40,-20,  0,  5,  5,  0,-20,-40,
    -30,  5, 10, 15, 15, 10,  5,-30,
    -30,  0, 15, 20, 20, 15,  0,-30,
    -30,  5, 15, 20, 20, 15,  5,-30,
    -30,  0, 10, 15, 15, 10,  0,-30,
    -40,-20,  0,  0,  0,  0,-20,-40,
    -50,-40,-30,-30,-30,-30,-40,-50,
];
#[rustfmt::skip]
const BISHOP_PST: [i32; 64] = [
    -20,-10,-10,-10,-10,-10,-10,-20,
    -10,  5,  0,  0,  0,  0,  5,-10,
    -10, 10, 10, 10, 10, 10, 10,-10,
    -10,  0, 10, 10, 10, 10,  0,-10,
    -10,  5,  5, 10, 10,  5,  5,-10,
    -10,  0,  5, 10, 10,  5,  0,-10,
    -10,  0,  0,  0,  0,  0,  0,-10,
    -20,-10,-10,-10,-10,-10,-10,-20,
];
#[rustfmt::skip]
const ROOK_PST: [i32; 64] = [
     0,  0,  0,  5,  5,  0,  0,  0,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
     5, 10, 10, 10, 10, 10, 10,  5,
     0,  0,  0,  0,  0,  0,  0,  0,
];
#[rustfmt::skip]
const QUEEN_PST: [i32; 64] = [
    -20,-10,-10, -5, -5,-10,-10,-20,
    -10,  0,  5,  0,  0,  0,  0,-10,
    -10,  5,  5,  5,  5,  5,  0,-10,
      0,  0,  5,  5,  5,  5,  0, -5,
     -5,  0,  5,  5,  5,  5,  0, -5,
    -10,  0,  5,  5,  5,  5,  0,-10,
    -10,  0,  0,  0,  0,  0,  0,-10,
    -20,-10,-10, -5, -5,-10,-10,-20,
];
#[rustfmt::skip]
const KING_MIDDLEGAME_PST: [i32; 64] = [
     20, 30, 10,  0,  0, 10, 30, 20,
     20, 20,  0,  0,  0,  0, 20, 20,
    -10,-20,-20,-20,-20,-20,-20,-10,
    -20,-30,-30,-40,-40,-30,-30,-20,
    -30,-40,-40,-50,-50,-40,-40,-30,
    -30,-40,-40,-50,-50,-40,-40,-30,
    -30,-40,-40,-50,-50,-40,-40,-30,
    -30,-40,-40,-50,-50,-40,-40,-30,
];

fn pst_value(kind: PieceType, color: Color, square: Square) -> i32 {
    let idx = if color == Color::White {
        square as usize
    } else {
        // Mirror vertically for Black.
        let file = file_of(square);
        let rank = 7 - rank_of(square);
        (rank * 8 + file) as usize
    };
    match kind {
        PieceType::Pawn => PAWN_PST[idx],
        PieceType::Knight => KNIGHT_PST[idx],
        PieceType::Bishop => BISHOP_PST[idx],
        PieceType::Rook => ROOK_PST[idx],
        PieceType::Queen => QUEEN_PST[idx],
        PieceType::King => KING_MIDDLEGAME_PST[idx], // Endgame king PST: NOT IMPLEMENTED yet.
    }
}

struct PawnFacts {
    files_with_pawn: [u8; 8], // count of pawns per file, per color computed separately
}

fn pawn_structure_score(board: &Board, color: Color) -> i32 {
    let mut files = [0u8; 8];
    let mut pawn_squares = Vec::new();
    for s in 0..64u8 {
        if let Some(p) = board.squares[s as usize] {
            if p.color == color && p.kind == PieceType::Pawn {
                files[file_of(s) as usize] += 1;
                pawn_squares.push(s);
            }
        }
    }
    let facts = PawnFacts { files_with_pawn: files };
    let mut score = 0i32;

    // Doubled pawns: penalize every pawn beyond the first on a file.
    for count in facts.files_with_pawn {
        if count > 1 {
            score -= 15 * (count as i32 - 1);
        }
    }

    // Isolated pawns: no friendly pawn on an adjacent file.
    for &s in &pawn_squares {
        let f = file_of(s) as i32;
        let left_has = f > 0 && facts.files_with_pawn[(f - 1) as usize] > 0;
        let right_has = f < 7 && facts.files_with_pawn[(f + 1) as usize] > 0;
        if !left_has && !right_has {
            score -= 12;
        }
    }

    // Passed pawns: no enemy pawn on the same or adjacent file ahead of it.
    let enemy = color.opposite();
    for &s in &pawn_squares {
        let f = file_of(s) as i32;
        let r = rank_of(s) as i32;
        let mut blocked = false;
        for s2 in 0..64u8 {
            if let Some(p) = board.squares[s2 as usize] {
                if p.color == enemy && p.kind == PieceType::Pawn {
                    let f2 = file_of(s2) as i32;
                    let r2 = rank_of(s2) as i32;
                    if (f2 - f).abs() <= 1 {
                        let ahead = if color == Color::White { r2 > r } else { r2 < r };
                        if ahead {
                            blocked = true;
                            break;
                        }
                    }
                }
            }
        }
        if !blocked {
            let advancement = if color == Color::White { r } else { 7 - r };
            score += 10 + 6 * advancement; // further advanced passed pawns are worth more
        }
    }

    score
}

fn mobility_score(board: &Board, color: Color) -> i32 {
    if board.side_to_move == color {
        generate_pseudo_legal_moves(board).len() as i32
    } else {
        // Evaluate mobility for the side not currently to move by
        // temporarily flipping side_to_move on a scratch copy.
        let mut scratch = board.clone();
        scratch.side_to_move = color;
        generate_pseudo_legal_moves(&scratch).len() as i32
    }
}

fn king_safety_score(board: &Board, color: Color) -> i32 {
    let Some(ks) = board.king_square(color) else { return 0 };
    let f = file_of(ks) as i32;
    let r = rank_of(ks) as i32;
    let shield_rank = if color == Color::White { r + 1 } else { r - 1 };
    let mut shield = 0;
    if (0..8).contains(&shield_rank) {
        for df in [-1, 0, 1] {
            let sf = f + df;
            if (0..8).contains(&sf) {
                if let Some(p) = board.squares[sq(sf as u8, shield_rank as u8) as usize] {
                    if p.color == color && p.kind == PieceType::Pawn {
                        shield += 1;
                    }
                }
            }
        }
    }
    shield * 8 // small bonus per nearby pawn shield; crude but explainable
}

fn bishop_pair_score(board: &Board, color: Color) -> i32 {
    let bishops = board
        .squares
        .iter()
        .filter(|p| matches!(p, Some(pc) if pc.color == color && pc.kind == PieceType::Bishop))
        .count();
    if bishops >= 2 {
        30
    } else {
        0
    }
}

/// Full static evaluation from White's perspective, in centipawns.
pub fn evaluate_white_perspective(board: &Board) -> i32 {
    let mut score = 0i32;
    for s in 0..64u8 {
        if let Some(p) = board.squares[s as usize] {
            let sign = if p.color == Color::White { 1 } else { -1 };
            score += sign * piece_value(p.kind);
            score += sign * pst_value(p.kind, p.color, s);
        }
    }
    score += pawn_structure_score(board, Color::White) - pawn_structure_score(board, Color::Black);
    score += (mobility_score(board, Color::White) - mobility_score(board, Color::Black)) * 2;
    score += king_safety_score(board, Color::White) - king_safety_score(board, Color::Black);
    score += bishop_pair_score(board, Color::White) - bishop_pair_score(board, Color::Black);
    score
}

/// Evaluation from the perspective of the side to move, as negamax search expects.
pub fn evaluate(board: &Board) -> i32 {
    let white_perspective = evaluate_white_perspective(board);
    match board.side_to_move {
        Color::White => white_perspective,
        Color::Black => -white_perspective,
    }
}
