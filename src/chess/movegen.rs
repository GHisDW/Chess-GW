//! Legal move generation.
//!
//! Strategy: generate pseudo-legal moves per piece using standard rules,
//! then filter to legal moves by actually making each move on a scratch
//! board and checking whether the mover's own king is left in check. This
//! is not the fastest possible approach (a pin-aware generator would avoid
//! the make/unmake round trip) but it is the easiest to prove correct by
//! hand, which is the priority for a first prototype — see docs/ARCHITECTURE.md.
//! Correctness is validated against known perft counts in tests/perft_tests.rs.

use super::board::Board;
use super::types::*;
use std::mem::MaybeUninit;

const KNIGHT_OFFSETS: [(i8, i8); 8] = [
    (1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2),
];
const KING_OFFSETS: [(i8, i8); 8] = [
    (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1),
];

/// Ray directions used by the precomputed attack tables: E, W, N, S,
/// NE, SE, NW, SW. The first four are rook lines, the last four diagonals.
const RAY_DIRS: [(i8, i8); 8] = [
    (1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1),
];

struct Tables {
    knight: [u64; 64],
    king: [u64; 64],
    /// Squares from which a pawn of a color attacks the indexed square.
    pawn_att: [[u64; 64]; 2],
    /// Squares attacked by a pawn of a color standing on the indexed square.
    pawn_atk: [[u64; 64]; 2],
    /// Squares along each ray from a square, up to the board edge.
    ray: [[u64; 64]; 8],
    /// True when moving along the ray increases the square index.
    ray_pos: [bool; 8],
}

const fn build_tables() -> Tables {
    let mut t = Tables {
        knight: [0; 64],
        king: [0; 64],
        pawn_att: [[0; 64]; 2],
        pawn_atk: [[0; 64]; 2],
        ray: [[0; 64]; 8],
        ray_pos: [false; 8],
    };
    let mut d = 0usize;
    while d < 8 {
        t.ray_pos[d] = RAY_DIRS[d].0 * 1 + RAY_DIRS[d].1 * 8 > 0;
        d += 1;
    }
    let mut s = 0usize;
    while s < 64 {
        let f = (s as i8) & 7;
        let r = (s as i8) >> 3;
        let mut i = 0usize;
        while i < 8 {
            let nf = f + KNIGHT_OFFSETS[i].0 as i8;
            let nr = r + KNIGHT_OFFSETS[i].1 as i8;
            if nf >= 0 && nf < 8 && nr >= 0 && nr < 8 {
                t.knight[s] |= 1u64 << (nr * 8 + nf);
            }
            let kf = f + KING_OFFSETS[i].0 as i8;
            let kr = r + KING_OFFSETS[i].1 as i8;
            if kf >= 0 && kf < 8 && kr >= 0 && kr < 8 {
                t.king[s] |= 1u64 << (kr * 8 + kf);
            }
            i += 1;
        }
        // White pawn attackers: the square below-left/below-right.
        if r > 0 {
            if f > 0 {
                t.pawn_att[0][s] |= 1u64 << ((r - 1) * 8 + f - 1);
            }
            if f < 7 {
                t.pawn_att[0][s] |= 1u64 << ((r - 1) * 8 + f + 1);
            }
        }
        // Black pawn attackers: the square above-left/above-right.
        if r < 7 {
            if f > 0 {
                t.pawn_att[1][s] |= 1u64 << ((r + 1) * 8 + f - 1);
            }
            if f < 7 {
                t.pawn_att[1][s] |= 1u64 << ((r + 1) * 8 + f + 1);
            }
        }
        // Squares attacked by a pawn on this square.
        t.pawn_atk[0][s] = t.pawn_att[1][s];
        t.pawn_atk[1][s] = t.pawn_att[0][s];
        let mut rd = 0usize;
        while rd < 8 {
            let mut rf = f + RAY_DIRS[rd].0 as i8;
            let mut rr = r + RAY_DIRS[rd].1 as i8;
            while rf >= 0 && rf < 8 && rr >= 0 && rr < 8 {
                t.ray[rd][s] |= 1u64 << (rr * 8 + rf);
                rf += RAY_DIRS[rd].0 as i8;
                rr += RAY_DIRS[rd].1 as i8;
            }
            rd += 1;
        }
        s += 1;
    }
    t
}

