//! Handcrafted, explainable numerical evaluation.
//!
//! Every term is plain arithmetic over the board: no neural network and no
//! learned hidden layers. The weights can be tuned with the existing
//! self-play trainer.
//!
//! Additions over the first prototype:
//! - Tapered middlegame/endgame score (phase from non-pawn material), which
//!   activates the existing endgame king table and makes passed pawns worth
//!   more in the endgame.
//! - Position-aware plan ("offensive", "defensive" or "balanced") for each
//!   side, based on material balance and attack pressure on the enemy king.
//!   A side that is ahead or attacking scores attack pressure higher and
//!   king safety lower; a side that is behind or under attack scores king
//!   safety higher and attack pressure lower.
//! - One scan of the board per evaluation; mobility no longer clones the
//!   board and the parameter lock is taken once per call.
//!
//! Scores are centipawns from White's point of view; `evaluate()` flips the
//! sign for the side to move as negamax expects.

use crate::chess::board::Board;
use crate::chess::movegen::generate_pseudo_legal_moves_for;
use crate::chess::types::*;
use std::sync::{OnceLock, RwLock};

static EVAL_PARAMS: OnceLock<RwLock<EvalParams>> = OnceLock::new();

fn eval_params() -> &'static RwLock<EvalParams> {
    EVAL_PARAMS.get_or_init(|| RwLock::new(EvalParams::default()))
}

pub fn set_params(params: EvalParams) {
    *eval_params().write().unwrap() = params;
}

pub fn params_snapshot() -> EvalParams {
    eval_params().read().unwrap().clone()
}

/// The plan the side to move follows in the current position.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    Offensive,
    Defensive,
    Balanced,
}

impl Plan {
    pub fn as_str(self) -> &'static str {
        match self {
            Plan::Offensive => "offensive",
            Plan::Defensive => "defensive",
            Plan::Balanced => "balanced",
        }
    }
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
        s.push_str("  \"schema_version\": 1,\n");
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
        let arrays: [(&str, &[i32; 64]); 7] = [
            ("pawn_pst", &self.pawn_pst),
            ("knight_pst", &self.knight_pst),
            ("bishop_pst", &self.bishop_pst),
            ("rook_pst", &self.rook_pst),
            ("queen_pst", &self.queen_pst),
            ("king_middlegame_pst", &self.king_middlegame_pst),
            ("king_endgame_pst", &self.king_endgame_pst),
        ];
        for (i, (name, arr)) in arrays.iter().enumerate() {
            let vals = arr.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(", ");
            s.push_str(&format!("  \"{}\": [{}]{}", name, vals, if i + 1 < arrays.len() { ",\n" } else { "\n" }));
        }
        s.push_str("}\n");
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
                    let slice = &bytes[start..start + end];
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
                    let bracket_start = bytes[start..]
                        .iter()
                        .position(|&b| b == b'[')
                        .map(|o| start + o)
                        .unwrap_or(start);
                    let bracket_end = bytes[bracket_start..]
                        .iter()
                        .position(|&b| b == b']')
                        .map(|o| bracket_start + o)
                        .unwrap_or(bracket_start);
                    let inner = &bytes[bracket_start + 1..bracket_end];
                    let nums: Vec<i32> = inner
                        .split(|&b| b == b',')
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

fn piece_value(p: &EvalParams, kind: PieceType) -> i32 {
    match kind {
        PieceType::Pawn => p.pawn_value,
        PieceType::Knight => p.knight_value,
        PieceType::Bishop => p.bishop_value,
        PieceType::Rook => p.rook_value,
        PieceType::Queen => p.queen_value,
        PieceType::King => p.king_value,
    }
}

fn pst_index(color: Color, square: Square) -> usize {
    if color == Color::White {
        square as usize
    } else {
        let file = file_of(square);
        let rank = 7 - rank_of(square);
        (rank * 8 + file) as usize
    }
}

fn pst_for(p: &EvalParams, kind: PieceType, color: Color, square: Square) -> i32 {
    let idx = pst_index(color, square);
    match kind {
        PieceType::Pawn => p.pawn_pst[idx],
        PieceType::Knight => p.knight_pst[idx],
        PieceType::Bishop => p.bishop_pst[idx],
        PieceType::Rook => p.rook_pst[idx],
        PieceType::Queen => p.queen_pst[idx],
        PieceType::King => p.king_middlegame_pst[idx],
    }
}

