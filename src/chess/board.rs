//! Mailbox board representation plus make/unmake move and Zobrist hashing.
//!
//! A simple 8x8 mailbox (`[Option<Piece>; 64]`) was chosen over bitboards for
//! the first prototype: it is far easier to verify by hand and to debug,
//! which matters more than raw speed before the engine's correctness has
//! been established via perft (see tests/perft_tests.rs). Migrating the
//! internal representation to bitboards later is a drop-in change behind
//! this same public API.

use super::types::*;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Board {
    pub squares: [Option<Piece>; 64],
    pub side_to_move: Color,
    pub castling: CastlingRights,
    pub en_passant: Option<Square>,
    pub halfmove_clock: u32,
    pub fullmove_number: u32,
    pub hash: u64,
    /// Cached king squares: [White, Black]. Kept in sync by make/unmake so
    /// check detection does not scan the whole board at every node.
    king_sq: [Option<Square>; 2],
    /// Occupancy bitboards: [White, Black]. Kept in sync by make/unmake so
    /// move generation and evaluation only touch real pieces.
    occ: [u64; 2],
}

/// Information needed to undo a null move (passing the turn).
#[derive(Clone, Debug)]
pub struct NullUndo {
    pub en_passant: Option<Square>,
    pub halfmove_clock: u32,
    pub hash: u64,
}

/// Information needed to undo a move exactly as it was before `make_move`.
#[derive(Clone, Debug)]
pub struct UndoState {
    pub mv: Move,
    pub captured: Option<Piece>,
    pub castling: CastlingRights,
    pub en_passant: Option<Square>,
    pub halfmove_clock: u32,
    pub hash: u64,
    occ: [u64; 2],
}

struct ZobristKeys {
    piece_square: [[u64; 64]; 12], // [color*6+piece_index][square]
    side_to_move: u64,
    castling: [u64; 16],
    en_passant_file: [u64; 8],
}

fn zobrist() -> &'static ZobristKeys {
    static KEYS: OnceLock<ZobristKeys> = OnceLock::new();
    KEYS.get_or_init(|| {
        // Deterministic xorshift64* PRNG so builds are reproducible; this is
        // purely for hash-table indexing, not cryptography.
        let mut state: u64 = 0x9E3779B97F4A7C15;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut piece_square = [[0u64; 64]; 12];
        for p in piece_square.iter_mut() {
            for v in p.iter_mut() {
                *v = next();
            }
        }
        let mut castling = [0u64; 16];
        for v in castling.iter_mut() {
            *v = next();
        }
        let mut en_passant_file = [0u64; 8];
        for v in en_passant_file.iter_mut() {
            *v = next();
        }
        ZobristKeys {
            piece_square,
            side_to_move: next(),
            castling,
            en_passant_file,
        }
    })
}

fn piece_key_index(p: Piece) -> usize {
    let color_offset = match p.color {
        Color::White => 0,
        Color::Black => 6,
    };
    color_offset + p.kind.index()
}

fn castling_index(c: CastlingRights) -> usize {
    (c.white_kingside as usize)
        | ((c.white_queenside as usize) << 1)
        | ((c.black_kingside as usize) << 2)
        | ((c.black_queenside as usize) << 3)
}

impl Board {
    pub fn startpos() -> Board {
        Board::from_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1")
            .expect("startpos FEN is well-formed")
    }

