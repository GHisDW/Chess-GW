//! Small built-in opening book for variety and early-game safety.
//!
//! The book is a set of well-known main lines. It is indexed by position
//! (piece placement, side to move, castling rights), so it works no matter
//! whether the GUI sends `position startpos moves ...` or `position fen ...`.
//! At any book position all listed next moves are candidates; the searcher
//! evaluates them and the UCI layer picks among near-equal candidates with a
//! seeded random choice, so the engine plays different openings from game to
//! game.

use crate::chess::board::Board;
use crate::chess::movegen::generate_legal_moves;
use crate::chess::types::{Color, Move, PieceType};
use std::collections::HashMap;

pub struct OpeningBook {
    /// key3 -> list of (uci move, line name)
    positions: HashMap<String, Vec<(String, String)>>,
}

impl OpeningBook {
    pub fn builtin() -> Self {
        let mut positions: HashMap<String, Vec<(String, String)>> = HashMap::new();
        for (name, moves) in BOOK_LINES {
            let mut board = Board::startpos();
            let mut ok = true;
            for uci in moves.iter() {
                let legal = generate_legal_moves(&board);
                let Some(mv) = legal.into_iter().find(|m| m.to_uci() == *uci) else {
                    ok = false;
                    break;
                };
                let key = board.key3();
                let entry = positions.entry(key).or_default();
                if !entry.iter().any(|(m, _)| m == uci) {
                    entry.push((uci.to_string(), name.to_string()));
                }
                board.make_move(mv);
            }
            if !ok {
                eprintln!("info string book line skipped: {name}");
            }
        }
        OpeningBook { positions }
    }