static TABLES: Tables = build_tables();

/// Index of the first blocker on a ray: nearest to the origin square.
#[inline(always)]
fn nearest_blocker(blockers: u64, dir: usize) -> usize {
    if TABLES.ray_pos[dir] {
        blockers.trailing_zeros() as usize
    } else {
        63 - blockers.leading_zeros() as usize
    }
}

/// Attacks of a sliding piece on `square` with the given occupancy,
/// for ray directions `dirs`.
#[inline(always)]
fn sliding_attacks(square: u8, occ: u64, dirs: &[usize]) -> u64 {
    let t = &TABLES;
    let sqi = square as usize;
    let mut attacks = 0u64;
    for &d in dirs {
        let ray = t.ray[d][sqi];
        let blockers = ray & occ;
        if blockers == 0 {
            attacks |= ray;
        } else {
            let b = nearest_blocker(blockers, d);
            attacks |= ray ^ t.ray[d][b];
        }
    }
    attacks
}

const ROOK_RAYS: [usize; 4] = [0, 1, 2, 3];
const BISHOP_RAYS: [usize; 4] = [4, 5, 6, 7];

/// Bitboard of the pieces of `color` that are pinned to their king by an
/// enemy slider. A move of any other (non-king) piece can never expose check.
pub fn pinned_mask(board: &Board, color: Color) -> u64 {
    let Some(ks) = board.king_square(color) else { return 0 };
    let own = board.occupancy(color);
    let all = board.occupied();
    let t = &TABLES;
    let sqi = ks as usize;
    let mut pinned = 0u64;
    let mut d = 0usize;
    while d < 8 {
        let ray = t.ray[d][sqi];
        let blockers = ray & all;
        if blockers != 0 {
            let b1 = nearest_blocker(blockers, d);
            if own & (1u64 << b1) != 0 {
                let beyond = t.ray[d][b1] & all;
                if beyond != 0 {
                    let b2 = nearest_blocker(beyond, d);
                    if let Some(p) = board.squares[b2] {
                        let ok = if d < 4 {
                            p.kind == PieceType::Rook || p.kind == PieceType::Queen
                        } else {
                            p.kind == PieceType::Bishop || p.kind == PieceType::Queen
                        };
                        if p.color != color && ok {
                            pinned |= 1u64 << b1;
                        }
                    }
                }
            }
        }
        d += 1;
    }
    pinned
}

fn piece_see_value(kind: PieceType) -> i32 {
    match kind {
        PieceType::Pawn => 100,
        PieceType::Knight => 320,
        PieceType::Bishop => 330,
        PieceType::Rook => 500,
        PieceType::Queen => 900,
        PieceType::King => 20_000,
    }
}

/// Least valuable piece of `by` that attacks `to` on the given occupancy
/// (used by static exchange evaluation; kings are ignored on purpose).
pub(crate) fn least_attacker(
    pieces: &[[u64; 6]; 2],
    all: u64,
    to: Square,
    by: Color,
) -> Option<(Square, PieceType)> {
    let t = &TABLES;
    let ci = if by == Color::White { 0 } else { 1 };
    let pcs = &pieces[ci];
    let sqi = to as usize;
    // Pawn, then knight: one bit test each.
    let cand = t.pawn_att[ci][sqi] & pcs[0];
    if cand != 0 {
        return Some((cand.trailing_zeros() as Square, PieceType::Pawn));
    }
    let cand = t.knight[sqi] & pcs[1];
    if cand != 0 {
        return Some((cand.trailing_zeros() as Square, PieceType::Knight));
    }
    // Sliding pieces: nearest blocker on each ray, keep the cheapest kind.
    let mut best: Option<(i32, Square, PieceType)> = None;
    let mut d = 0usize;
    while d < 8 {
        let blockers = t.ray[d][sqi] & all;
        if blockers != 0 {
            let b = nearest_blocker(blockers, d);
            let bit = 1u64 << b;
            let kind = if d < 4 {
                if pcs[3] & bit != 0 {
                    Some(PieceType::Rook)
                } else if pcs[4] & bit != 0 {
                    Some(PieceType::Queen)
                } else {
                    None
                }
            } else if pcs[2] & bit != 0 {
                Some(PieceType::Bishop)
            } else if pcs[4] & bit != 0 {
                Some(PieceType::Queen)
            } else {
                None
            };
            if let Some(k) = kind {
                let v = piece_see_value(k);
                if best.map_or(true, |(bv, _, _)| v < bv) {
                    best = Some((v, b as Square, k));
                }
            }
        }
        d += 1;
    }
    best.map(|(_, from, kind)| (from, kind))
}