    pub fn from_fen(fen: &str) -> Result<Board, String> {
        let parts: Vec<&str> = fen.split_whitespace().collect();
        if parts.len() < 4 {
            return Err(format!("FEN has too few fields: '{fen}'"));
        }
        let mut squares: [Option<Piece>; 64] = [None; 64];
        let ranks: Vec<&str> = parts[0].split('/').collect();
        if ranks.len() != 8 {
            return Err(format!("FEN board must have 8 ranks, got {}", ranks.len()));
        }
        for (rank_from_top, rank_str) in ranks.iter().enumerate() {
            let rank = 7 - rank_from_top as u8; // FEN rank 8 is listed first
            let mut file = 0u8;
            for c in rank_str.chars() {
                if let Some(empty) = c.to_digit(10) {
                    file += empty as u8;
                } else {
                    let color = if c.is_uppercase() { Color::White } else { Color::Black };
                    let kind = match c.to_ascii_lowercase() {
                        'p' => PieceType::Pawn,
                        'n' => PieceType::Knight,
                        'b' => PieceType::Bishop,
                        'r' => PieceType::Rook,
                        'q' => PieceType::Queen,
                        'k' => PieceType::King,
                        other => return Err(format!("invalid FEN piece char '{other}'")),
                    };
                    if file > 7 {
                        return Err("FEN rank has too many squares".into());
                    }
                    squares[sq(file, rank) as usize] = Some(Piece { color, kind });
                    file += 1;
                }
            }
        }
        let side_to_move = match parts[1] {
            "w" => Color::White,
            "b" => Color::Black,
            other => return Err(format!("invalid side to move '{other}'")),
        };
        let mut castling = CastlingRights::default();
        if parts[2] != "-" {
            for c in parts[2].chars() {
                match c {
                    'K' => castling.white_kingside = true,
                    'Q' => castling.white_queenside = true,
                    'k' => castling.black_kingside = true,
                    'q' => castling.black_queenside = true,
                    other => return Err(format!("invalid castling char '{other}'")),
                }
            }
        }
        let en_passant = if parts[3] == "-" { None } else { parse_square(parts[3]) };
        let halfmove_clock = parts.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
        let fullmove_number = parts.get(5).and_then(|s| s.parse().ok()).unwrap_or(1);

        let mut king_sq = [None; 2];
        for (i, slot) in squares.iter().enumerate() {
            if let Some(p) = slot {
                if p.kind == PieceType::King {
                    king_sq[if p.color == Color::White { 0 } else { 1 }] = Some(i as Square);
                }
            }
        }
        let mut occ = [0u64; 2];
        for (i, slot) in squares.iter().enumerate() {
            if let Some(p) = slot {
                occ[if p.color == Color::White { 0 } else { 1 }] |= 1u64 << i;
            }
        }
        let mut board = Board {
            squares,
            side_to_move,
            castling,
            en_passant,
            halfmove_clock,
            fullmove_number,
            hash: 0,
            king_sq,
            occ,
        };
        board.hash = board.compute_hash();
        Ok(board)
    }

    pub fn to_fen(&self) -> String {
        let mut out = String::new();
        for rank_from_top in 0..8u8 {
            let rank = 7 - rank_from_top;
            let mut empty = 0u8;
            for file in 0..8u8 {
                match self.squares[sq(file, rank) as usize] {
                    None => empty += 1,
                    Some(p) => {
                        if empty > 0 {
                            out.push((b'0' + empty) as char);
                            empty = 0;
                        }
                        let c = match p.kind {
                            PieceType::Pawn => 'p',
                            PieceType::Knight => 'n',
                            PieceType::Bishop => 'b',
                            PieceType::Rook => 'r',
                            PieceType::Queen => 'q',
                            PieceType::King => 'k',
                        };
                        out.push(if p.color == Color::White { c.to_ascii_uppercase() } else { c });
                    }
                }
            }
            if empty > 0 {
                out.push((b'0' + empty) as char);
            }
            if rank_from_top != 7 {
                out.push('/');
            }
        }
        out.push(' ');
        out.push(if self.side_to_move == Color::White { 'w' } else { 'b' });
        out.push(' ');
        let mut any_castle = false;
        if self.castling.white_kingside {
            out.push('K');
            any_castle = true;
        }
        if self.castling.white_queenside {
            out.push('Q');
            any_castle = true;
        }
        if self.castling.black_kingside {
            out.push('k');
            any_castle = true;
        }
        if self.castling.black_queenside {
            out.push('q');
            any_castle = true;
        }
        if !any_castle {
            out.push('-');
        }
        out.push(' ');
        out.push_str(&self.en_passant.map(square_name).unwrap_or_else(|| "-".to_string()));
        out.push(' ');
        out.push_str(&self.halfmove_clock.to_string());
        out.push(' ');
        out.push_str(&self.fullmove_number.to_string());
        out
    }

    fn compute_hash(&self) -> u64 {
        let z = zobrist();
        let mut h = 0u64;
        for (i, slot) in self.squares.iter().enumerate() {
            if let Some(p) = slot {
                h ^= z.piece_square[piece_key_index(*p)][i];
            }
        }
        if self.side_to_move == Color::Black {
            h ^= z.side_to_move;
        }
        h ^= z.castling[castling_index(self.castling)];
        if let Some(epsq) = self.en_passant {
            h ^= z.en_passant_file[file_of(epsq) as usize];
        }
        h
    }