fn colors_index(color: Color) -> usize {
    match color {
        Color::White => 0,
        Color::Black => 1,
    }
}

fn color_at(index: usize) -> Color {
    if index == 0 {
        Color::White
    } else {
        Color::Black
    }
}

/// Does the piece on `from` attack `target`? (Used only for king attack
/// pressure; no legality filtering is needed.)
fn piece_attacks(board: &Board, from: Square, piece: Piece, target: Square) -> bool {
    let ff = file_of(from) as i32;
    let fr = rank_of(from) as i32;
    let tf = file_of(target) as i32;
    let tr = rank_of(target) as i32;
    let df = tf - ff;
    let dr = tr - fr;
    match piece.kind {
        PieceType::Pawn => {
            let dir = if piece.color == Color::White { 1 } else { -1 };
            dr == dir && df.abs() == 1
        }
        PieceType::Knight => (df.abs() == 1 && dr.abs() == 2) || (df.abs() == 2 && dr.abs() == 1),
        PieceType::King => df.abs() <= 1 && dr.abs() <= 1 && (df != 0 || dr != 0),
        PieceType::Bishop | PieceType::Rook | PieceType::Queen => {
            let diagonal = df.abs() == dr.abs() && df != 0;
            let straight = (df == 0) != (dr == 0);
            let ok = match piece.kind {
                PieceType::Bishop => diagonal,
                PieceType::Rook => straight,
                _ => diagonal || straight,
            };
            if !ok {
                return false;
            }
            let step_f = df.signum();
            let step_r = dr.signum();
            let mut f = ff + step_f;
            let mut r = fr + step_r;
            while f != tf || r != tr {
                if board.squares[sq(f as u8, r as u8) as usize].is_some() {
                    return false;
                }
                f += step_f;
                r += step_r;
            }
            true
        }
    }
}

/// Attack pressure of `attacker` against the enemy king: attacking pieces
/// near the king, the king zone, and nearby attacking pawns.
fn attack_pressure(board: &Board, attacker: Color, defender_king: Option<Square>) -> i32 {
    let Some(ks) = defender_king else { return 0 };
    let kf = file_of(ks) as i32;
    let kr = rank_of(ks) as i32;
    let mut pressure = 0;
    for s in 0..64u8 {
        let Some(piece) = board.squares[s as usize] else { continue };
        if piece.color != attacker {
            continue;
        }
        match piece.kind {
            PieceType::Pawn => {
                let f = file_of(s) as i32;
                let r = rank_of(s) as i32;
                let near = (f - kf).abs() <= 2
                    && if attacker == Color::White { (kr - r) >= 1 && (kr - r) <= 3 } else { (r - kr) >= 1 && (r - kr) <= 3 };
                if near {
                    pressure += 1;
                }
            }
            PieceType::Knight | PieceType::Bishop | PieceType::Rook | PieceType::Queen => {
                let weight = match piece.kind {
                    PieceType::Knight => 3,
                    PieceType::Bishop => 3,
                    PieceType::Rook => 4,
                    PieceType::Queen => 6,
                    _ => 0,
                };
                let mut attacks = false;
                'zone: for dfile in -1..=1 {
                    for drank in -1..=1 {
                        let f = kf + dfile;
                        let r = kr + drank;
                        if (0..8).contains(&f) && (0..8).contains(&r) {
                            if piece_attacks(board, s, piece, sq(f as u8, r as u8)) {
                                attacks = true;
                                break 'zone;
                            }
                        }
                    }
                }
                if attacks {
                    pressure += weight;
                }
            }
            PieceType::King => {}
        }
    }
    pressure
}

fn king_shield(board: &Board, color: Color, king_sq: Option<Square>) -> i32 {
    let Some(ks) = king_sq else { return 0 };
    let f = file_of(ks) as i32;
    let r = rank_of(ks) as i32;
    let dir = if color == Color::White { 1 } else { -1 };
    let mut count = 0;
    for step in [1, 2] {
        let sr = r + dir * step;
        if !(0..8).contains(&sr) {
            continue;
        }
        for df in [-1, 0, 1] {
            let sf = f + df;
            if !(0..8).contains(&sf) {
                continue;
            }
            if let Some(piece) = board.squares[sq(sf as u8, sr as u8) as usize] {
                if piece.color == color && piece.kind == PieceType::Pawn {
                    count += if step == 1 { 2 } else { 1 };
                }
            }
        }
    }
    count
}

