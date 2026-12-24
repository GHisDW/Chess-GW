//! Handcrafted, explainable numerical evaluation.
//!
//! Every term is plain arithmetic over the board: no neural network and no
//! learned hidden layers. The weights can be tuned with the existing
//! self-play trainer.
//!
//! Base model: tapered middlegame/endgame piece values and piece-square
//! tables (the public PeSTO tables by Ronald Friederich, tuned for this
//! classic tapered-eval scheme). They give a much more accurate positional
//! score than the first prototype's flat tables, at almost no CPU cost.
//!
//! On top of that base, the evaluation adds:
//! - Pawn structure: doubled, isolated and passed pawns (tapered).
//! - Rooks on open and semi-open files, and the bishop pair.
//! - A small tempo bonus for the side to move in `evaluate()` (not in the
//!   public white-perspective score), which removes a search-parity bias.
//!
//! The position-aware plan ("offensive", "defensive" or "balanced") is
//! still computed for the UI and for the UCI info lines, but its score
//! weights (king shield, attack pressure, mobility) default to zero:
//! head-to-head tests showed the plain tapered evaluation is stronger
//! without those extra terms.
//!
//! Scores are centipawns from White's point of view; `evaluate()` flips the
//! sign for the side to move as negamax expects.

use crate::chess::board::Board;
use crate::chess::types::*;
use std::cell::RefCell;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};

static EVAL_PARAMS: OnceLock<RwLock<EvalParams>> = OnceLock::new();

fn eval_params() -> &'static RwLock<EvalParams> {
    EVAL_PARAMS.get_or_init(|| RwLock::new(EvalParams::default()))
}

/// Evaluation parameters plus pre-merged piece-square tables, indexed by
/// [side][piece kind][square] with the White mirror already applied. This
/// turns every piece lookup in the hot loop into a single table read.
struct ActiveEval {
    params: EvalParams,
    mg: [[[i32; 64]; 6]; 2],
    eg: [[[i32; 64]; 6]; 2],
}

fn build_active(params: EvalParams) -> ActiveEval {
    let mut mg = [[[0i32; 64]; 6]; 2];
    let mut eg = [[[0i32; 64]; 6]; 2];
    for ki in 0..6 {
        for s in 0..64usize {
            let wi = s ^ 56;
            mg[0][ki][s] = params.mg_value[ki] + params.mg_pst[ki][wi];
            eg[0][ki][s] = params.eg_value[ki] + params.eg_pst[ki][wi];
            mg[1][ki][s] = params.mg_value[ki] + params.mg_pst[ki][s];
            eg[1][ki][s] = params.eg_value[ki] + params.eg_pst[ki][s];
        }
    }
    ActiveEval { params, mg, eg }
}

/// Lock-free pointer to the current evaluation tables, for the very hot
/// `evaluate()` path. A new table set is leaked once (a few kilobytes, and
/// only when the trainer changes weights), so readers never block.
static EVAL_ACTIVE: AtomicPtr<ActiveEval> = AtomicPtr::new(std::ptr::null_mut());
static EVAL_GENERATION: AtomicU64 = AtomicU64::new(1);

#[inline(always)]
fn current_eval() -> &'static ActiveEval {
    let mut p = EVAL_ACTIVE.load(Ordering::Acquire);
    if p.is_null() {
        let params = eval_params().read().unwrap().clone();
        p = Box::leak(Box::new(build_active(params))) as *mut ActiveEval;
        EVAL_ACTIVE.store(p, Ordering::Release);
    }
    // SAFETY: the pointer is always a leaked, never-freed ActiveEval.
    unsafe { &*p }
}

