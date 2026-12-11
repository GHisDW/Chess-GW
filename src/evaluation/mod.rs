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
use std::sync::{OnceLock, RwLock};

static EVAL_PARAMS: OnceLock<RwLock<EvalParams>> = OnceLock::new();

fn eval_params() -> &'static RwLock<EvalParams> {
    EVAL_PARAMS.get_or_init(|| RwLock::new(EvalParams::default()))
}

pub fn set_params(params: EvalParams) {
    *eval_params().write().unwrap() = params;
}

#[derive(Clone, Debug)]
pub struct EvalParams {
    pub pawn_value: i32,
    pub knight_value: i32,
    pub bishop_value: i32,
    pub rook_value: i32,
    pub queen_value: i32,
    pub king_value: i32,
    pub pawn_pst: [i32; 64],
    pub knight_pst: [i32; 64],
    pub bishop_pst: [i32; 64],
    pub rook_pst: [i32; 64],
    pub queen_pst: [i32; 64],
    pub king_middlegame_pst: [i32; 64],
    pub king_endgame_pst: [i32; 64],
    pub passed_pawn_base: i32,
    pub passed_pawn_per_rank: i32,
    pub mobility_weight: i32,
    pub king_shield_per_pawn: i32,
    pub bishop_pair_bonus: i32,
}

impl Default for EvalParams {
    fn default() -> Self {
        Self {
            pawn_value: 100,
            knight_value: 320,
            bishop_value: 330,
            rook_value: 500,
            queen_value: 900,
            king_value: 20_000,
            pawn_pst: [
                 0,  0,  0,  0,  0,  0,  0,  0,
                 5, 10, 10,-20,-20, 10, 10,  5,
                 5, -5,-10,  0,  0,-10, -5,  5,
                 0,  0,  0, 20, 20,  0,  0,  0,
                 5,  5, 10, 25, 25, 10,  5,  5,
                10, 10, 20, 30, 30, 20, 10, 10,
                50, 50, 50, 50, 50, 50, 50, 50,
                 0,  0,  0,  0,  0,  0,  0,  0,
            ],
            knight_pst: [
                -50,-40,-30,-30,-30,-30,-40,-50,
                -40,-20,  0,  5,  5,  0,-20,-40,
                -30,  5, 10, 15, 15, 10,  5,-30,
                -30,  0, 15, 20, 20, 15,  0,-30,
                -30,  5, 15, 20, 20, 15,  5,-30,
                -30,  0, 10, 15, 15, 10,  0,-30,
                -40,-20,  0,  0,  0,  0,-20,-40,
                -50,-40,-30,-30,-30,-30,-40,-50,
            ],
            bishop_pst: [
                -20,-10,-10,-10,-10,-10,-10,-20,
                -10,  5,  0,  0,  0,  0,  5,-10,
                -10, 10, 10, 10, 10, 10, 10,-10,
                -10,  0, 10, 10, 10, 10,  0,-10,
                -10,  5,  5, 10, 10,  5,  5,-10,
                -10,  0,  5, 10, 10,  5,  0,-10,
                -10,  0,  0,  0,  0,  0,  0,-10,
                -20,-10,-10,-10,-10,-10,-10,-20,
            ],
            rook_pst: [
                 0,  0,  0,  5,  5,  0,  0,  0,
                -5,  0,  0,  0,  0,  0,  0, -5,
                -5,  0,  0,  0,  0,  0,  0, -5,
                -5,  0,  0,  0,  0,  0,  0, -5,
                -5,  0,  0,  0,  0,  0,  0, -5,
                -5,  0,  0,  0,  0,  0,  0, -5,
                 5, 10, 10, 10, 10, 10, 10,  5,
                 0,  0,  0,  0,  0,  0,  0,  0,
            ],
            queen_pst: [
                -20,-10,-10, -5, -5,-10,-10,-20,
                -10,  0,  5,  0,  0,  0,  0,-10,
                -10,  5,  5,  5,  5,  5,  0,-10,
                  0,  0,  5,  5,  5,  5,  0, -5,
                -5,  0,  5,  5,  5,  5,  0, -5,
                -10,  0,  5,  5,  5,  5,  0,-10,
                -10,  0,  0,  0,  0,  0,  0,-10,
                -20,-10,-10, -5, -5,-10,-10,-20,
            ],
            king_middlegame_pst: [
                 20, 30, 10,  0,  0, 10, 30, 20,
                 20, 20,  0,  0,  0,  0, 20, 20,
                -10,-20,-20,-30,-30,-20,-10,  0,
                 0,  0,  0,  0,  0,  0,  0,  0,
                -20,-30,-30,-40,-40,-30,-20,-10,
                -30,-40,-40,-50,-50,-40,-30,-20,
                -40,-50,-50,-60,-60,-50,-40,-30,
                -50,-60,-60,-70,-70,-60,-50,-40,
            ],
            king_endgame_pst: [
                -50,-40,-30,-20,-20,-30,-40,-50,
                -30,-20,-10,  0,  0,-10,-20,-30,
                -30,-10, 10, 20, 20, 10,-10,-30,
                -30,  0, 20, 30, 30, 20,  0,-30,
                -30, 10, 30, 40, 40, 30, 10,-30,
                -30, 20, 40, 50, 50, 40, 20,-30,
                -30, 30, 50, 60, 60, 50, 30,-30,
                -30, 40, 60, 80, 80, 60, 40,-30,
            ],
            passed_pawn_base: 10,
            passed_pawn_per_rank: 6,
            mobility_weight: 2,
            king_shield_per_pawn: 8,
            bishop_pair_bonus: 30,
        }
    }
}