fn plan_for(mat_adv: i32, own_attack: i32, opp_attack: i32) -> Plan {
    if mat_adv >= 120 || (own_attack >= opp_attack + 4 && mat_adv >= -50) {
        Plan::Offensive
    } else if mat_adv <= -120 || own_attack + 4 <= opp_attack {
        Plan::Defensive
    } else {
        Plan::Balanced
    }
}

struct Analysis {
    score_white: i32,
    plan_white: Plan,
    plan_black: Plan,
}

fn analyze(board: &Board, p: &EvalParams) -> Analysis {
    let mut mat = [0i32; 2];
    let mut pst = [0i32; 2];
    let mut king: [Option<Square>; 2] = [None; 2];
    let mut pawns: [Vec<Square>; 2] = [Vec::new(), Vec::new()];
    let mut pawn_files = [[0u8; 8]; 2];
    let mut bishops = [0i32; 2];
    let mut knights = [0i32; 2];
    let mut rooks = [0i32; 2];
    let mut queens = [0i32; 2];

    for s in 0..64u8 {
        let Some(piece) = board.squares[s as usize] else { continue };
        let ci = colors_index(piece.color);
        mat[ci] += piece_value(p, piece.kind);
        match piece.kind {
            PieceType::King => king[ci] = Some(s),
            PieceType::Pawn => {
                pawns[ci].push(s);
                pawn_files[ci][file_of(s) as usize] += 1;
                pst[ci] += pst_for(p, PieceType::Pawn, piece.color, s);
            }
            PieceType::Knight => {
                knights[ci] += 1;
                pst[ci] += pst_for(p, PieceType::Knight, piece.color, s);
            }
            PieceType::Bishop => {
                bishops[ci] += 1;
                pst[ci] += pst_for(p, PieceType::Bishop, piece.color, s);
            }
            PieceType::Rook => {
                rooks[ci] += 1;
                pst[ci] += pst_for(p, PieceType::Rook, piece.color, s);
            }
            PieceType::Queen => {
                queens[ci] += 1;
                pst[ci] += pst_for(p, PieceType::Queen, piece.color, s);
            }
        }
    }

    let phase = (knights[0] + knights[1] + bishops[0] + bishops[1] + 2 * (rooks[0] + rooks[1]) + 4 * (queens[0] + queens[1]))
        .clamp(0, 24);

    // Tapered king placement: middlegame table at full phase, endgame table at zero.
    for ci in 0..2 {
        if let Some(ks) = king[ci] {
            let idx = pst_index(color_at(ci), ks);
            pst[ci] += (p.king_middlegame_pst[idx] * phase + p.king_endgame_pst[idx] * (24 - phase)) / 24;
        }
    }

    // Pawn structure (per side, tapered).
    let mut pawn_mg = [0i32; 2];
    let mut pawn_eg = [0i32; 2];
    for ci in 0..2 {
        let color = color_at(ci);
        let enemy = color.opposite();
        let eci = colors_index(enemy);
        // Doubled pawns.
        for &count in &pawn_files[ci] {
            if count > 1 {
                let pen = 15 * (count as i32 - 1);
                pawn_mg[ci] -= pen;
                pawn_eg[ci] -= pen;
            }
        }
        // Isolated pawns.
        for &s in &pawns[ci] {
            let f = file_of(s) as i32;
            let left = f > 0 && pawn_files[ci][(f - 1) as usize] > 0;
            let right = f < 7 && pawn_files[ci][(f + 1) as usize] > 0;
            if !left && !right {
                pawn_mg[ci] -= 12;
                pawn_eg[ci] -= 12;
            }
        }
        // Passed pawns: no enemy pawn on the same or adjacent file ahead.
        for &s in &pawns[ci] {
            let f = file_of(s) as i32;
            let r = rank_of(s) as i32;
            let blocked = pawns[eci].iter().any(|&s2| {
                let f2 = file_of(s2) as i32;
                let r2 = rank_of(s2) as i32;
                if (f2 - f).abs() > 1 {
                    return false;
                }
                if color == Color::White {
                    r2 > r
                } else {
                    r2 < r
                }
            });
            if !blocked {
                let advancement = if color == Color::White { r } else { 7 - r };
                let mg = p.passed_pawn_base + p.passed_pawn_per_rank * advancement;
                pawn_mg[ci] += mg;
                pawn_eg[ci] += mg * 3 / 2 + advancement * advancement;
                // Endgame bonus for a king close to the promotion square.
                if let Some(ks) = king[ci] {
                    let promo_rank = if color == Color::White { 7 } else { 0 };
                    let pf = file_of(s) as i32;
                    let df = (file_of(ks) as i32 - pf).abs();
                    let dr = (rank_of(ks) as i32 - promo_rank).abs();
                    let dist = df.max(dr);
                    pawn_eg[ci] += (7 - dist).max(0) * 3;
                }
            }
        }
    }

    // Mobility for both sides without cloning the board.
    let mobility_w = generate_pseudo_legal_moves_for(board, Color::White).len() as i32;
    let mobility_b = generate_pseudo_legal_moves_for(board, Color::Black).len() as i32;

    // Attack pressure and dynamic plans.
    let attack_w = attack_pressure(board, Color::White, king[1]);
    let attack_b = attack_pressure(board, Color::Black, king[0]);
    let mat_adv_w = mat[0] - mat[1];
    let plan_white = plan_for(mat_adv_w, attack_w, attack_b);
    let plan_black = plan_for(-mat_adv_w, attack_b, attack_w);

    let attack_pct = |plan: Plan| match plan {
        Plan::Offensive => 130,
        Plan::Balanced => 100,
        Plan::Defensive => 70,
    };
    let shield_pct = |plan: Plan| match plan {
        Plan::Offensive => 50,
        Plan::Balanced => 100,
        Plan::Defensive => 175,
    };

    let shield_w = king_shield(board, Color::White, king[0]) * p.king_shield_per_pawn * shield_pct(plan_white) / 100;
    let shield_b = king_shield(board, Color::Black, king[1]) * p.king_shield_per_pawn * shield_pct(plan_black) / 100;
    let attack_score_w = attack_w * 5 * attack_pct(plan_white) / 100;
    let attack_score_b = attack_b * 5 * attack_pct(plan_black) / 100;

    let bishop_pair_w = if bishops[0] >= 2 { p.bishop_pair_bonus } else { 0 };
    let bishop_pair_b = if bishops[1] >= 2 { p.bishop_pair_bonus } else { 0 };

    let blended_pawns = |ci: usize| (pawn_mg[ci] * phase + pawn_eg[ci] * (24 - phase)) / 24;

    let score_white = (mat[0] - mat[1])
        + (pst[0] - pst[1])
        + (blended_pawns(0) - blended_pawns(1))
        + (mobility_w - mobility_b) * p.mobility_weight
        + (bishop_pair_w - bishop_pair_b)
        + (shield_w - shield_b)
        + (attack_score_w - attack_score_b);

    Analysis { score_white, plan_white, plan_black }
}

