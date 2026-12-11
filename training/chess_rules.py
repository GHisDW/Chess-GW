"""Deterministic chess rules, FEN, legal move validation, SAN, and PGN export.

Used by the training orchestrator, tactical motif detector, and PGN recorder.
Every move returned by Chess-GW or Stockfish is validated against legal moves
before it is applied or recorded.
"""

from __future__ import annotations

from dataclasses import dataclass, field
import datetime
from typing import Dict, List, Optional, Tuple


STARTPOS_FEN = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"

PIECE_VALUES = {
    "P": 100,
    "N": 320,
    "B": 330,
    "R": 500,
    "Q": 900,
    "K": 20000,
}

FILES = "abcdefgh"
RANKS = "12345678"

KNIGHT_DELTAS = [(1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2)]
KING_DELTAS = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)]
BISHOP_DIRS = [(1, 1), (1, -1), (-1, 1), (-1, -1)]
ROOK_DIRS = [(1, 0), (-1, 0), (0, 1), (0, -1)]


def sq(file_idx: int, rank_idx: int) -> int:
    return rank_idx * 8 + file_idx


def file_of(s: int) -> int:
    return s % 8


def rank_of(s: int) -> int:
    return s // 8


def sq_name(s: int) -> str:
    return f"{FILES[file_of(s)]}{RANKS[rank_of(s)]}"


def parse_sq(text: str) -> Optional[int]:
    if len(text) != 2:
        return None
    f = FILES.find(text[0])
    r = RANKS.find(text[1])
    if f < 0 or r < 0:
        return None
    return sq(f, r)


def in_bounds(f: int, r: int) -> bool:
    return 0 <= f < 8 and 0 <= r < 8


@dataclass(frozen=True)
class Piece:
    color: str  # "w" or "b"
    kind: str   # "P", "N", "B", "R", "Q", "K"

    def fen_char(self) -> str:
        return self.kind.upper() if self.color == "w" else self.kind.lower()

    @staticmethod
    def from_fen_char(ch: str) -> Optional["Piece"]:
        if ch not in "PNBRQKpnbrqk":
            return None
        color = "w" if ch.isupper() else "b"
        return Piece(color=color, kind=ch.upper())


@dataclass(frozen=True)
class Move:
    from_sq: int
    to_sq: int
    promotion: Optional[str] = None  # "Q", "R", "B", "N"
    captured: Optional[Piece] = None
    is_en_passant: bool = False
    is_castling: Optional[str] = None  # "K" or "Q"

    def to_uci(self) -> str:
        promo = self.promotion.lower() if self.promotion else ""
        return f"{sq_name(self.from_sq)}{sq_name(self.to_sq)}{promo}"


def opp_color(color: str) -> str:
    return "b" if color == "w" else "w"