    pub fn king_square(&self, color: Color) -> Option<Square> {
        self.king_sq[if color == Color::White { 0 } else { 1 }]
    }

    /// Bitboard of all squares occupied by pieces of `color`.
    #[inline]
    pub fn occupancy(&self, color: Color) -> u64 {
        self.occ[if color == Color::White { 0 } else { 1 }]
    }

    /// Applies a move that the caller guarantees is at least pseudo-legal.
    /// Returns the undo information needed to reverse it exactly.
    pub fn make_move(&mut self, mv: Move) -> UndoState {
        let z = zobrist();
        let undo = UndoState {
            mv,
            captured: match mv.flag {
                MoveFlag::EnPassantCapture => {
                    let cap_sq = sq(file_of(mv.to), rank_of(mv.from));
                    self.squares[cap_sq as usize]
                }
                _ => self.squares[mv.to as usize],
            },
            castling: self.castling,
            en_passant: self.en_passant,
            halfmove_clock: self.halfmove_clock,
            hash: self.hash,
            occ: self.occ,
        };

        let moving = self.squares[mv.from as usize].expect("make_move called on empty square");
        let ci = if moving.color == Color::White { 0 } else { 1 };
        let oi = 1 - ci;

        // Clear old en passant / castling hash contributions before mutating state.
        if let Some(epsq) = self.en_passant {
            self.hash ^= z.en_passant_file[file_of(epsq) as usize];
        }
        self.hash ^= z.castling[castling_index(self.castling)];

        // Remove captured piece (including en passant).
        if mv.flag == MoveFlag::EnPassantCapture {
            let cap_sq = sq(file_of(mv.to), rank_of(mv.from));
            if let Some(cap) = self.squares[cap_sq as usize].take() {
                self.hash ^= z.piece_square[piece_key_index(cap)][cap_sq as usize];
                self.occ[oi] &= !(1u64 << cap_sq);
            }
        } else if let Some(cap) = self.squares[mv.to as usize] {
            self.hash ^= z.piece_square[piece_key_index(cap)][mv.to as usize];
            self.occ[oi] &= !(1u64 << mv.to);
        }

        // Move the piece (handling promotion).
        self.hash ^= z.piece_square[piece_key_index(moving)][mv.from as usize];
        self.squares[mv.from as usize] = None;
        self.occ[ci] &= !(1u64 << mv.from);
        self.occ[ci] |= 1u64 << mv.to;
        let placed = if let Some(promo) = mv.promotion() {
            Piece { color: moving.color, kind: promo }
        } else {
            moving
        };
        self.hash ^= z.piece_square[piece_key_index(placed)][mv.to as usize];
        self.squares[mv.to as usize] = Some(placed);
        if moving.kind == PieceType::King {
            self.king_sq[if moving.color == Color::White { 0 } else { 1 }] = Some(mv.to);
        }

        // Castling: move the rook too.
        match mv.flag {
            MoveFlag::CastleKingSide => {
                let rank = rank_of(mv.from);
                let rook_from = sq(7, rank);
                let rook_to = sq(5, rank);
                let rook = self.squares[rook_from as usize].take().expect("rook present for castling");
                self.hash ^= z.piece_square[piece_key_index(rook)][rook_from as usize];
                self.hash ^= z.piece_square[piece_key_index(rook)][rook_to as usize];
                self.squares[rook_to as usize] = Some(rook);
                self.occ[ci] &= !(1u64 << rook_from);
                self.occ[ci] |= 1u64 << rook_to;
            }
            MoveFlag::CastleQueenSide => {
                let rank = rank_of(mv.from);
                let rook_from = sq(0, rank);
                let rook_to = sq(3, rank);
                let rook = self.squares[rook_from as usize].take().expect("rook present for castling");
                self.hash ^= z.piece_square[piece_key_index(rook)][rook_from as usize];
                self.hash ^= z.piece_square[piece_key_index(rook)][rook_to as usize];
                self.squares[rook_to as usize] = Some(rook);
                self.occ[ci] &= !(1u64 << rook_from);
                self.occ[ci] |= 1u64 << rook_to;
            }
            _ => {}
        }

        // Update castling rights.
        let clear_rights_for_square = |rights: &mut CastlingRights, s: Square| {
            if s == sq(4, 0) {
                rights.white_kingside = false;
                rights.white_queenside = false;
            } else if s == sq(4, 7) {
                rights.black_kingside = false;
                rights.black_queenside = false;
            } else if s == sq(7, 0) {
                rights.white_kingside = false;
            } else if s == sq(0, 0) {
                rights.white_queenside = false;
            } else if s == sq(7, 7) {
                rights.black_kingside = false;
            } else if s == sq(0, 7) {
                rights.black_queenside = false;
            }
        };
        clear_rights_for_square(&mut self.castling, mv.from);
        clear_rights_for_square(&mut self.castling, mv.to);

        // New en passant target square, if this was a double pawn push.
        self.en_passant = if mv.flag == MoveFlag::DoublePawnPush {
            Some(sq(file_of(mv.from), (rank_of(mv.from) + rank_of(mv.to)) / 2))
        } else {
            None
        };

        self.hash ^= z.castling[castling_index(self.castling)];
        if let Some(epsq) = self.en_passant {
            self.hash ^= z.en_passant_file[file_of(epsq) as usize];
        }

        // Halfmove clock: reset on pawn moves and captures.
        if moving.kind == PieceType::Pawn || mv.is_capture() {
            self.halfmove_clock = 0;
        } else {
            self.halfmove_clock += 1;
        }
        if self.side_to_move == Color::Black {
            self.fullmove_number += 1;
        }

        self.side_to_move = self.side_to_move.opposite();
        self.hash ^= z.side_to_move;

        undo
    }

