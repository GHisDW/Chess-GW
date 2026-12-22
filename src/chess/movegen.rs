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

const KNIGHT_OFFSETS: [(i8, i8); 8] = [
    (1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2),
];
const KING_OFFSETS: [(i8, i8); 8] = [
    (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1),
];
const BISHOP_DIRS: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
const ROOK_DIRS: [(i8, i8); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// Maximum number of pseudo-legal moves in any position (the known maximum
/// of legal moves is 218, so 256 leaves room for pinned pieces).
pub const MAX_MOVES: usize = 256;

/// A move that no legal move equals; used to fill the fixed buffer.
const PLACEHOLDER: Move = Move { from: 0, to: 0, flag: MoveFlag::Quiet };

/// Fixed-size move buffer. Keeping it on the stack removes the heap
/// allocation that a `Vec` per node would need.
pub struct MoveBuf {
    moves: [Move; MAX_MOVES],
    len: usize,
}

impl MoveBuf {
    #[inline]
    pub fn new() -> MoveBuf {
        MoveBuf { moves: [PLACEHOLDER; MAX_MOVES], len: 0 }
    }

    #[inline]
    pub fn push(&mut self, mv: Move) {
        if self.len < MAX_MOVES {
            self.moves[self.len] = mv;
            self.len += 1;
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [Move] {
        &mut self.moves[..self.len]
    }

    #[inline]
    pub fn as_slice(&self) -> &[Move] {
        &self.moves[..self.len]
    }
}
fn in_bounds(file: i8, rank: i8) -> bool {
    (0..8).contains(&file) && (0..8).contains(&rank)
}

/// True if `square` is attacked by any piece of `by_color` on the current board.
/// Used both for check detection and for verifying the king doesn't pass
/// through check while castling.
pub fn is_square_attacked(board: &Board, square: Square, by_color: Color) -> bool {
    let sf = file_of(square) as i8;
    let sr = rank_of(square) as i8;

    // Pawn attacks: a pawn of `by_color` attacks `square` from behind it
    // (relative to its direction of travel).
    let pawn_rank_delta: i8 = if by_color == Color::White { -1 } else { 1 };
    for df in [-1i8, 1] {
        let f = sf + df;
        let r = sr + pawn_rank_delta;
        if in_bounds(f, r) {
            if let Some(p) = board.squares[sq(f as u8, r as u8) as usize] {
                if p.color == by_color && p.kind == PieceType::Pawn {
                    return true;
                }
            }
        }
    }

    for (df, dr) in KNIGHT_OFFSETS {
        let f = sf + df;
        let r = sr + dr;
        if in_bounds(f, r) {
            if let Some(p) = board.squares[sq(f as u8, r as u8) as usize] {
                if p.color == by_color && p.kind == PieceType::Knight {
                    return true;
                }
            }
        }
    }

    for (df, dr) in KING_OFFSETS {
        let f = sf + df;
        let r = sr + dr;
        if in_bounds(f, r) {
            if let Some(p) = board.squares[sq(f as u8, r as u8) as usize] {
                if p.color == by_color && p.kind == PieceType::King {
                    return true;
                }
            }
        }
    }

    for (df, dr) in BISHOP_DIRS {
        let mut f = sf + df;
        let mut r = sr + dr;
        while in_bounds(f, r) {
            if let Some(p) = board.squares[sq(f as u8, r as u8) as usize] {
                if p.color == by_color && (p.kind == PieceType::Bishop || p.kind == PieceType::Queen) {
                    return true;
                }
                break;
            }
            f += df;
            r += dr;
        }
    }

    for (df, dr) in ROOK_DIRS {
        let mut f = sf + df;
        let mut r = sr + dr;
        while in_bounds(f, r) {
            if let Some(p) = board.squares[sq(f as u8, r as u8) as usize] {
                if p.color == by_color && (p.kind == PieceType::Rook || p.kind == PieceType::Queen) {
                    return true;
                }
                break;
            }
            f += df;
            r += dr;
        }
    }

    false
}

pub fn in_check(board: &Board, color: Color) -> bool {
    match board.king_square(color) {
        Some(ks) => is_square_attacked(board, ks, color.opposite()),
        None => false, // No king on the board (e.g. constructed test position).
    }
}

fn push_pawn_moves(board: &Board, from: Square, moves: &mut MoveBuf, captures_only: bool) {
    let piece = board.squares[from as usize].unwrap();
    let color = piece.color;
    let (dir, start_rank, promo_rank): (i8, u8, u8) = if color == Color::White {
        (1, 1, 7)
    } else {
        (-1, 6, 0)
    };
    let f = file_of(from) as i8;
    let r = rank_of(from) as i8;

    let one_r = r + dir;
    if in_bounds(f, one_r) {
        let to = sq(f as u8, one_r as u8);
        if board.squares[to as usize].is_none() {
            if one_r as u8 == promo_rank {
                for promo in [PieceType::Queen, PieceType::Rook, PieceType::Bishop, PieceType::Knight] {
                    moves.push(Move { from, to, flag: MoveFlag::Promotion(promo) });
                }
            } else if !captures_only {
                moves.push(Move { from, to, flag: MoveFlag::Quiet });
                if rank_of(from) == start_rank {
                    let two_r = r + 2 * dir;
                    let to2 = sq(f as u8, two_r as u8);
                    if board.squares[to2 as usize].is_none() {
                        moves.push(Move { from, to: to2, flag: MoveFlag::DoublePawnPush });
                    }
                }
            }
        }
    }

    for df in [-1i8, 1] {
        let cf = f + df;
        let cr = r + dir;
        if !in_bounds(cf, cr) {
            continue;
        }
        let to = sq(cf as u8, cr as u8);
        if let Some(target) = board.squares[to as usize] {
            if target.color != color {
                if cr as u8 == promo_rank {
                    for promo in [PieceType::Queen, PieceType::Rook, PieceType::Bishop, PieceType::Knight] {
                        moves.push(Move { from, to, flag: MoveFlag::PromotionCapture(promo) });
                    }
                } else {
                    moves.push(Move { from, to, flag: MoveFlag::Capture });
                }
            }
        } else if board.en_passant == Some(to) {
            moves.push(Move { from, to, flag: MoveFlag::EnPassantCapture });
        }
    }
}

fn push_sliding_moves(board: &Board, from: Square, dirs: &[(i8, i8)], moves: &mut MoveBuf, captures_only: bool) {
    let piece = board.squares[from as usize].unwrap();
    let f0 = file_of(from) as i8;
    let r0 = rank_of(from) as i8;
    for (df, dr) in dirs {
        let mut f = f0 + df;
        let mut r = r0 + dr;
        while in_bounds(f, r) {
            let to = sq(f as u8, r as u8);
            match board.squares[to as usize] {
                None => {
                    if !captures_only {
                        moves.push(Move { from, to, flag: MoveFlag::Quiet });
                    }
                }
                Some(target) => {
                    if target.color != piece.color {
                        moves.push(Move { from, to, flag: MoveFlag::Capture });
                    }
                    break;
                }
            }
            f += df;
            r += dr;
        }
    }
}

fn push_stepping_moves(board: &Board, from: Square, offsets: &[(i8, i8)], moves: &mut MoveBuf, captures_only: bool) {
    let piece = board.squares[from as usize].unwrap();
    let f0 = file_of(from) as i8;
    let r0 = rank_of(from) as i8;
    for (df, dr) in offsets {
        let f = f0 + df;
        let r = r0 + dr;
        if !in_bounds(f, r) {
            continue;
        }
        let to = sq(f as u8, r as u8);
        match board.squares[to as usize] {
            None => {
                if !captures_only {
                    moves.push(Move { from, to, flag: MoveFlag::Quiet });
                }
            }
            Some(target) if target.color != piece.color => {
                moves.push(Move { from, to, flag: MoveFlag::Capture })
            }
            _ => {}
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
    // Walk only the pieces of `color` through their occupancy bitboard.
    let mut bb = board.occupancy(color);
    while bb != 0 {
        let from = bb.trailing_zeros() as u8;
        bb &= bb - 1;
        let Some(piece) = board.squares[from as usize] else { continue };
        match piece.kind {
            PieceType::Pawn => push_pawn_moves(board, from, out, captures_only),
            PieceType::Knight => push_stepping_moves(board, from, &KNIGHT_OFFSETS, out, captures_only),
            PieceType::Bishop => push_sliding_moves(board, from, &BISHOP_DIRS, out, captures_only),
            PieceType::Rook => push_sliding_moves(board, from, &ROOK_DIRS, out, captures_only),
            PieceType::Queen => {
                push_sliding_moves(board, from, &BISHOP_DIRS, out, captures_only);
                push_sliding_moves(board, from, &ROOK_DIRS, out, captures_only);
            }
            PieceType::King => push_stepping_moves(board, from, &KING_OFFSETS, out, captures_only),
        }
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