@dataclass
class BoardState:
    squares: List[Optional[Piece]] = field(default_factory=lambda: [None] * 64)
    side_to_move: str = "w"
    castling: str = "KQkq"
    en_passant: Optional[int] = None
    halfmove_clock: int = 0
    fullmove_number: int = 1
    history_keys: List[str] = field(default_factory=list)

    @classmethod
    def startpos(cls) -> "BoardState":
        return cls.from_fen(STARTPOS_FEN)

    @classmethod
    def from_fen(cls, fen: str) -> "BoardState":
        parts = fen.strip().split()
        if len(parts) < 4:
            raise ValueError(f"Invalid FEN: {fen}")
        board_str, side, castling, ep = parts[0], parts[1], parts[2], parts[3]
        halfmove = int(parts[4]) if len(parts) > 4 else 0
        fullmove = int(parts[5]) if len(parts) > 5 else 1

        squares: List[Optional[Piece]] = [None] * 64
        ranks = board_str.split("/")
        if len(ranks) != 8:
            raise ValueError(f"Invalid FEN board ranks: {fen}")
        for fen_rank_idx, rank_str in enumerate(ranks):
            r = 7 - fen_rank_idx
            f = 0
            for ch in rank_str:
                if ch.isdigit():
                    f += int(ch)
                else:
                    p = Piece.from_fen_char(ch)
                    if p is None or f >= 8:
                        raise ValueError(f"Invalid FEN piece '{ch}' in {fen}")
                    squares[sq(f, r)] = p
                    f += 1
            if f != 8:
                raise ValueError(f"Invalid rank width in FEN: {fen}")

        if side not in ("w", "b"):
            raise ValueError(f"Invalid side to move in FEN: {side}")
        ep_sq = None if ep == "-" else parse_sq(ep)
        b = cls(
            squares=squares,
            side_to_move=side,
            castling="" if castling == "-" else castling,
            en_passant=ep_sq,
            halfmove_clock=halfmove,
            fullmove_number=fullmove,
        )
        b.history_keys = [b.repetition_key()]
        return b

    def copy(self) -> "BoardState":
        return BoardState(
            squares=self.squares.copy(),
            side_to_move=self.side_to_move,
            castling=self.castling,
            en_passant=self.en_passant,
            halfmove_clock=self.halfmove_clock,
            fullmove_number=self.fullmove_number,
            history_keys=self.history_keys.copy(),
        )

    def position_fen_prefix(self) -> str:
        rows = []
        for r in range(7, -1, -1):
            empty = 0
            row = []
            for f in range(8):
                p = self.squares[sq(f, r)]
                if p is None:
                    empty += 1
                else:
                    if empty:
                        row.append(str(empty))
                        empty = 0
                    row.append(p.fen_char())
            if empty:
                row.append(str(empty))
            rows.append("".join(row))
        return "/".join(rows)

    def repetition_key(self) -> str:
        c = self.castling if self.castling else "-"
        ep = sq_name(self.en_passant) if self.en_passant is not None else "-"
        return f"{self.position_fen_prefix()} {self.side_to_move} {c} {ep}"

    def to_fen(self) -> str:
        c = self.castling if self.castling else "-"
        ep = sq_name(self.en_passant) if self.en_passant is not None else "-"
        return f"{self.position_fen_prefix()} {self.side_to_move} {c} {ep} {self.halfmove_clock} {self.fullmove_number}"

    def king_square(self, color: str) -> Optional[int]:
        for idx, p in enumerate(self.squares):
            if p is not None and p.color == color and p.kind == "K":
                return idx
        return None

    def is_square_attacked(self, target_sq: int, by_color: str) -> bool:
        tf, tr = file_of(target_sq), rank_of(target_sq)

        # Pawns
        pawn_rank_delta = -1 if by_color == "w" else 1
        for df in (-1, 1):
            f, r = tf + df, tr + pawn_rank_delta
            if in_bounds(f, r):
                p = self.squares[sq(f, r)]
                if p is not None and p.color == by_color and p.kind == "P":
                    return True

        # Knights
        for df, dr in KNIGHT_DELTAS:
            f, r = tf + df, tr + dr
            if in_bounds(f, r):
                p = self.squares[sq(f, r)]
                if p is not None and p.color == by_color and p.kind == "N":
                    return True

        # Kings
        for df, dr in KING_DELTAS:
            f, r = tf + df, tr + dr
            if in_bounds(f, r):
                p = self.squares[sq(f, r)]
                if p is not None and p.color == by_color and p.kind == "K":
                    return True

        # Bishops / Queens
        for df, dr in BISHOP_DIRS:
            f, r = tf + df, tr + dr
            while in_bounds(f, r):
                p = self.squares[sq(f, r)]
                if p is not None:
                    if p.color == by_color and p.kind in ("B", "Q"):
                        return True
                    break
                f += df
                r += dr

        # Rooks / Queens
        for df, dr in ROOK_DIRS:
            f, r = tf + df, tr + dr
            while in_bounds(f, r):
                p = self.squares[sq(f, r)]
                if p is not None:
                    if p.color == by_color and p.kind in ("R", "Q"):
                        return True
                    break
                f += df
                r += dr

        return False

    def attackers_of(self, target_sq: int, by_color: str) -> List[Tuple[int, Piece]]:
        """Return all pieces of `by_color` attacking `target_sq` (pseudo-legal attacks)."""
        tf, tr = file_of(target_sq), rank_of(target_sq)
        res: List[Tuple[int, Piece]] = []

        pawn_rank_delta = -1 if by_color == "w" else 1
        for df in (-1, 1):
            f, r = tf + df, tr + pawn_rank_delta
            if in_bounds(f, r):
                s = sq(f, r)
                p = self.squares[s]
                if p is not None and p.color == by_color and p.kind == "P":
                    res.append((s, p))

        for df, dr in KNIGHT_DELTAS:
            f, r = tf + df, tr + dr
            if in_bounds(f, r):
                s = sq(f, r)
                p = self.squares[s]
                if p is not None and p.color == by_color and p.kind == "N":
                    res.append((s, p))

        for df, dr in KING_DELTAS:
            f, r = tf + df, tr + dr
            if in_bounds(f, r):
                s = sq(f, r)
                p = self.squares[s]
                if p is not None and p.color == by_color and p.kind == "K":
                    res.append((s, p))

        for df, dr in BISHOP_DIRS:
            f, r = tf + df, tr + dr
            while in_bounds(f, r):
                s = sq(f, r)
                p = self.squares[s]
                if p is not None:
                    if p.color == by_color and p.kind in ("B", "Q"):
                        res.append((s, p))
                    break
                f += df
                r += dr

        for df, dr in ROOK_DIRS:
            f, r = tf + df, tr + dr
            while in_bounds(f, r):
                s = sq(f, r)
                p = self.squares[s]
                if p is not None:
                    if p.color == by_color and p.kind in ("R", "Q"):
                        res.append((s, p))
                    break
                f += df
                r += dr

        return res

    def in_check(self, color: str) -> bool:
        ksq = self.king_square(color)
        if ksq is None:
            return False
        return self.is_square_attacked(ksq, opp_color(color))

    def generate_pseudo_legal_moves(self) -> List[Move]:
        moves: List[Move] = []
        us = self.side_to_move
        them = opp_color(us)

        for from_sq, p in enumerate(self.squares):
            if p is None or p.color != us:
                continue
            f, r = file_of(from_sq), rank_of(from_sq)

            if p.kind == "P":
                direction = 1 if us == "w" else -1
                start_rank = 1 if us == "w" else 6
                promo_rank = 7 if us == "w" else 0

                # Single push
                nr = r + direction
                if in_bounds(f, nr):
                    to_sq = sq(f, nr)
                    if self.squares[to_sq] is None:
                        if nr == promo_rank:
                            for pk in ("Q", "R", "B", "N"):
                                moves.append(Move(from_sq, to_sq, promotion=pk))
                        else:
                            moves.append(Move(from_sq, to_sq))
                            # Double push
                            if r == start_rank:
                                to_sq2 = sq(f, r + 2 * direction)
                                if self.squares[to_sq2] is None:
                                    moves.append(Move(from_sq, to_sq2))

                # Captures & en passant
                for df in (-1, 1):
                    nf, nr = f + df, r + direction
                    if not in_bounds(nf, nr):
                        continue
                    to_sq = sq(nf, nr)
                    target = self.squares[to_sq]
                    if target is not None and target.color == them:
                        if nr == promo_rank:
                            for pk in ("Q", "R", "B", "N"):
                                moves.append(Move(from_sq, to_sq, promotion=pk, captured=target))
                        else:
                            moves.append(Move(from_sq, to_sq, captured=target))
                    elif self.en_passant == to_sq:
                        ep_pawn_sq = sq(nf, r)
                        ep_pawn = self.squares[ep_pawn_sq]
                        if ep_pawn is not None and ep_pawn.color == them and ep_pawn.kind == "P":
                            moves.append(Move(from_sq, to_sq, captured=ep_pawn, is_en_passant=True))

            elif p.kind == "N":
                for df, dr in KNIGHT_DELTAS:
                    nf, nr = f + df, r + dr
                    if in_bounds(nf, nr):
                        to_sq = sq(nf, nr)
                        target = self.squares[to_sq]
                        if target is None or target.color == them:
                            moves.append(Move(from_sq, to_sq, captured=target))

            elif p.kind in ("B", "R", "Q"):
                dirs = BISHOP_DIRS if p.kind == "B" else (ROOK_DIRS if p.kind == "R" else BISHOP_DIRS + ROOK_DIRS)
                for df, dr in dirs:
                    nf, nr = f + df, r + dr
                    while in_bounds(nf, nr):
                        to_sq = sq(nf, nr)
                        target = self.squares[to_sq]
                        if target is None:
                            moves.append(Move(from_sq, to_sq))
                        else:
                            if target.color == them:
                                moves.append(Move(from_sq, to_sq, captured=target))
                            break
                        nf += df
                        nr += dr

            elif p.kind == "K":
                for df, dr in KING_DELTAS:
                    nf, nr = f + df, r + dr
                    if in_bounds(nf, nr):
                        to_sq = sq(nf, nr)
                        target = self.squares[to_sq]
                        if target is None or target.color == them:
                            moves.append(Move(from_sq, to_sq, captured=target))

                # Castling
                home_rank = 0 if us == "w" else 7
                if from_sq == sq(4, home_rank) and not self.in_check(us):
                    k_char = "K" if us == "w" else "k"
                    q_char = "Q" if us == "w" else "q"
                    if k_char in self.castling:
                        rook_sq = sq(7, home_rank)
                        rook = self.squares[rook_sq]
                        if (
                            rook is not None
                            and rook.color == us
                            and rook.kind == "R"
                            and self.squares[sq(5, home_rank)] is None
                            and self.squares[sq(6, home_rank)] is None
                            and not self.is_square_attacked(sq(5, home_rank), them)
                            and not self.is_square_attacked(sq(6, home_rank), them)
                        ):
                            moves.append(Move(from_sq, sq(6, home_rank), is_castling="K"))
                    if q_char in self.castling:
                        rook_sq = sq(0, home_rank)
                        rook = self.squares[rook_sq]
                        if (
                            rook is not None
                            and rook.color == us
                            and rook.kind == "R"
                            and self.squares[sq(3, home_rank)] is None
                            and self.squares[sq(2, home_rank)] is None
                            and self.squares[sq(1, home_rank)] is None
                            and not self.is_square_attacked(sq(3, home_rank), them)
                            and not self.is_square_attacked(sq(2, home_rank), them)
                        ):
                            moves.append(Move(from_sq, sq(2, home_rank), is_castling="Q"))

        return moves

    def apply_move(self, mv: Move) -> None:
        us = self.side_to_move
        them = opp_color(us)
        moving = self.squares[mv.from_sq]
        assert moving is not None

        # En passant capture removes the pawn on the adjacent file
        if mv.is_en_passant:
            cap_sq = sq(file_of(mv.to_sq), rank_of(mv.from_sq))
            self.squares[cap_sq] = None

        # Castling moves the rook
        if mv.is_castling == "K":
            hr = 0 if us == "w" else 7
            self.squares[sq(5, hr)] = self.squares[sq(7, hr)]
            self.squares[sq(7, hr)] = None
        elif mv.is_castling == "Q":
            hr = 0 if us == "w" else 7
            self.squares[sq(3, hr)] = self.squares[sq(0, hr)]
            self.squares[sq(0, hr)] = None

        self.squares[mv.from_sq] = None
        placed = Piece(us, mv.promotion) if mv.promotion else moving
        self.squares[mv.to_sq] = placed

        # Update en passant square
        if moving.kind == "P" and abs(rank_of(mv.to_sq) - rank_of(mv.from_sq)) == 2:
            mid_rank = (rank_of(mv.from_sq) + rank_of(mv.to_sq)) // 2
            self.en_passant = sq(file_of(mv.from_sq), mid_rank)
        else:
            self.en_passant = None

        # Update castling rights
        if self.castling:
            c = set(self.castling)
            if moving.kind == "K":
                c.discard("K" if us == "w" else "k")
                c.discard("Q" if us == "w" else "q")
            if mv.from_sq == sq(0, 0) or mv.to_sq == sq(0, 0):
                c.discard("Q")
            if mv.from_sq == sq(7, 0) or mv.to_sq == sq(7, 0):
                c.discard("K")
            if mv.from_sq == sq(0, 7) or mv.to_sq == sq(0, 7):
                c.discard("q")
            if mv.from_sq == sq(7, 7) or mv.to_sq == sq(7, 7):
                c.discard("k")
            self.castling = "".join(ch for ch in "KQkq" if ch in c)

        # Clocks
        if moving.kind == "P" or mv.captured is not None:
            self.halfmove_clock = 0
        else:
            self.halfmove_clock += 1

        if us == "b":
            self.fullmove_number += 1

        self.side_to_move = them
        self.history_keys.append(self.repetition_key())

    def generate_legal_moves(self) -> List[Move]:
        us = self.side_to_move
        legal: List[Move] = []
        for mv in self.generate_pseudo_legal_moves():
            clone = self.copy()
            clone.apply_move(mv)
            if not clone.in_check(us):
                legal.append(mv)
        return legal

    def is_insufficient_material(self) -> bool:
        pieces = [p for p in self.squares if p is not None and p.kind != "K"]
        if not pieces:
            return True
        if len(pieces) == 1 and pieces[0].kind in ("N", "B"):
            return True
        if len(pieces) == 2 and all(p.kind == "B" for p in pieces):
            # Two bishops on same color squares
            b_sqs = [i for i, p in enumerate(self.squares) if p is not None and p.kind == "B"]
            if len(b_sqs) == 2:
                c1 = (file_of(b_sqs[0]) + rank_of(b_sqs[0])) % 2
                c2 = (file_of(b_sqs[1]) + rank_of(b_sqs[1])) % 2
                if c1 == c2:
                    return True
        return False

    def game_status(self) -> str:
        """Return 'ongoing', 'checkmate_white', 'checkmate_black', 'stalemate',
        'draw_fifty_move', 'draw_repetition', or 'draw_insufficient'."""
        legal = self.generate_legal_moves()
        if not legal:
            if self.in_check(self.side_to_move):
                return "checkmate_white" if self.side_to_move == "w" else "checkmate_black"
            return "stalemate"
        if self.halfmove_clock >= 100:
            return "draw_fifty_move"
        current_key = self.repetition_key()
        if self.history_keys.count(current_key) >= 3:
            return "draw_repetition"
        if self.is_insufficient_material():
            return "draw_insufficient"
        return "ongoing"

    def material_balance_cp(self) -> int:
        """Material balance in centipawns from White's perspective."""
        total = 0
        for p in self.squares:
            if p is None or p.kind == "K":
                continue
            val = PIECE_VALUES[p.kind]
            total += val if p.color == "w" else -val
        return total