    /// Pass the turn without moving a piece (used by null-move pruning).
    pub fn make_null_move(&mut self) -> NullUndo {
        let z = zobrist();
        let undo = NullUndo {
            en_passant: self.en_passant,
            halfmove_clock: self.halfmove_clock,
            hash: self.hash,
        };
        if let Some(epsq) = self.en_passant {
            self.hash ^= z.en_passant_file[file_of(epsq) as usize];
        }
        self.en_passant = None;
        self.side_to_move = self.side_to_move.opposite();
        self.hash ^= z.side_to_move;
        self.halfmove_clock += 1;
        undo
    }

    pub fn unmake_null_move(&mut self, undo: NullUndo) {
        self.side_to_move = self.side_to_move.opposite();
        self.en_passant = undo.en_passant;
        self.halfmove_clock = undo.halfmove_clock;
        self.hash = undo.hash;
    }

    /// Stable key for openings and learning: piece placement, side to move
    /// and castling rights (no clocks, no en passant square).
    pub fn key3(&self) -> String {
        let fen = self.to_fen();
        fen.split_whitespace().take(3).collect::<Vec<_>>().join(" ")
    }

    pub fn unmake_move(&mut self, undo: UndoState) {
        self.side_to_move = self.side_to_move.opposite();
        self.occ = undo.occ;
        let mv = undo.mv;
        let moved_to = self.squares[mv.to as usize].expect("piece must be on destination to unmake");
        let original = if mv.promotion().is_some() {
            Piece { color: moved_to.color, kind: PieceType::Pawn }
        } else {
            moved_to
        };
        self.squares[mv.to as usize] = None;
        self.squares[mv.from as usize] = Some(original);
        if original.kind == PieceType::King {
            self.king_sq[if original.color == Color::White { 0 } else { 1 }] = Some(mv.from);
        }

        match mv.flag {
            MoveFlag::EnPassantCapture => {
                let cap_sq = sq(file_of(mv.to), rank_of(mv.from));
                self.squares[cap_sq as usize] = undo.captured;
            }
            MoveFlag::CastleKingSide => {
                let rank = rank_of(mv.from);
                let rook = self.squares[sq(5, rank) as usize].take();
                self.squares[sq(7, rank) as usize] = rook;
            }
            MoveFlag::CastleQueenSide => {
                let rank = rank_of(mv.from);
                let rook = self.squares[sq(3, rank) as usize].take();
                self.squares[sq(0, rank) as usize] = rook;
            }
            _ => {
                self.squares[mv.to as usize] = undo.captured;
            }
        }

        self.castling = undo.castling;
        self.en_passant = undo.en_passant;
        self.halfmove_clock = undo.halfmove_clock;
        // fullmove_number was incremented in make_move only when the mover was Black;
        // after flipping side_to_move back above, side_to_move now equals the mover.
        if self.side_to_move == Color::Black {
            self.fullmove_number -= 1;
        }
        self.hash = undo.hash;
    }
}