pub fn set_params(params: EvalParams) {
    *eval_params().write().unwrap() = params.clone();
    let leaked = Box::leak(Box::new(build_active(params))) as *mut ActiveEval;
    EVAL_ACTIVE.store(leaked, Ordering::Release);
    EVAL_GENERATION.fetch_add(1, Ordering::Relaxed);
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

/// All tunable numbers of the evaluation. Arrays of 64 are piece-square
/// tables in the standard layout: first row = rank 8, last row = rank 1
/// (see `pst_index` for the White/Black mirroring).
#[derive(Clone, Debug)]
pub struct EvalParams {
    pub mg_value: [i32; 6],
    pub eg_value: [i32; 6],
    pub mg_pst: [[i32; 64]; 6],
    pub eg_pst: [[i32; 64]; 6],
    pub bishop_pair_mg: i32,
    pub bishop_pair_eg: i32,
    pub doubled_mg: i32,
    pub doubled_eg: i32,
    pub isolated_mg: i32,
    pub isolated_eg: i32,
    pub passed_mg: [i32; 8],
    pub passed_eg: [i32; 8],
    pub rook_open_mg: i32,
    pub rook_open_eg: i32,
    pub rook_semi_mg: i32,
    pub rook_semi_eg: i32,
    pub mobility_mg: i32,
    pub mobility_eg: i32,
    pub king_shield_per_pawn: i32,
    pub attack_weight: i32,
    pub tempo: i32,
}

pub const MG_PAWN: [i32; 64] = [
      0,   0,   0,   0,   0,   0,   0,   0,
     98, 134,  61,  95,  68, 126,  34, -11,
     -6,   7,  26,  31,  65,  56,  25, -20,
    -14,  13,   6,  21,  23,  12,  17, -23,
    -27,  -2,  -5,  12,  17,   6,  10, -25,
    -26,  -4,  -4, -10,   3,   3,  33, -12,
    -35,  -1, -20, -23, -15,  24,  38, -22,
      0,   0,   0,   0,   0,   0,   0,   0,
];

pub const EG_PAWN: [i32; 64] = [
      0,   0,   0,   0,   0,   0,   0,   0,
    178, 173, 158, 134, 147, 132, 165, 187,
     94, 100,  85,  67,  56,  53,  82,  84,
     32,  24,  13,   5,  -2,   4,  17,  17,
     13,   9,  -3,  -7,  -7,  -8,   3,  -1,
      4,   7,  -6,   1,   0,  -5,  -1,  -8,
     13,   8,   8,  10,  13,   0,   2,  -7,
      0,   0,   0,   0,   0,   0,   0,   0,
];

pub const MG_KNIGHT: [i32; 64] = [
    -167, -89, -34, -49,  61, -97, -15, -107,
     -73, -41,  72,  36,  23,  62,   7,  -17,
     -47,  60,  37,  65,  84, 129,  73,   44,
      -9,  17,  19,  53,  37,  69,  18,   22,
     -13,   4,  16,  13,  28,  19,  21,   -8,
     -23,  -9,  12,  10,  19,  17,  25,  -16,
     -29, -53, -12,  -3,  -1,  18, -14,  -19,
    -105, -21, -58, -33, -17, -28, -19,  -23,
];

pub const EG_KNIGHT: [i32; 64] = [
     -58, -38, -13, -28, -31, -27, -63, -99,
     -25,  -8, -25,  -2,  -9, -25, -24, -52,
     -24, -20,  10,   9,  -1,  -9, -19, -41,
     -17,   3,  22,  22,  22,  11,   8, -18,
     -18,  -6,  16,  25,  16,  17,   4, -18,
     -23,  -3,  -1,  15,  10,  -3, -20, -22,
     -42, -20, -10,  -5,  -2, -20, -23, -44,
     -29, -51, -23, -15, -22, -18, -50, -64,
];

pub const MG_BISHOP: [i32; 64] = [
     -29,   4, -82, -37, -25, -42,   7,  -8,
     -26,  16, -18, -13,  30,  59,  18, -47,
     -16,  37,  43,  40,  35,  50,  37,  -2,
      -4,   5,  19,  50,  37,  37,   7,  -2,
      -6,  13,  13,  26,  34,  12,  10,   4,
       0,  15,  15,  15,  14,  27,  18,  10,
       4,  15,  16,   0,   7,  21,  33,   1,
     -33,  -3, -14, -21, -13, -12, -39, -21,
];

pub const EG_BISHOP: [i32; 64] = [
     -14, -21, -11,  -8,  -7,  -9, -17, -24,
      -8,  -4,   7, -12,  -3, -13,  -4, -14,
       2,  -8,   0,  -1,  -2,   6,   0,   4,
      -3,   9,  12,   9,  14,  10,   3,   2,
      -6,   3,  13,  19,   7,  10,  -3,  -9,
     -12,  -3,   8,  10,  13,   3,  -7, -15,
     -14, -18,  -7,  -1,   4,  -9, -15, -27,
     -23,  -9, -23,  -5,  -9, -16,  -5, -17,
];

pub const MG_ROOK: [i32; 64] = [
      32,  42,  32,  51,  63,   9,  31,  43,
      27,  32,  58,  62,  80,  67,  26,  44,
      -5,  19,  26,  36,  17,  45,  61,  16,
     -24, -11,   7,  26,  24,  35,  -8, -20,
     -36, -26, -12,  -1,   9,  -7,   6, -23,
     -45, -25, -16, -17,   3,   0,  -5, -33,
     -44, -16, -20,  -9,  -1,  11,  -6, -71,
     -19, -13,   1,  17,  16,   7, -37, -26,
];

pub const EG_ROOK: [i32; 64] = [
      13,  10,  18,  15,  12,  12,   8,   5,
      11,  13,  13,  11,  -3,   3,   8,   3,
       7,   7,   7,   5,   4,  -3,  -5,  -3,
       4,   3,  13,   1,   2,   1,  -1,   2,
       3,   5,   8,   4,  -5,  -6,  -8, -11,
      -4,   0,  -5,  -1,  -7, -12,  -8, -16,
      -6,  -6,   0,   2,  -9,  -9, -11,  -3,
      -9,   2,   3,  -1,  -5, -13,   4, -20,
];

pub const MG_QUEEN: [i32; 64] = [
     -28,   0,  29,  12,  59,  44,  43,  45,
     -24, -39,  -5,   1, -16,  57,  28,  54,
     -13, -17,   7,   8,  29,  56,  47,  57,
     -27, -27, -16, -16,  -1,  17,  -2,   1,
      -9, -26,  -9, -10,  -2,  -4,   3,  -3,
     -14,   2, -11,  -2,  -5,   2,  14,   5,
     -35,  -8,  11,   2,   8,  15,  -3,   1,
      -1, -18,  -9,  10, -15, -25, -31, -50,
];

pub const EG_QUEEN: [i32; 64] = [
      -9,  22,  22,  27,  27,  19,  10,  20,
     -17,  20,  32,  41,  58,  25,  30,   0,
     -20,   6,   9,  49,  47,  35,  19,   9,
       3,  22,  24,  45,  57,  40,  57,  36,
     -18,  28,  19,  47,  31,  34,  39,  23,
     -16, -27,  15,   6,   9,  17,  10,   5,
     -22, -23, -30, -16, -16, -23, -36, -32,
     -33, -28, -22, -43,  -5, -32, -20, -41,
];

pub const MG_KING: [i32; 64] = [
     -65,  23,  16, -15, -56, -34,   2,  13,
      29,  -1, -20,  -7,  -8,  -4, -38, -29,
      -9,  24,   2, -16, -20,   6,  22, -22,
     -17, -20, -12, -27, -30, -25, -14, -36,
     -49,  -1, -27, -39, -46, -44, -33, -51,
     -14, -14, -22, -46, -44, -30, -15, -27,
       1,   7,  -8, -64, -43, -16,   9,   8,
     -15,  36,  12, -54,   8, -28,  24,  14,
];

pub const EG_KING: [i32; 64] = [
     -74, -35, -18, -18, -11,  15,   4, -17,
     -12,  17,  14,  17,  17,  38,  23,  11,
      10,  17,  23,  15,  20,  45,  44,  13,
      -8,  22,  24,  27,  26,  33,  26,   3,
     -18,  -4,  21,  24,  27,  23,   9, -11,
     -19,  -3,  11,  21,  23,  16,   7,  -9,
     -27, -11,   4,  13,  14,   4,  -5, -17,
     -53, -34, -21, -11, -28, -14, -24, -43,
];

impl Default for EvalParams {
    fn default() -> Self {
        Self {
            mg_value: [82, 337, 365, 477, 1025, 0],
            eg_value: [94, 281, 297, 512, 936, 0],
            mg_pst: [MG_PAWN, MG_KNIGHT, MG_BISHOP, MG_ROOK, MG_QUEEN, MG_KING],
            eg_pst: [EG_PAWN, EG_KNIGHT, EG_BISHOP, EG_ROOK, EG_QUEEN, EG_KING],
            bishop_pair_mg: 40,
            bishop_pair_eg: 60,
            doubled_mg: -10,
            doubled_eg: -20,
            isolated_mg: -12,
            isolated_eg: -15,
            passed_mg: [0, 5, 10, 20, 35, 60, 100, 0],
            passed_eg: [0, 10, 20, 35, 60, 100, 150, 0],
            rook_open_mg: 20,
            rook_open_eg: 10,
            rook_semi_mg: 10,
            rook_semi_eg: 5,
            mobility_mg: 0,
            mobility_eg: 0,
            king_shield_per_pawn: 0,
            attack_weight: 0,
            tempo: 15,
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
        let mut lines: Vec<String> = Vec::new();
        lines.push("  \"schema_version\": 3".to_string());
        let scalars: [(&str, i32); 15] = [
            ("bishop_pair_mg", self.bishop_pair_mg),
            ("bishop_pair_eg", self.bishop_pair_eg),
            ("doubled_mg", self.doubled_mg),
            ("doubled_eg", self.doubled_eg),
            ("isolated_mg", self.isolated_mg),
            ("isolated_eg", self.isolated_eg),
            ("rook_open_mg", self.rook_open_mg),
            ("rook_open_eg", self.rook_open_eg),
            ("rook_semi_mg", self.rook_semi_mg),
            ("rook_semi_eg", self.rook_semi_eg),
            ("mobility_mg", self.mobility_mg),
            ("mobility_eg", self.mobility_eg),
            ("king_shield_per_pawn", self.king_shield_per_pawn),
            ("attack_weight", self.attack_weight),
            ("tempo", self.tempo),
        ];
        for (name, value) in scalars {
            lines.push(format!("  \"{}\": {}", name, value));
        }
        let arr_line = |name: &str, vals: Vec<String>| format!("  \"{}\": [{}]", name, vals.join(", "));
        let join = |arr: &[i32]| arr.iter().map(|v| v.to_string()).collect::<Vec<_>>();
        lines.push(arr_line("mg_value", join(&self.mg_value)));
        lines.push(arr_line("eg_value", join(&self.eg_value)));
        lines.push(arr_line("passed_mg", join(&self.passed_mg)));
        lines.push(arr_line("passed_eg", join(&self.passed_eg)));
        let names = ["pawn", "knight", "bishop", "rook", "queen", "king"];
        for (i, name) in names.iter().enumerate() {
            lines.push(arr_line(&format!("mg_{}_pst", name), join(&self.mg_pst[i])));
            lines.push(arr_line(&format!("eg_{}_pst", name), join(&self.eg_pst[i])));
        }
        format!("{{\n{}\n}}\n", lines.join(",\n"))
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

        get_number!("\"bishop_pair_mg\"", bishop_pair_mg);
        get_number!("\"bishop_pair_eg\"", bishop_pair_eg);
        get_number!("\"doubled_mg\"", doubled_mg);
        get_number!("\"doubled_eg\"", doubled_eg);
        get_number!("\"isolated_mg\"", isolated_mg);
        get_number!("\"isolated_eg\"", isolated_eg);
        get_number!("\"rook_open_mg\"", rook_open_mg);
        get_number!("\"rook_open_eg\"", rook_open_eg);
        get_number!("\"rook_semi_mg\"", rook_semi_mg);
        get_number!("\"rook_semi_eg\"", rook_semi_eg);
        get_number!("\"mobility_mg\"", mobility_mg);
        get_number!("\"mobility_eg\"", mobility_eg);
        get_number!("\"king_shield_per_pawn\"", king_shield_per_pawn);
        get_number!("\"attack_weight\"", attack_weight);
        get_number!("\"tempo\"", tempo);

        let parse_array = |key: &str| -> Option<Vec<i32>> {
            let pos = contents.find(key)?;
            let start = pos + key.len();
            let bracket_start = bytes[start..].iter().position(|&b| b == b'[').map(|o| start + o)?;
            let bracket_end = bytes[bracket_start..].iter().position(|&b| b == b']').map(|o| bracket_start + o)?;
            let inner = &bytes[bracket_start + 1..bracket_end];
            let nums: Vec<i32> = inner
                .split(|&b| b == b',')
                .filter_map(|s| std::str::from_utf8(s).ok().and_then(|t| t.trim().parse().ok()))
                .collect();
            if nums.is_empty() {
                None
            } else {
                Some(nums)
            }
        };

        let copy_into = |src: Option<Vec<i32>>, dst: &mut [i32]| {
            if let Some(v) = src {
                for (i, &value) in v.iter().enumerate().take(dst.len()) {
                    dst[i] = value;
                }
            }
        };

        copy_into(parse_array("\"mg_value\""), &mut params.mg_value);
        copy_into(parse_array("\"eg_value\""), &mut params.eg_value);
        copy_into(parse_array("\"passed_mg\""), &mut params.passed_mg);
        copy_into(parse_array("\"passed_eg\""), &mut params.passed_eg);
        let names = ["pawn", "knight", "bishop", "rook", "queen", "king"];
        for (i, name) in names.iter().enumerate() {
            copy_into(parse_array(&format!("\"mg_{}_pst\"", name)), &mut params.mg_pst[i]);
            copy_into(parse_array(&format!("\"eg_{}_pst\"", name)), &mut params.eg_pst[i]);
        }
        params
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
/// near the king and nearby attacking pawns.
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

/// For a pawn of a color on a square: the squares where an enemy pawn would
/// stop it from being a passed pawn (same or adjacent file, further ahead).
const fn build_passed_mask() -> [[u64; 64]; 2] {
    let mut m = [[0u64; 64]; 2];
    let mut s = 0usize;
    while s < 64 {
        let f = (s as i32) & 7;
        let r = (s as i32) >> 3;
        // White pawn: enemy pawns on ranks above it.
        let mut rr = r + 1;
        while rr < 8 {
            let mut ff = f - 1;
            while ff <= f + 1 {
                if ff >= 0 && ff < 8 {
                    m[0][s] |= 1u64 << (rr * 8 + ff);
                }
                ff += 1;
            }
            rr += 1;
        }
        // Black pawn: enemy pawns on ranks below it.
        let mut rr = 0;
        while rr < r {
            let mut ff = f - 1;
            while ff <= f + 1 {
                if ff >= 0 && ff < 8 {
                    m[1][s] |= 1u64 << (rr * 8 + ff);
                }
                ff += 1;
            }
            rr += 1;
        }
        s += 1;
    }
    m
}

static PASSED_MASK: [[u64; 64]; 2] = build_passed_mask();

fn analyze(board: &Board, ae: &ActiveEval, need_plan: bool) -> Analysis {
    let p = &ae.params;
    let mg_tbl = &ae.mg;
    let eg_tbl = &ae.eg;
    let mut mg = [0i32; 2];
    let mut eg = [0i32; 2];
    let mut mat = [0i32; 2];
    let mut king: [Option<Square>; 2] = [None; 2];
    let mut pawn_count = [0i32; 2];
    let mut pawn_files = [[0i32; 8]; 2];
    let mut bishops = [0i32; 2];
    let mut knights = [0i32; 2];
    let mut phase = 0i32;

    // Walk each piece kind through its own bitboard: no kind lookup per piece.
    for ci in 0..2 {
        let color = color_at(ci);
        let pcs = board.color_pieces(color);

        let mut bb = pcs[0];
        while bb != 0 {
            let s = bb.trailing_zeros() as u8;
            bb &= bb - 1;
            let si = s as usize;
            mg[ci] += mg_tbl[ci][0][si];
            eg[ci] += eg_tbl[ci][0][si];
            pawn_files[ci][file_of(s) as usize] += 1;
            pawn_count[ci] += 1;
        }
        mat[ci] += p.eg_value[0] * pawn_count[ci];

        let mut bb = pcs[1];
        while bb != 0 {
            let s = bb.trailing_zeros() as u8;
            bb &= bb - 1;
            let si = s as usize;
            mg[ci] += mg_tbl[ci][1][si];
            eg[ci] += eg_tbl[ci][1][si];
        }
        knights[ci] = pcs[1].count_ones() as i32;
        mat[ci] += p.eg_value[1] * knights[ci];
        phase += knights[ci];

        let mut bb = pcs[2];
        while bb != 0 {
            let s = bb.trailing_zeros() as u8;
            bb &= bb - 1;
            let si = s as usize;
            mg[ci] += mg_tbl[ci][2][si];
            eg[ci] += eg_tbl[ci][2][si];
        }
        bishops[ci] = pcs[2].count_ones() as i32;
        mat[ci] += p.eg_value[2] * bishops[ci];
        phase += bishops[ci];

        let mut bb = pcs[3];
        while bb != 0 {
            let s = bb.trailing_zeros() as u8;
            bb &= bb - 1;
            let si = s as usize;
            mg[ci] += mg_tbl[ci][3][si];
            eg[ci] += eg_tbl[ci][3][si];
        }
        let rook_count = pcs[3].count_ones() as i32;
        mat[ci] += p.eg_value[3] * rook_count;
        phase += 2 * rook_count;

        let mut bb = pcs[4];
        while bb != 0 {
            let s = bb.trailing_zeros() as u8;
            bb &= bb - 1;
            let si = s as usize;
            mg[ci] += mg_tbl[ci][4][si];
            eg[ci] += eg_tbl[ci][4][si];
        }
        let queen_count = pcs[4].count_ones() as i32;
        mat[ci] += p.eg_value[4] * queen_count;
        phase += 4 * queen_count;

        let bk = pcs[5];
        if bk != 0 {
            let s = bk.trailing_zeros() as u8;
            let si = s as usize;
            mg[ci] += mg_tbl[ci][5][si];
            eg[ci] += eg_tbl[ci][5][si];
            mat[ci] += p.eg_value[5];
            king[ci] = Some(s);
        }
    }

    let phase = phase.clamp(0, 24);

    // Pawn structure, rooks on open files and the bishop pair.
    for ci in 0..2 {
        let color = color_at(ci);
        let eci = 1 - ci;
        let pcs = board.color_pieces(color);
        let enemy_pawns = board.color_pieces(color.opposite())[0];
        for &count in &pawn_files[ci] {
            if count > 1 {
                let extra = count - 1;
                mg[ci] += p.doubled_mg * extra;
                eg[ci] += p.doubled_eg * extra;
            }
        }
        let mut bb = pcs[0];
        while bb != 0 {
            let s = bb.trailing_zeros() as u8;
            bb &= bb - 1;
            let f = file_of(s) as i32;
            let left = f > 0 && pawn_files[ci][(f - 1) as usize] > 0;
            let right = f < 7 && pawn_files[ci][(f + 1) as usize] > 0;
            if !left && !right {
                mg[ci] += p.isolated_mg;
                eg[ci] += p.isolated_eg;
            }
            if PASSED_MASK[ci][s as usize] & enemy_pawns == 0 {
                let r = rank_of(s) as i32;
                let adv = if color == Color::White { r } else { 7 - r };
                let adv = adv.clamp(0, 7) as usize;
                mg[ci] += p.passed_mg[adv];
                eg[ci] += p.passed_eg[adv];
                // Small king-proximity bonus: a passed pawn is worth more
                // when our king can support its promotion.
                let promo_rank = if color == Color::White { 7 } else { 0 };
                let promo_file = file_of(s);
                if let Some(ks) = king[ci] {
                    let own_dist = (file_of(ks) as i32 - promo_file as i32).abs()
                        + (rank_of(ks) as i32 - promo_rank as i32).abs();
                    let opp_dist = king[1 - ci]
                        .map(|k| (file_of(k) as i32 - promo_file as i32).abs()
                            + (rank_of(k) as i32 - promo_rank as i32).abs())
                        .unwrap_or(8);
                    if own_dist <= opp_dist {
                        eg[ci] += 12;
                    }
                }
            }
        }
        let mut bb = pcs[3];
        while bb != 0 {
            let s = bb.trailing_zeros() as u8;
            bb &= bb - 1;
            let f = file_of(s) as usize;
            if pawn_files[ci][f] == 0 {
                if pawn_files[eci][f] == 0 {
                    mg[ci] += p.rook_open_mg;
                    eg[ci] += p.rook_open_eg;
                } else {
                    mg[ci] += p.rook_semi_mg;
                    eg[ci] += p.rook_semi_eg;
                }
            }
        }
        if bishops[ci] >= 2 {
            mg[ci] += p.bishop_pair_mg;
            eg[ci] += p.bishop_pair_eg;
        }
    }

    // Attack pressure and dynamic plans. Attack pressure is expensive, so a
    // normal search evaluation skips it when the attack/shield weights are 0.
    let want_attacks = need_plan || p.attack_weight != 0;
    let (attack_w, attack_b) = if want_attacks {
        (attack_pressure(board, Color::White, king[1]), attack_pressure(board, Color::Black, king[0]))
    } else {
        (0, 0)
    };
    let mat_adv_w = mat[0] - mat[1];
    let (plan_white, plan_black) = if want_attacks {
        (plan_for(mat_adv_w, attack_w, attack_b), plan_for(-mat_adv_w, attack_b, attack_w))
    } else {
        (Plan::Balanced, Plan::Balanced)
    };

    let attack_pct = |plan: Plan| match plan {
        Plan::Offensive => 120,
        Plan::Balanced => 100,
        Plan::Defensive => 80,
    };
    let shield_pct = |plan: Plan| match plan {
        Plan::Offensive => 75,
        Plan::Balanced => 100,
        Plan::Defensive => 130,
    };

    let (shield_w, shield_b) = if p.king_shield_per_pawn != 0 {
        (
            king_shield(board, Color::White, king[0]) * p.king_shield_per_pawn * shield_pct(plan_white) / 100,
            king_shield(board, Color::Black, king[1]) * p.king_shield_per_pawn * shield_pct(plan_black) / 100,
        )
    } else {
        (0, 0)
    };
    let attack_score_w = attack_w * p.attack_weight * attack_pct(plan_white) / 100;
    let attack_score_b = attack_b * p.attack_weight * attack_pct(plan_black) / 100;

    // Dead-draw guard: no pawns and at most one minor piece per side.
    let dead_draw = pawn_count[0] == 0
        && pawn_count[1] == 0
        && bishops[0] + knights[0] <= 1
        && bishops[1] + knights[1] <= 1;

    let score_core = (mg[0] - mg[1]) * phase / 24 + (eg[0] - eg[1]) * (24 - phase) / 24;
    let score_white = if dead_draw {
        0
    } else {
        score_core + ((shield_w - shield_b) + (attack_score_w - attack_score_b)) * phase / 24
    };

    Analysis { score_white, plan_white, plan_black }
}

/// Full static evaluation from White's perspective, in centipawns (no tempo).
pub fn evaluate_white_perspective(board: &Board) -> i32 {
    analyze(board, current_eval(), false).score_white
}

const EVAL_CACHE_SIZE: usize = 1 << 17;

/// One cache line holds exactly one slot, so a probe costs a single memory
/// access instead of two (hash table + value table).
#[derive(Copy, Clone, Default)]
struct EvalSlot {
    key: u64,
    value: i32,
    _pad: i32,
}

/// Per-thread, direct-mapped cache of static scores (512K entries, 8 MB).
/// Leaf positions repeat a lot through different move orders, so this avoids
/// most repeated evaluation work. The generation counter clears the cache
/// when tunable parameters change.
struct EvalCache {
    generation: u64,
    slots: Vec<EvalSlot>,
}

thread_local! {
    static EVAL_CACHE: RefCell<EvalCache> = RefCell::new(EvalCache {
        generation: 0,
        slots: vec![EvalSlot::default(); EVAL_CACHE_SIZE],
    });
}

/// Evaluation from the perspective of the side to move, as negamax expects.
/// Includes the tempo bonus for the side to move.
#[inline]
pub fn evaluate(board: &Board) -> i32 {
    let generation = EVAL_GENERATION.load(Ordering::Relaxed);
    EVAL_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.generation != generation {
            for slot in cache.slots.iter_mut() {
                slot.key = 0;
            }
            cache.generation = generation;
        }
        let hash = board.hash;
        let idx = (hash as usize) & (EVAL_CACHE_SIZE - 1);
        let slot = cache.slots[idx];
        if hash != 0 && slot.key == hash {
            return slot.value;
        }
        let ae = current_eval();
        let a = analyze(board, ae, false);
        let stm = match board.side_to_move {
            Color::White => a.score_white,
            Color::Black => -a.score_white,
        };
        let score = stm + ae.params.tempo;
        cache.slots[idx] = EvalSlot { key: hash, value: score, _pad: 0 };
        score
    })
}

/// Plan for the side to move in this position.
pub fn choose_plan(board: &Board) -> Plan {
    let ae = current_eval();
    let a = analyze(board, ae, true);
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