def parse_uci_move(board: BoardState, uci: str) -> Optional[Move]:
    uci = uci.strip().lower()
    for mv in board.generate_legal_moves():
        if mv.to_uci() == uci:
            return mv
    return None


def move_to_san(board: BoardState, mv: Move) -> str:
    """Convert a legal move `mv` on `board` into Standard Algebraic Notation (SAN)."""
    if mv.is_castling == "K":
        base = "O-O"
    elif mv.is_castling == "Q":
        base = "O-O-O"
    else:
        moving = board.squares[mv.from_sq]
        assert moving is not None
        dest = sq_name(mv.to_sq)
        is_cap = mv.captured is not None or mv.is_en_passant

        if moving.kind == "P":
            if is_cap:
                base = f"{FILES[file_of(mv.from_sq)]}x{dest}"
            else:
                base = dest
            if mv.promotion:
                base += f"={mv.promotion}"
        else:
            # Disambiguation among legal moves of same piece kind to same destination
            others = [
                m
                for m in board.generate_legal_moves()
                if m.from_sq != mv.from_sq
                and m.to_sq == mv.to_sq
                and board.squares[m.from_sq] is not None
                and board.squares[m.from_sq].kind == moving.kind  # type: ignore[union-attr]
            ]
            disambig = ""
            if others:
                same_file = any(file_of(m.from_sq) == file_of(mv.from_sq) for m in others)
                same_rank = any(rank_of(m.from_sq) == rank_of(mv.from_sq) for m in others)
                if not same_file:
                    disambig = FILES[file_of(mv.from_sq)]
                elif not same_rank:
                    disambig = RANKS[rank_of(mv.from_sq)]
                else:
                    disambig = sq_name(mv.from_sq)
            cap_str = "x" if is_cap else ""
            base = f"{moving.kind}{disambig}{cap_str}{dest}"

    after = board.copy()
    after.apply_move(mv)
    if after.in_check(after.side_to_move):
        if not after.generate_legal_moves():
            base += "#"
        else:
            base += "+"
    return base


