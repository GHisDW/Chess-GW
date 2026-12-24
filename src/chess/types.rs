//! Fundamental chess types: colors, piece kinds, squares, and moves.
//!
//! Squares are indexed 0..=63 with a1 = 0, h1 = 7, a8 = 56, h8 = 63
//! (standard "little-endian rank-file" layout used by most engines).

use std::fmt;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Color {
    White,
    Black,
}

impl Color {
    #[inline(always)]
    pub fn opposite(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PieceType {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

impl PieceType {
    pub const ALL: [PieceType; 6] = [
        PieceType::Pawn,
        PieceType::Knight,
        PieceType::Bishop,
        PieceType::Rook,
        PieceType::Queen,
        PieceType::King,
    ];

    /// Index 0..=5, used for piece-square tables and Zobrist hashing.
    pub fn index(self) -> usize {
        match self {
            PieceType::Pawn => 0,
            PieceType::Knight => 1,
            PieceType::Bishop => 2,
            PieceType::Rook => 3,
            PieceType::Queen => 4,
            PieceType::King => 5,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Piece {
    pub color: Color,
    pub kind: PieceType,
}

pub type Square = u8; // 0..=63

#[inline(always)]
pub fn sq(file: u8, rank: u8) -> Square {
    rank * 8 + file
}
#[inline(always)]
pub fn file_of(s: Square) -> u8 {
    s & 7
}
#[inline(always)]
pub fn rank_of(s: Square) -> u8 {
    s >> 3
}

pub fn square_name(s: Square) -> String {
    let f = (b'a' + file_of(s)) as char;
    let r = (b'1' + rank_of(s)) as char;
    format!("{f}{r}")
}

pub fn parse_square(text: &str) -> Option<Square> {
    let bytes = text.as_bytes();
    if bytes.len() != 2 {
        return None;
    }
    let file = bytes[0].checked_sub(b'a')?;
    let rank = bytes[1].checked_sub(b'1')?;
    if file > 7 || rank > 7 {
        return None;
    }
    Some(sq(file, rank))
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MoveFlag {
    Quiet,
    DoublePawnPush,
    CastleKingSide,
    CastleQueenSide,
    Capture,
    EnPassantCapture,
    Promotion(PieceType),
    PromotionCapture(PieceType),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Move {
    pub from: Square,
    pub to: Square,
    pub flag: MoveFlag,
}

impl Move {
    #[inline(always)]
    pub fn is_capture(&self) -> bool {
        matches!(
            self.flag,
            MoveFlag::Capture | MoveFlag::EnPassantCapture | MoveFlag::PromotionCapture(_)
        )
    }

    #[inline(always)]
    pub fn promotion(&self) -> Option<PieceType> {
        match self.flag {
            MoveFlag::Promotion(p) | MoveFlag::PromotionCapture(p) => Some(p),
            _ => None,
        }
    }

    /// UCI long algebraic notation, e.g. "e2e4", "e7e8q".
    pub fn to_uci(&self) -> String {
        let mut s = format!("{}{}", square_name(self.from), square_name(self.to));
        if let Some(p) = self.promotion() {
            s.push(match p {
                PieceType::Queen => 'q',
                PieceType::Rook => 'r',
                PieceType::Bishop => 'b',
                PieceType::Knight => 'n',
                _ => unreachable!("only minor/major pieces are legal promotions"),
            });
        }
        s
    }
}

impl fmt::Display for Move {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_uci())
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct CastlingRights {
    pub white_kingside: bool,
    pub white_queenside: bool,
    pub black_kingside: bool,
    pub black_queenside: bool,
}