    /// Legal book moves for this exact position, with the line name.
    pub fn candidates(&self, board: &Board) -> Vec<(Move, String)> {
        let Some(entries) = self.positions.get(&board.key3()) else {
            return Vec::new();
        };
        let legal = generate_legal_moves(board);
        let mut out = Vec::new();
        for (uci, name) in entries {
            if let Some(mv) = legal.iter().find(|m| m.to_uci() == *uci) {
                out.push((*mv, name.clone()));
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }
}

/// Check that a move is a pawn move or capture; used nowhere else but kept
/// private to avoid warnings about unused imports changing over time.
#[allow(dead_code)]
fn is_pawn_or_piece(mv: &Move) -> bool {
    let _ = (Color::White, PieceType::Pawn);
    mv.is_capture()
}

/// Well-known opening lines (UCI moves). Short lines so the engine leaves
/// the book early and plays chess on its own. Entries cover different first
/// moves for White and different defences for Black.
pub const BOOK_LINES: &[(&str, &[&str])] = &[
    // --- 1. e4 e5 ---
    ("Italian Game", &["e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "f8c5", "d2d3", "g8f6", "b1c3", "d7d6"]),
    ("Ruy Lopez", &["e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5a4", "g8f6", "e1g1", "f8e7"]),
    ("Scotch Game", &["e2e4", "e7e5", "g1f3", "b8c6", "d2d4", "e5d4", "f3d4", "g8f6", "b1c3", "f8b4"]),
    ("Vienna Game", &["e2e4", "e7e5", "b1c3", "b8c6", "f1c4", "g8f6", "d2d3", "f8c5"]),
    ("King's Gambit", &["e2e4", "e7e5", "f2f4", "e5f4", "g1f3", "g7g5", "h2h4", "g5g4"]),
    ("Four Knights", &["e2e4", "e7e5", "g1f3", "b8c6", "b1c3", "g8f6", "f1b5", "f8b4"]),
    ("Petrov Defence", &["e2e4", "e7e5", "g1f3", "g8f6", "f3e5", "d7d6", "e5f3", "f6e4"]),
    // --- 1. e4 c5 (Sicilian) ---
    ("Sicilian Najdorf", &["e2e4", "c7c5", "g1f3", "d7d6", "d2d4", "c5d4", "f3d4", "g8f6", "b1c3", "a7a6"]),
    ("Sicilian Dragon", &["e2e4", "c7c5", "g1f3", "d7d6", "d2d4", "c5d4", "f3d4", "g8f6", "b1c3", "g7g6"]),
    ("Sicilian Classical", &["e2e4", "c7c5", "g1f3", "b8c6", "d2d4", "c5d4", "f3d4", "g8f6", "b1c3", "e7e5"]),
    ("Sicilian Alapin", &["e2e4", "c7c5", "c2c3", "g8f6", "e4e5", "f6d5", "d2d4", "c5d4"]),
    // --- 1. e4 e6 / c6 / d5 / d6 / Nf6 ---
    ("French Defence", &["e2e4", "e7e6", "d2d4", "d7d5", "b1c3", "g8f6", "e4e5", "f6d7"]),
    ("Caro-Kann", &["e2e4", "c7c6", "d2d4", "d7d5", "b1c3", "d5e4", "c3e4", "c8f5"]),
    ("Scandinavian Defence", &["e2e4", "d7d5", "e4d5", "d8d5", "b1c3", "d5a5", "d2d4", "g8f6"]),
    ("Pirc Defence", &["e2e4", "d7d6", "d2d4", "g8f6", "b1c3", "g7g6", "g1f3", "f8g7"]),
    ("Alekhine Defence", &["e2e4", "g8f6", "e4e5", "f6d5", "d2d4", "d7d6", "g1f3", "g7g6"]),
    // --- 1. d4 d5 ---
    ("Queen's Gambit Declined", &["d2d4", "d7d5", "c2c4", "e7e6", "b1c3", "g8f6", "c1g5", "f8e7"]),
    ("Slav Defence", &["d2d4", "d7d5", "c2c4", "c7c6", "g1f3", "g8f6", "b1c3", "d5c4"]),
    ("London System", &["d2d4", "d7d5", "c1f4", "g8f6", "e2e3", "c7c5", "c2c3", "b8c6"]),
    ("Catalan Opening", &["d2d4", "g8f6", "c2c4", "e7e6", "g2g3", "d7d5", "f1g2", "f8e7"]),
    ("Queen's Gambit Accepted", &["d2d4", "d7d5", "c2c4", "d5c4", "g1f3", "g8f6", "e2e3", "e7e6"]),
    // --- 1. d4 Nf6 ---
    ("King's Indian Defence", &["d2d4", "g8f6", "c2c4", "g7g6", "b1c3", "f8g7", "e2e4", "d7d6", "g1f3", "e8g8"]),
    ("Nimzo-Indian", &["d2d4", "g8f6", "c2c4", "e7e6", "b1c3", "f8b4", "e2e3", "e8g8"]),
    ("Grunfeld Defence", &["d2d4", "g8f6", "c2c4", "g7g6", "b1c3", "d7d5", "c4d5", "f6d5"]),
    ("Benoni Defence", &["d2d4", "g8f6", "c2c4", "c7c5", "d4d5", "e7e6", "b1c3", "e6d5"]),
    ("Trompowsky Attack", &["d2d4", "g8f6", "c1g5", "e7e6", "e2e4", "h7h6", "g5f6", "d8f6"]),
    ("Dutch Defence", &["d2d4", "f7f5", "g2g3", "g8f6", "f1g2", "e7e6", "g1f3", "f8e7"]),
    // --- 1. c4 ---
    ("English Opening", &["c2c4", "e7e5", "b1c3", "g8f6", "g1f3", "b8c6", "g2g3", "f8b4"]),
    ("English Symmetrical", &["c2c4", "c7c5", "g1f3", "g8f6", "b1c3", "b8c6", "g2g3", "g7g6"]),
    ("English Reversed Sicilian", &["c2c4", "g8f6", "b1c3", "e7e5", "g1f3", "b8c6", "e2e3", "f8b4"]),
    // --- 1. Nf3 ---
    ("Reti Opening", &["g1f3", "d7d5", "c2c4", "e7e6", "g2g3", "g8f6", "f1g2", "f8e7"]),
    ("King's Indian Attack", &["g1f3", "g8f6", "g2g3", "g7g6", "f1g2", "f8g7", "e1g1", "d7d5"]),
    // --- Deeper main lines (20 plies) so the engine does not leave theory early ---
    ("Ruy Lopez Closed", &["e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5a4", "g8f6", "e1g1", "f8e7", "f1e1", "b7b5", "a4b3", "d7d6", "c2c3", "e8g8", "h2h3", "c8b7", "d2d4", "f8e8"]),
    ("Italian Pianissimo", &["e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "f8c5", "c2c3", "g8f6", "d2d3", "d7d6", "e1g1", "e8g8", "f1e1", "a7a6", "c4b3", "c5a7", "b1d2", "c6e7", "d2f1", "e7g6"]),
    ("Sicilian Najdorf English Attack", &["e2e4", "c7c5", "g1f3", "d7d6", "d2d4", "c5d4", "f3d4", "g8f6", "b1c3", "a7a6", "c1e3", "e7e5", "d4b3", "c8e6", "f2f3", "f8e7", "d1d2", "e8g8", "e1c1", "b8d7"]),
    ("Sicilian Dragon Yugoslav", &["e2e4", "c7c5", "g1f3", "d7d6", "d2d4", "c5d4", "f3d4", "g8f6", "b1c3", "g7g6", "c1e3", "f8g7", "f2f3", "e8g8", "d1d2", "b8c6", "f1c4", "c8d7", "e1c1", "d8a5"]),
    ("French Advance", &["e2e4", "e7e6", "d2d4", "d7d5", "e4e5", "c7c5", "c2c3", "b8c6", "g1f3", "d8b6", "a2a3", "c8d7", "b2b4", "c5d4", "c3d4", "g8e7"]),
    ("Caro-Kann Advance", &["e2e4", "c7c6", "d2d4", "d7d5", "e4e5", "c8f5", "g1f3", "e7e6", "f1e2", "g8e7", "e1g1", "c6c5", "c2c3", "b8c6", "c1e3", "d8b6"]),
    ("QGD Orthodox", &["d2d4", "d7d5", "c2c4", "e7e6", "b1c3", "g8f6", "c1g5", "f8e7", "e2e3", "e8g8", "g1f3", "h7h6", "g5h4", "b7b6", "c4d5", "e6d5", "f1d3", "c8b7", "e1g1", "b8d7"]),
    ("Slav Main", &["d2d4", "d7d5", "c2c4", "c7c6", "g1f3", "g8f6", "b1c3", "d5c4", "a2a4", "c8f5", "e2e3", "e7e6", "f1c4", "f8b4", "e1g1", "e8g8", "d1e2", "b8d7", "e3e4", "f5g6"]),
    ("Nimzo Rubinstein", &["d2d4", "g8f6", "c2c4", "e7e6", "b1c3", "f8b4", "e2e3", "e8g8", "f1d3", "d7d5", "g1f3", "c7c5", "e1g1", "b8c6", "a2a3", "b4c3", "b2c3", "d5c4", "d3c4", "d8c7"]),
    ("King's Indian Classical", &["d2d4", "g8f6", "c2c4", "g7g6", "b1c3", "f8g7", "e2e4", "d7d6", "g1f3", "e8g8", "f1e2", "e7e5", "e1g1", "b8c6", "d4d5", "c6e7", "f3e1", "f6d7", "e1d3", "f7f5"]),
    ("Catalan Main", &["d2d4", "g8f6", "c2c4", "e7e6", "g2g3", "d7d5", "f1g2", "f8e7", "g1f3", "e8g8", "e1g1", "d5c4", "d1c2", "a7a6", "c2c4", "b7b5"]),
    ("London Main", &["d2d4", "d7d5", "c1f4", "g8f6", "e2e3", "c7c5", "c2c3", "b8c6", "b1d2", "e7e6", "g1f3", "f8d6", "f4g3", "e8g8", "f1d3", "b7b6"]),
    ("Benoni Main", &["d2d4", "g8f6", "c2c4", "c7c5", "d4d5", "e7e6", "b1c3", "e6d5", "c4d5", "d7d6", "e2e4", "g7g6", "g1f3", "f8g7", "f1e2", "e8g8", "e1g1", "c8g4"]),
    ("Grunfeld Exchange", &["d2d4", "g8f6", "c2c4", "g7g6", "b1c3", "d7d5", "c4d5", "f6d5", "e2e4", "d5c3", "b2c3", "f8g7", "g1f3", "c7c5", "c1e3", "d8a5", "d1d2", "e8g8", "f1e2", "c5d4"]),
    ("English Four Knights", &["c2c4", "e7e5", "b1c3", "g8f6", "g1f3", "b8c6", "g2g3", "f8b4", "f1g2", "e8g8", "e1g1", "b4e7", "d2d4", "e5d4", "f3d4", "c6d4", "d1d4", "d7d6"]),
    ("Scandinavian Main", &["e2e4", "d7d5", "e4d5", "d8d5", "b1c3", "d5a5", "d2d4", "g8f6", "g1f3", "c8g4", "c1e3", "b8c6", "f1e2", "c6b4", "e1g1", "g4f3", "e2f3", "e7e6"]),
];