def export_pgn(
    *,
    event: str,
    site: str,
    date_str: Optional[str],
    round_num: int | str,
    white: str,
    black: str,
    result: str,
    san_moves: List[str],
    initial_fen: Optional[str] = None,
    termination: Optional[str] = None,
    extra_tags: Optional[Dict[str, str]] = None,
) -> str:
    """Format a complete, standard-compliant PGN string."""
    if date_str is None:
        date_str = datetime.date.today().strftime("%Y.%m.%d")

    tags = [
        ("Event", event),
        ("Site", site),
        ("Date", date_str),
        ("Round", str(round_num)),
        ("White", white),
        ("Black", black),
        ("Result", result),
    ]
    if initial_fen and initial_fen != STARTPOS_FEN:
        tags.append(("SetUp", "1"))
        tags.append(("FEN", initial_fen))
    if termination:
        tags.append(("Termination", termination))
    if extra_tags:
        for k, v in extra_tags.items():
            tags.append((k, v))

    lines = [f'[{k} "{str(v).replace(chr(34), chr(39))}"]' for k, v in tags]
    lines.append("")

    # Build movetext
    start_move_num = 1
    black_to_move_first = False
    if initial_fen:
        parts = initial_fen.split()
        if len(parts) >= 2 and parts[1] == "b":
            black_to_move_first = True
        if len(parts) >= 6:
            try:
                start_move_num = int(parts[5])
            except ValueError:
                start_move_num = 1

    tokens: List[str] = []
    move_num = start_move_num
    is_white_ply = not black_to_move_first

    for i, san in enumerate(san_moves):
        if i == 0 and black_to_move_first:
            tokens.append(f"{move_num}...")
            tokens.append(san)
            move_num += 1
            is_white_ply = True
        elif is_white_ply:
            tokens.append(f"{move_num}.")
            tokens.append(san)
            is_white_ply = False
        else:
            tokens.append(san)
            move_num += 1
            is_white_ply = True

    tokens.append(result)

    # Wrap lines at 80 chars
    current_line = ""
    for tok in tokens:
        if not current_line:
            current_line = tok
        elif len(current_line) + 1 + len(tok) <= 80:
            current_line += " " + tok
        else:
            lines.append(current_line)
            current_line = tok
    if current_line:
        lines.append(current_line)

    lines.append("")
    return "\n".join(lines)
