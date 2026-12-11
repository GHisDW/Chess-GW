"""Deterministic tactical motif detector for chess positions and moves.

Detects all 14 required motifs without neural networks:
- absolute_pin, relative_pin
- fork, skewer
- discovered_attack, discovered_check, double_check
- deflection, decoy, removing_the_defender
- back_rank_tactic, hanging_piece, trapped_piece, tactical_sacrifice
"""

from __future__ import annotations

from dataclasses import asdict, dataclass, field
from typing import Any, Dict, List, Optional

from ..chess_rules import (
    BISHOP_DIRS,
    PIECE_VALUES,
    ROOK_DIRS,
    BoardState,
    Move,
    Piece,
    file_of,
    in_bounds,
    opp_color,
    rank_of,
    sq,
    sq_name,
)


@dataclass
class TacticalMotif:
    fen: str
    motif_type: str
    side: str
    attacking_pieces: List[str] = field(default_factory=list)
    defending_pieces: List[str] = field(default_factory=list)
    candidate_moves: List[str] = field(default_factory=list)
    executed: bool = False
    missed_opportunity: bool = False
    beneficial: bool = False
    eval_before_cp: Optional[int] = None
    eval_after_cp: Optional[int] = None

    def to_dict(self) -> Dict[str, Any]:
        return asdict(self)


def _piece_label(s: int, p: Piece) -> str:
    return f"{p.fen_char()}@{sq_name(s)}"


def _piece_value(p: Piece) -> int:
    return PIECE_VALUES.get(p.kind, 0)


def _is_beneficial(
    side: str,
    eval_before_cp: Optional[int],
    eval_after_cp: Optional[int],
    fallback_gain: int = 0,
) -> bool:
    """Verify whether a tactical motif actually benefits `side`."""
    if eval_before_cp is not None and eval_after_cp is not None:
        sign = 1 if side == "w" else -1
        delta = (eval_after_cp - eval_before_cp) * sign
        # Beneficial if it doesn't lose significant eval (>= -30cp) or gains eval
        return delta >= -30 or (eval_after_cp * sign) >= 150
    return fallback_gain >= 0


def _detect_pins_and_skewers(board: BoardState, attacker_color: str) -> List[TacticalMotif]:
    motifs: List[TacticalMotif] = []
    defender_color = opp_color(attacker_color)
    fen = board.to_fen()

    for s, p in enumerate(board.squares):
        if p is None or p.color != attacker_color or p.kind not in ("B", "R", "Q"):
            continue
        dirs = BISHOP_DIRS if p.kind == "B" else (ROOK_DIRS if p.kind == "R" else BISHOP_DIRS + ROOK_DIRS)
        f0, r0 = file_of(s), rank_of(s)
        for df, dr in dirs:
            f, r = f0 + df, r0 + dr
            ray_pieces: List[tuple[int, Piece]] = []
            while in_bounds(f, r):
                cur_sq = sq(f, r)
                cur_p = board.squares[cur_sq]
                if cur_p is not None:
                    ray_pieces.append((cur_sq, cur_p))
                    if len(ray_pieces) == 2:
                        break
                f += df
                r += dr

            if len(ray_pieces) == 2:
                sq1, p1 = ray_pieces[0]
                sq2, p2 = ray_pieces[1]
                if p1.color == defender_color and p2.color == defender_color:
                    if p2.kind == "K":
                        motifs.append(
                            TacticalMotif(
                                fen=fen,
                                motif_type="absolute_pin",
                                side=attacker_color,
                                attacking_pieces=[_piece_label(s, p)],
                                defending_pieces=[_piece_label(sq1, p1), _piece_label(sq2, p2)],
                                beneficial=True,
                            )
                        )
                    elif _piece_value(p2) > _piece_value(p1):
                        motifs.append(
                            TacticalMotif(
                                fen=fen,
                                motif_type="relative_pin",
                                side=attacker_color,
                                attacking_pieces=[_piece_label(s, p)],
                                defending_pieces=[_piece_label(sq1, p1), _piece_label(sq2, p2)],
                                beneficial=True,
                            )
                        )
                    elif _piece_value(p1) > _piece_value(p2) and _piece_value(p1) >= 500:
                        motifs.append(
                            TacticalMotif(
                                fen=fen,
                                motif_type="skewer",
                                side=attacker_color,
                                attacking_pieces=[_piece_label(s, p)],
                                defending_pieces=[_piece_label(sq1, p1), _piece_label(sq2, p2)],
                                beneficial=True,
                            )
                        )
    return motifs