/// Full static evaluation from White's perspective, in centipawns.
pub fn evaluate_white_perspective(board: &Board) -> i32 {
    let p = eval_params().read().unwrap();
    analyze(board, &p).score_white
}

/// Evaluation from the perspective of the side to move, as negamax expects.
pub fn evaluate(board: &Board) -> i32 {
    let white_perspective = evaluate_white_perspective(board);
    match board.side_to_move {
        Color::White => white_perspective,
        Color::Black => -white_perspective,
    }
}

/// Plan for the side to move in this position.
pub fn choose_plan(board: &Board) -> Plan {
    let p = eval_params().read().unwrap();
    let a = analyze(board, &p);
    match board.side_to_move {
        Color::White => a.plan_white,
        Color::Black => a.plan_black,
    }
}

/// Tapered phase (0 = bare endgame, 24 = full middlegame), used by the UCI
/// layer to report the game stage.
pub fn game_phase(board: &Board) -> i32 {
    let mut phase = 0;
    for s in 0..64u8 {
        if let Some(piece) = board.squares[s as usize] {
            phase += match piece.kind {
                PieceType::Knight | PieceType::Bishop => 1,
                PieceType::Rook => 2,
                PieceType::Queen => 4,
                _ => 0,
            };
        }
    }
    phase.clamp(0, 24)
}