/// Maximum number of pseudo-legal moves in any position (the known maximum
/// of legal moves is 218, so 256 leaves room for pinned pieces).
pub const MAX_MOVES: usize = 256;

/// Fixed-size move buffer. Keeping it on the stack removes the heap
/// allocation that a `Vec` per node would need.
pub struct MoveBuf {
    // Only the first `len` slots are ever written or read. Leaving the rest
    // uninitialized avoids a 1 KB memory fill at every search node.
    moves: [MaybeUninit<Move>; MAX_MOVES],
    len: usize,
}

impl MoveBuf {
    #[inline]
    pub fn new() -> MoveBuf {
        MoveBuf { moves: [MaybeUninit::uninit(); MAX_MOVES], len: 0 }
    }

    #[inline]
    pub fn push(&mut self, mv: Move) {
        if self.len < MAX_MOVES {
            self.moves[self.len].write(mv);
            self.len += 1;
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [Move] {
        // SAFETY: slots 0..len were written by push, and Move is Copy.
        unsafe { std::slice::from_raw_parts_mut(self.moves.as_mut_ptr() as *mut Move, self.len) }
    }

    #[inline]
    pub fn as_slice(&self) -> &[Move] {
        // SAFETY: slots 0..len were written by push, and Move is Copy.
        unsafe { std::slice::from_raw_parts(self.moves.as_ptr() as *const Move, self.len) }
    }
}
/// True if `square` is attacked by any piece of `by_color` on the current board.
/// Used both for check detection and for verifying the king doesn't pass
/// through check while castling.
pub fn is_square_attacked(board: &Board, square: Square, by_color: Color) -> bool {
    let t = &TABLES;
    let ci = if by_color == Color::White { 0 } else { 1 };
    let pcs = board.color_pieces(by_color);
    let sqi = square as usize;
    // Pawns, knights and king: one bit test each.
    if t.pawn_att[ci][sqi] & pcs[0] != 0 {
        return true;
    }
    if t.knight[sqi] & pcs[1] != 0 {
        return true;
    }
    if t.king[sqi] & pcs[5] != 0 {
        return true;
    }
    let occ_all = board.occupied();
    let diag = pcs[2] | pcs[4];
    let straight = pcs[3] | pcs[4];
    for &d in BISHOP_RAYS.iter() {
        let blockers = t.ray[d][sqi] & occ_all;
        if blockers != 0 {
            let b = nearest_blocker(blockers, d);
            if diag & (1u64 << b) != 0 {
                return true;
            }
        }
    }
    for &d in ROOK_RAYS.iter() {
        let blockers = t.ray[d][sqi] & occ_all;
        if blockers != 0 {
            let b = nearest_blocker(blockers, d);
            if straight & (1u64 << b) != 0 {
                return true;
            }
        }
    }
    false
}

#[inline]
pub fn in_check(board: &Board, color: Color) -> bool {
    match board.king_square(color) {
        Some(ks) => is_square_attacked(board, ks, color.opposite()),
        None => false, // No king on the board (e.g. constructed test position).
    }
}

/// Pawn moves for one pawn, using bit shifts and the attack tables.
fn push_pawn_moves(board: &Board, from: Square, moves: &mut MoveBuf, captures_only: bool) {
    let piece = board.squares[from as usize].unwrap();
    let white = piece.color == Color::White;
    let ci = if white { 0 } else { 1 };
    let all = board.occupied();
    let bit = 1u64 << from;
    let promo_rank = if white { 7 } else { 0 };

    if !captures_only {
        let one = if white { bit << 8 } else { bit >> 8 };
        if one != 0 && all & one == 0 {
            let to = one.trailing_zeros() as u8;
            if rank_of(to) == promo_rank {
                for promo in [PieceType::Queen, PieceType::Rook, PieceType::Bishop, PieceType::Knight] {
                    moves.push(Move { from, to, flag: MoveFlag::Promotion(promo) });
                }
            } else {
                moves.push(Move { from, to, flag: MoveFlag::Quiet });
                let start_rank = if white { 1 } else { 6 };
                if rank_of(from) == start_rank {
                    let two = if white { one << 8 } else { one >> 8 };
                    if all & two == 0 {
                        let to2 = two.trailing_zeros() as u8;
                        moves.push(Move { from, to: to2, flag: MoveFlag::DoublePawnPush });
                    }
                }
            }
        }
    }

    // Diagonal captures (and promotions).
    let mut targets = TABLES.pawn_atk[ci][from as usize] & board.occupancy(piece.color.opposite());
    while targets != 0 {
        let to = targets.trailing_zeros() as u8;
        targets &= targets - 1;
        if rank_of(to) == promo_rank {
            for promo in [PieceType::Queen, PieceType::Rook, PieceType::Bishop, PieceType::Knight] {
                moves.push(Move { from, to, flag: MoveFlag::PromotionCapture(promo) });
            }
        } else {
            moves.push(Move { from, to, flag: MoveFlag::Capture });
        }
    }
    if let Some(ep) = board.en_passant {
        if TABLES.pawn_atk[ci][from as usize] & (1u64 << ep) != 0 {
            moves.push(Move { from, to: ep, flag: MoveFlag::EnPassantCapture });
        }
    }
}


#[inline]
fn push_targets(from: Square, mut targets: u64, enemy: u64, moves: &mut MoveBuf, captures_only: bool) {
    while targets != 0 {
        let to = targets.trailing_zeros() as u8;
        targets &= targets - 1;
        let capture = enemy & (1u64 << to) != 0;
        if capture {
            moves.push(Move { from, to, flag: MoveFlag::Capture });
        } else if !captures_only {
            moves.push(Move { from, to, flag: MoveFlag::Quiet });
        }
    }
}

fn push_castling_moves(board: &Board, color: Color, moves: &mut MoveBuf) {
    let rank = if color == Color::White { 0 } else { 7 };
    let (king_side_right, queen_side_right) = if color == Color::White {
        (board.castling.white_kingside, board.castling.white_queenside)
    } else {
        (board.castling.black_kingside, board.castling.black_queenside)
    };
    let king_sq = sq(4, rank);
    if board.squares[king_sq as usize].map(|p| p.kind) != Some(PieceType::King) {
        return;
    }
    let enemy = color.opposite();
    if is_square_attacked(board, king_sq, enemy) {
        return; // Cannot castle out of check.
    }

    if king_side_right {
        let f_sq = sq(5, rank);
        let g_sq = sq(6, rank);
        let h_sq = sq(7, rank);
        let rook_ok = board.squares[h_sq as usize].map(|p| (p.color, p.kind)) == Some((color, PieceType::Rook));
        if rook_ok
            && board.squares[f_sq as usize].is_none()
            && board.squares[g_sq as usize].is_none()
            && !is_square_attacked(board, f_sq, enemy)
            && !is_square_attacked(board, g_sq, enemy)
        {
            moves.push(Move { from: king_sq, to: g_sq, flag: MoveFlag::CastleKingSide });
        }
    }
    if queen_side_right {
        let d_sq = sq(3, rank);
        let c_sq = sq(2, rank);
        let b_sq = sq(1, rank);
        let a_sq = sq(0, rank);
        let rook_ok = board.squares[a_sq as usize].map(|p| (p.color, p.kind)) == Some((color, PieceType::Rook));
        if rook_ok
            && board.squares[d_sq as usize].is_none()
            && board.squares[c_sq as usize].is_none()
            && board.squares[b_sq as usize].is_none()
            && !is_square_attacked(board, d_sq, enemy)
            && !is_square_attacked(board, c_sq, enemy)
        {
            moves.push(Move { from: king_sq, to: c_sq, flag: MoveFlag::CastleQueenSide });
        }
    }
}

/// Fills `out` with all pseudo-legal moves for `color` (does not exclude
/// moves that leave the mover's own king in check).
pub fn generate_pseudo_legal_moves_into(board: &Board, color: Color, out: &mut MoveBuf) {
    generate_moves_into(board, color, out, false);
}

/// Fills `out` with captures and promotions only (used by quiescence
/// search, which never needs quiet moves).
pub fn generate_captures_into(board: &Board, color: Color, out: &mut MoveBuf) {
    generate_moves_into(board, color, out, true);
}

fn generate_moves_into(board: &Board, color: Color, out: &mut MoveBuf, captures_only: bool) {
    // Walk each piece kind through its own bitboard: no kind lookup per move.
    let pcs = *board.color_pieces(color);
    let own = board.occupancy(color);
    let enemy = board.occupancy(color.opposite());
    let all = own | enemy;

    let mut bb = pcs[0];
    while bb != 0 {
        let from = bb.trailing_zeros() as u8;
        bb &= bb - 1;
        push_pawn_moves(board, from, out, captures_only);
    }
    let mut bb = pcs[1];
    while bb != 0 {
        let from = bb.trailing_zeros() as u8;
        bb &= bb - 1;
        let targets = TABLES.knight[from as usize] & !own;
        push_targets(from, targets, enemy, out, captures_only);
    }
    let mut bb = pcs[2];
    while bb != 0 {
        let from = bb.trailing_zeros() as u8;
        bb &= bb - 1;
        let targets = sliding_attacks(from, all, &BISHOP_RAYS) & !own;
        push_targets(from, targets, enemy, out, captures_only);
    }
    let mut bb = pcs[3];
    while bb != 0 {
        let from = bb.trailing_zeros() as u8;
        bb &= bb - 1;
        let targets = sliding_attacks(from, all, &ROOK_RAYS) & !own;
        push_targets(from, targets, enemy, out, captures_only);
    }
    let mut bb = pcs[4];
    while bb != 0 {
        let from = bb.trailing_zeros() as u8;
        bb &= bb - 1;
        let targets = sliding_attacks(from, all, &BISHOP_RAYS) & !own;
        push_targets(from, targets, enemy, out, captures_only);
        let targets = sliding_attacks(from, all, &ROOK_RAYS) & !own;
        push_targets(from, targets, enemy, out, captures_only);
    }
    let mut bb = pcs[5];
    while bb != 0 {
        let from = bb.trailing_zeros() as u8;
        bb &= bb - 1;
        let targets = TABLES.king[from as usize] & !own;
        push_targets(from, targets, enemy, out, captures_only);
    }
    if !captures_only {
        push_castling_moves(board, color, out);
    }
}

/// All pseudo-legal moves for the side to move (does not yet exclude moves
/// that leave the mover's own king in check).
pub fn generate_pseudo_legal_moves(board: &Board) -> Vec<Move> {
    generate_pseudo_legal_moves_for(board, board.side_to_move)
}

/// All pseudo-legal moves for `color` (used by mobility evaluation without
/// cloning the board to flip the side to move).
pub fn generate_pseudo_legal_moves_for(board: &Board, color: Color) -> Vec<Move> {
    let mut buf = MoveBuf::new();
    generate_pseudo_legal_moves_into(board, color, &mut buf);
    buf.as_slice().to_vec()
}

/// All fully legal moves for the side to move.
pub fn generate_legal_moves(board: &Board) -> Vec<Move> {
    let color = board.side_to_move;
    let mut scratch = board.clone();
    let mut buf = MoveBuf::new();
    generate_pseudo_legal_moves_into(board, color, &mut buf);
    let mut legal = Vec::with_capacity(buf.len());
    for &mv in buf.as_slice() {
        let undo = scratch.make_move(mv);
        if !in_check(&scratch, color) {
            legal.push(mv);
        }
        scratch.unmake_move(undo);
    }
    legal
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GameStatus {
    InProgress,
    Checkmate(Color), // color that was mated (i.e. the loser)
    Stalemate,
    DrawByFiftyMoveRule,
}

pub fn game_status(board: &Board) -> GameStatus {
    let legal = generate_legal_moves(board);
    if legal.is_empty() {
        return if in_check(board, board.side_to_move) {
            GameStatus::Checkmate(board.side_to_move)
        } else {
            GameStatus::Stalemate
        };
    }
    if board.halfmove_clock >= 100 {
        return GameStatus::DrawByFiftyMoveRule;
    }
    GameStatus::InProgress
}