def _detect_forks_and_hanging(board: BoardState, attacker_color: str) -> List[TacticalMotif]:
    motifs: List[TacticalMotif] = []
    defender_color = opp_color(attacker_color)
    fen = board.to_fen()

    # Hanging pieces of defender_color
    for s, p in enumerate(board.squares):
        if p is None or p.color != defender_color or p.kind in ("P", "K"):
            continue
        attackers = board.attackers_of(s, attacker_color)
        if not attackers:
            continue
        defenders = board.attackers_of(s, defender_color)
        min_atk_val = min(_piece_value(ap) for _, ap in attackers)
        if not defenders or min_atk_val < _piece_value(p):
            motifs.append(
                TacticalMotif(
                    fen=fen,
                    motif_type="hanging_piece",
                    side=attacker_color,
                    attacking_pieces=[_piece_label(asq, ap) for asq, ap in attackers],
                    defending_pieces=[_piece_label(s, p)],
                    beneficial=True,
                )
            )

    # Forks by attacker_color pieces
    for s, p in enumerate(board.squares):
        if p is None or p.color != attacker_color:
            continue
        forked_targets: List[tuple[int, Piece]] = []
        for ts, tp in enumerate(board.squares):
            if tp is None or tp.color != defender_color or tp.kind == "P":
                continue
            attackers = board.attackers_of(ts, attacker_color)
            if any(asq == s for asq, _ in attackers):
                defenders = board.attackers_of(ts, defender_color)
                if tp.kind == "K" or _piece_value(tp) > _piece_value(p) or not defenders:
                    forked_targets.append((ts, tp))
        if len(forked_targets) >= 2:
            # Verify the forking piece isn't trivially hanging for nothing
            if not board.attackers_of(s, defender_color) or board.attackers_of(s, attacker_color):
                motifs.append(
                    TacticalMotif(
                        fen=fen,
                        motif_type="fork",
                        side=attacker_color,
                        attacking_pieces=[_piece_label(s, p)],
                        defending_pieces=[_piece_label(ts, tp) for ts, tp in forked_targets],
                        beneficial=True,
                    )
                )

    return motifs


def _detect_trapped_pieces(board: BoardState, attacker_color: str) -> List[TacticalMotif]:
    motifs: List[TacticalMotif] = []
    defender_color = opp_color(attacker_color)
    fen = board.to_fen()

    # Check if defender's pieces (B, N, R, Q) under attack have zero safe destination squares
    temp = board.copy()
    temp.side_to_move = defender_color
    legal = temp.generate_legal_moves()

    for s, p in enumerate(board.squares):
        if p is None or p.color != defender_color or p.kind in ("P", "K"):
            continue
        attackers = board.attackers_of(s, attacker_color)
        if not attackers:
            continue
        piece_moves = [m for m in legal if m.from_sq == s]
        safe_escapes = 0
        for m in piece_moves:
            dest_attackers = temp.attackers_of(m.to_sq, attacker_color)
            if not dest_attackers:
                safe_escapes += 1
            elif m.captured and _piece_value(m.captured) >= _piece_value(p):
                safe_escapes += 1
        if len(piece_moves) == 0 or safe_escapes == 0:
            motifs.append(
                TacticalMotif(
                    fen=fen,
                    motif_type="trapped_piece",
                    side=attacker_color,
                    attacking_pieces=[_piece_label(asq, ap) for asq, ap in attackers],
                    defending_pieces=[_piece_label(s, p)],
                    beneficial=True,
                )
            )
    return motifs


def _detect_back_rank(board: BoardState, attacker_color: str) -> List[TacticalMotif]:
    motifs: List[TacticalMotif] = []
    defender_color = opp_color(attacker_color)
    ksq = board.king_square(defender_color)
    if ksq is None:
        return motifs
    back_rank = 0 if defender_color == "w" else 7
    if rank_of(ksq) != back_rank:
        return motifs

    # Check if king has no escape squares off the back rank (blocked by own pawns/pieces)
    kf = file_of(ksq)
    escape_rank = 1 if defender_color == "w" else 6
    blocked = True
    for df in (-1, 0, 1):
        nf = kf + df
        if in_bounds(nf, escape_rank):
            esc_sq = sq(nf, escape_rank)
            esc_p = board.squares[esc_sq]
            if esc_p is None and not board.is_square_attacked(esc_sq, attacker_color):
                blocked = False
                break
    if blocked and board.in_check(defender_color):
        attackers = board.attackers_of(ksq, attacker_color)
        motifs.append(
            TacticalMotif(
                fen=board.to_fen(),
                motif_type="back_rank_tactic",
                side=attacker_color,
                attacking_pieces=[_piece_label(asq, ap) for asq, ap in attackers],
                defending_pieces=[_piece_label(ksq, board.squares[ksq])],  # type: ignore[arg-type]
                beneficial=True,
            )
        )
    return motifs