impl EvalParams {
    pub const PATH: &str = "data/trained_eval.json";

    pub fn load() -> Self {
        match std::fs::read_to_string(Self::PATH) {
            Ok(contents) => Self::parse_json_simple(&contents),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all("data")?;
        std::fs::write(Self::PATH, self.to_json())
    }

    fn to_json(&self) -> String {
        let mut s = String::new();
        s.push_str("{\n");
        s.push_str(&format!("  \"schema_version\": 1,\n"));
        s.push_str(&format!("  \"pawn_value\": {},\n", self.pawn_value));
        s.push_str(&format!("  \"knight_value\": {},\n", self.knight_value));
        s.push_str(&format!("  \"bishop_value\": {},\n", self.bishop_value));
        s.push_str(&format!("  \"rook_value\": {},\n", self.rook_value));
        s.push_str(&format!("  \"queen_value\": {},\n", self.queen_value));
        s.push_str(&format!("  \"king_value\": {},\n", self.king_value));
        s.push_str(&format!("  \"passed_pawn_base\": {},\n", self.passed_pawn_base));
        s.push_str(&format!("  \"passed_pawn_per_rank\": {},\n", self.passed_pawn_per_rank));
        s.push_str(&format!("  \"mobility_weight\": {},\n", self.mobility_weight));
        s.push_str(&format!("  \"king_shield_per_pawn\": {},\n", self.king_shield_per_pawn));
        s.push_str(&format!("  \"bishop_pair_bonus\": {},\n", self.bishop_pair_bonus));
        s.push_str(&format!("  \"pawn_pst\": [{}]", self.pawn_pst.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")));
        s.push_str(",\n");
        s.push_str(&format!("  \"knight_pst\": [{}]", self.knight_pst.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")));
        s.push_str(",\n");
        s.push_str(&format!("  \"bishop_pst\": [{}]", self.bishop_pst.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")));
        s.push_str(",\n");
        s.push_str(&format!("  \"rook_pst\": [{}]", self.rook_pst.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")));
        s.push_str(",\n");
        s.push_str(&format!("  \"queen_pst\": [{}]", self.queen_pst.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")));
        s.push_str(",\n");
        s.push_str(&format!("  \"king_middlegame_pst\": [{}]", self.king_middlegame_pst.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")));
        s.push_str(",\n");
        s.push_str(&format!("  \"king_endgame_pst\": [{}]", self.king_endgame_pst.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ")));
        s.push_str("\n}\n");
        s
    }

    fn parse_json_simple(contents: &str) -> Self {
        let mut params = Self::default();
        let bytes = contents.as_bytes();

        macro_rules! get_number {
            ($key:expr, $field:ident) => {{
                if let Some(pos) = contents.find($key) {
                    let start = pos + $key.len();
                    let end = bytes[start..].iter().position(|&b| b == b',' || b == b'}').unwrap_or(0);
                    let slice = &bytes[start..start+end];
                    let text = std::str::from_utf8(slice).unwrap_or("");
                    if let Ok(val) = text.trim().parse::<i32>() {
                        params.$field = val;
                    }
                }
            }};
        }

        get_number!("\"pawn_value\"", pawn_value);
        get_number!("\"knight_value\"", knight_value);
        get_number!("\"bishop_value\"", bishop_value);
        get_number!("\"rook_value\"", rook_value);
        get_number!("\"queen_value\"", queen_value);
        get_number!("\"king_value\"", king_value);
        get_number!("\"passed_pawn_base\"", passed_pawn_base);
        get_number!("\"passed_pawn_per_rank\"", passed_pawn_per_rank);
        get_number!("\"mobility_weight\"", mobility_weight);
        get_number!("\"king_shield_per_pawn\"", king_shield_per_pawn);
        get_number!("\"bishop_pair_bonus\"", bishop_pair_bonus);

        macro_rules! get_array {
            ($key:expr, $field:ident) => {{
                if let Some(pos) = contents.find($key) {
                    let start = pos + $key.len();
                    let bracket_start = bytes[start..].iter().position(|&b| b == b'[').map(|o| start + o).unwrap_or(start);
                    let bracket_end = bytes[bracket_start..].iter().position(|&b| b == b']').map(|o| bracket_start + o).unwrap_or(bracket_start);
                    let inner = &bytes[bracket_start+1..bracket_end];
                    let nums: Vec<i32> = inner.split(|&b| b == b',')
                        .filter_map(|s| std::str::from_utf8(s).ok().unwrap_or("").trim().parse().ok())
                        .collect();
                    for (i, &v) in nums.iter().enumerate() {
                        if i < 64 {
                            params.$field[i] = v;
                        }
                    }
                }
            }};
        }

        get_array!("\"pawn_pst\"", pawn_pst);
        get_array!("\"knight_pst\"", knight_pst);
        get_array!("\"bishop_pst\"", bishop_pst);
        get_array!("\"rook_pst\"", rook_pst);
        get_array!("\"queen_pst\"", queen_pst);
        get_array!("\"king_middlegame_pst\"", king_middlegame_pst);
        get_array!("\"king_endgame_pst\"", king_endgame_pst);

        params
    }
}

fn piece_value(kind: PieceType) -> i32 {
    let p = eval_params().read().unwrap();
    match kind {
        PieceType::Pawn => p.pawn_value,
        PieceType::Knight => p.knight_value,
        PieceType::Bishop => p.bishop_value,
        PieceType::Rook => p.rook_value,
        PieceType::Queen => p.queen_value,
        PieceType::King => p.king_value,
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
    let p = eval_params().read().unwrap();
    let idx = if color == Color::White {
        square as usize
    } else {
        // Mirror vertically for Black.
        let file = file_of(square);
        let rank = 7 - rank_of(square);
        (rank * 8 + file) as usize
    };
    match kind {
        PieceType::Pawn => p.pawn_pst[idx],
        PieceType::Knight => p.knight_pst[idx],
        PieceType::Bishop => p.bishop_pst[idx],
        PieceType::Rook => p.rook_pst[idx],
        PieceType::Queen => p.queen_pst[idx],
        PieceType::King => p.king_middlegame_pst[idx], // Endgame king PST: NOT IMPLEMENTED yet.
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

    let p = eval_params().read().unwrap();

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
            score += p.passed_pawn_base + p.passed_pawn_per_rank * advancement;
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
    let p = eval_params().read().unwrap();
    shield * p.king_shield_per_pawn // small bonus per nearby pawn shield; crude but explainable
}

fn bishop_pair_score(board: &Board, color: Color) -> i32 {
    let p = eval_params().read().unwrap();
    let bishops = board
        .squares
        .iter()
        .filter(|p| matches!(p, Some(pc) if pc.color == color && pc.kind == PieceType::Bishop))
        .count();
    if bishops >= 2 {
        p.bishop_pair_bonus
    } else {
        0
    }
}

/// Full static evaluation from White's perspective, in centipawns.
pub fn evaluate_white_perspective(board: &Board) -> i32 {
    let p = eval_params().read().unwrap();
    let mut score = 0i32;
    for s in 0..64u8 {
        if let Some(piece) = board.squares[s as usize] {
            let sign = if piece.color == Color::White { 1 } else { -1 };
            score += sign * piece_value(piece.kind);
            score += sign * pst_value(piece.kind, piece.color, s);
        }
    }
    score += pawn_structure_score(board, Color::White) - pawn_structure_score(board, Color::Black);
    score += (mobility_score(board, Color::White) - mobility_score(board, Color::Black)) * p.mobility_weight;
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