def detect_position_motifs(board: BoardState, side: Optional[str] = None) -> List[TacticalMotif]:
    """Detect static/geometric tactical motifs present on `board` for `side`."""
    target_side = side or board.side_to_move
    motifs: List[TacticalMotif] = []
    motifs.extend(_detect_pins_and_skewers(board, target_side))
    motifs.extend(_detect_forks_and_hanging(board, target_side))
    motifs.extend(_detect_trapped_pieces(board, target_side))
    motifs.extend(_detect_back_rank(board, target_side))
    return motifs


def analyze_move_tactics(
    board_before: BoardState,
    played_move: Move,
    best_move_uci: Optional[str] = None,
    eval_before_cp: Optional[int] = None,
    eval_after_cp: Optional[int] = None,
) -> List[TacticalMotif]:
    """Analyze tactical motifs created/executed by `played_move` (and missed opportunities)."""
    side = board_before.side_to_move
    them = opp_color(side)
    fen_before = board_before.to_fen()
    moving_piece = board_before.squares[played_move.from_sq]
    if moving_piece is None:
        return []

    board_after = board_before.copy()
    board_after.apply_move(played_move)
    uci = played_move.to_uci()

    motifs: List[TacticalMotif] = []
    beneficial = _is_beneficial(side, eval_before_cp, eval_after_cp)

    # 1. Check-based motifs: double_check, discovered_check
    enemy_ksq = board_after.king_square(them)
    if enemy_ksq is not None and board_after.in_check(them):
        checkers = board_after.attackers_of(enemy_ksq, side)
        if len(checkers) >= 2:
            motifs.append(
                TacticalMotif(
                    fen=fen_before,
                    motif_type="double_check",
                    side=side,
                    attacking_pieces=[_piece_label(s, p) for s, p in checkers],
                    defending_pieces=[_piece_label(enemy_ksq, board_after.squares[enemy_ksq])],  # type: ignore[arg-type]
                    candidate_moves=[uci],
                    executed=True,
                    beneficial=beneficial,
                    eval_before_cp=eval_before_cp,
                    eval_after_cp=eval_after_cp,
                )
            )
        elif len(checkers) == 1 and checkers[0][0] != played_move.to_sq:
            motifs.append(
                TacticalMotif(
                    fen=fen_before,
                    motif_type="discovered_check",
                    side=side,
                    attacking_pieces=[_piece_label(checkers[0][0], checkers[0][1])],
                    defending_pieces=[_piece_label(enemy_ksq, board_after.squares[enemy_ksq])],  # type: ignore[arg-type]
                    candidate_moves=[uci],
                    executed=True,
                    beneficial=beneficial,
                    eval_before_cp=eval_before_cp,
                    eval_after_cp=eval_after_cp,
                )
            )

    # 2. Discovered attack (non-king high-value target newly attacked by a slider behind from_sq)
    for ts, tp in enumerate(board_after.squares):
        if tp is None or tp.color != them or tp.kind in ("P", "K"):
            continue
        after_atks = board_after.attackers_of(ts, side)
        before_atks = board_before.attackers_of(ts, side)
        before_sqs = {s for s, _ in before_atks}
        for asq, ap in after_atks:
            if asq != played_move.to_sq and asq not in before_sqs and ap.kind in ("B", "R", "Q"):
                motifs.append(
                    TacticalMotif(
                        fen=fen_before,
                        motif_type="discovered_attack",
                        side=side,
                        attacking_pieces=[_piece_label(asq, ap)],
                        defending_pieces=[_piece_label(ts, tp)],
                        candidate_moves=[uci],
                        executed=True,
                        beneficial=beneficial,
                        eval_before_cp=eval_before_cp,
                        eval_after_cp=eval_after_cp,
                    )
                )

    # 3. Removing the defender (capturing a piece that defended another valuable enemy piece)
    if played_move.captured is not None and not played_move.is_en_passant:
        cap_sq = played_move.to_sq
        for ts, tp in enumerate(board_before.squares):
            if ts == cap_sq or tp is None or tp.color != them or tp.kind in ("P", "K"):
                continue
            was_defended_by_cap = any(ds == cap_sq for ds, _ in board_before.attackers_of(ts, them))
            if was_defended_by_cap and board_after.attackers_of(ts, side):
                motifs.append(
                    TacticalMotif(
                        fen=fen_before,
                        motif_type="removing_the_defender",
                        side=side,
                        attacking_pieces=[_piece_label(played_move.to_sq, moving_piece)],
                        defending_pieces=[_piece_label(ts, tp)],
                        candidate_moves=[uci],
                        executed=True,
                        beneficial=beneficial,
                        eval_before_cp=eval_before_cp,
                        eval_after_cp=eval_after_cp,
                    )
                )

    # 4. Deflection / Decoy (move forces or lures a high-value defender/king onto a worse square)
    if played_move.captured is None and board_after.in_check(them):
        # Check on an undefended or sacrifice square that forces king movement
        if board_after.attackers_of(played_move.to_sq, them) and _piece_value(moving_piece) >= 300:
            motifs.append(
                TacticalMotif(
                    fen=fen_before,
                    motif_type="decoy",
                    side=side,
                    attacking_pieces=[_piece_label(played_move.to_sq, moving_piece)],
                    defending_pieces=[_piece_label(enemy_ksq, board_after.squares[enemy_ksq])] if enemy_ksq is not None else [],  # type: ignore[arg-type]
                    candidate_moves=[uci],
                    executed=True,
                    beneficial=beneficial,
                    eval_before_cp=eval_before_cp,
                    eval_after_cp=eval_after_cp,
                )
            )
    elif played_move.captured is None:
        # Attacking an overloaded enemy piece that was defending a higher-value piece
        for ts, tp in enumerate(board_after.squares):
            if tp is None or tp.color != them or tp.kind in ("P", "K"):
                continue
            if any(asq == played_move.to_sq for asq, _ in board_after.attackers_of(ts, side)):
                # Check if tp was defending another enemy piece
                defended_by_tp = [
                    _piece_label(osq, op)
                    for osq, op in enumerate(board_after.squares)
                    if osq != ts
                    and op is not None
                    and op.color == them
                    and op.kind != "P"
                    and any(ds == ts for ds, _ in board_after.attackers_of(osq, them))
                ]
                if defended_by_tp:
                    motifs.append(
                        TacticalMotif(
                            fen=fen_before,
                            motif_type="deflection",
                            side=side,
                            attacking_pieces=[_piece_label(played_move.to_sq, moving_piece)],
                            defending_pieces=[_piece_label(ts, tp)] + defended_by_tp,
                            candidate_moves=[uci],
                            executed=True,
                            beneficial=beneficial,
                            eval_before_cp=eval_before_cp,
                            eval_after_cp=eval_after_cp,
                        )
                    )
                    break

    # 5. Tactical sacrifice (moving piece onto square attacked by lower value / undefended, yet beneficial)
    cap_val = _piece_value(played_move.captured) if played_move.captured else 0
    if _piece_value(moving_piece) - cap_val >= 200:
        atks_on_dest = board_after.attackers_of(played_move.to_sq, them)
        defs_on_dest = board_after.attackers_of(played_move.to_sq, side)
        if atks_on_dest and (not defs_on_dest or min(_piece_value(p) for _, p in atks_on_dest) < _piece_value(moving_piece)):
            if beneficial:
                motifs.append(
                    TacticalMotif(
                        fen=fen_before,
                        motif_type="tactical_sacrifice",
                        side=side,
                        attacking_pieces=[_piece_label(played_move.to_sq, moving_piece)],
                        defending_pieces=[_piece_label(s, p) for s, p in atks_on_dest],
                        candidate_moves=[uci],
                        executed=True,
                        beneficial=True,
                        eval_before_cp=eval_before_cp,
                        eval_after_cp=eval_after_cp,
                    )
                )

    # 6. Post-move board motifs (pins, skewers, forks, hanging, trapped, back-rank)
    for m in detect_position_motifs(board_after, side):
        m.fen = fen_before
        m.candidate_moves = [uci]
        m.executed = True
        m.beneficial = beneficial
        m.eval_before_cp = eval_before_cp
        m.eval_after_cp = eval_after_cp
        motifs.append(m)

    # 7. Missed opportunity check if Stockfish suggested a different best move
    if best_move_uci and best_move_uci != uci and eval_before_cp is not None and eval_after_cp is not None:
        sign = 1 if side == "w" else -1
        cp_loss = (eval_before_cp - eval_after_cp) * sign
        if cp_loss >= 100:
            # Check what motifs the best move would have created
            for lm in board_before.generate_legal_moves():
                if lm.to_uci() == best_move_uci:
                    best_after = board_before.copy()
                    best_after.apply_move(lm)
                    for m in detect_position_motifs(best_after, side):
                        m.fen = fen_before
                        m.candidate_moves = [best_move_uci]
                        m.executed = False
                        m.missed_opportunity = True
                        m.beneficial = True
                        m.eval_before_cp = eval_before_cp
                        m.eval_after_cp = eval_after_cp
                        motifs.append(m)
                    break

    return motifs
