"""Non-neural persistent knowledge and learning adapter.

Updates persistent JSON knowledge bases from analyzed matches and provides
opt-in move selection guidance without modifying the core Rust engine.
"""

from __future__ import annotations

import os
from typing import Any, Dict, List, Optional, Tuple

from ..chess_rules import BoardState, parse_uci_move
from ..engine_client import ChessGWEngineClient, EngineMoveResult
from ..storage.store import TrainingStorage, atomic_write_json, safe_load_json


def _position_key(fen: str) -> str:
    """Normalized FEN key (board, side, castling, ep) ignoring halfmove/fullmove."""
    parts = fen.strip().split()
    return " ".join(parts[:4]) if len(parts) >= 4 else fen.strip()


class KnowledgeAdapter:
    """Manages persistent chess knowledge and opt-in move guidance."""

    def __init__(self, storage: TrainingStorage, config: Dict[str, Any]) -> None:
        self.storage = storage
        self.config = config
        ki = config.get("knowledge_integration", {})
        self.enabled: bool = bool(ki.get("enabled", True))
        self.min_sample_count: int = int(ki.get("min_sample_count", 2))
        self.max_allowed_cp_loss: float = float(ki.get("max_allowed_centipawn_loss", 35))
        self.min_confidence: float = float(ki.get("min_confidence_score", 0.6))
        self.min_opponent_elo: int = int(ki.get("min_opponent_elo", 1500))

        kdir = storage.knowledge_dir
        self.openings_path = os.path.join(kdir, "openings.json")
        self.tactics_path = os.path.join(kdir, "tactical-patterns.json")
        self.evals_path = os.path.join(kdir, "position-evaluations.json")
        self.learned_moves_path = os.path.join(kdir, "learned-moves.json")

        self.openings: Dict[str, Any] = safe_load_json(
            self.openings_path, {"schema_version": 1, "positions": {}}, storage.archive_dir
        )
        self.tactics: Dict[str, Any] = safe_load_json(
            self.tactics_path, {"schema_version": 1, "motifs": []}, storage.archive_dir
        )
        self.evals: Dict[str, Any] = safe_load_json(
            self.evals_path, {"schema_version": 1, "positions": {}}, storage.archive_dir
        )
        self.learned_moves: Dict[str, Any] = safe_load_json(
            self.learned_moves_path, {"schema_version": 1, "positions": {}}, storage.archive_dir
        )

    def save_all(self) -> None:
        atomic_write_json(self.openings_path, self.openings)
        atomic_write_json(self.tactics_path, self.tactics)
        atomic_write_json(self.evals_path, self.evals)
        atomic_write_json(self.learned_moves_path, self.learned_moves)

    def set_enabled(self, enabled: bool) -> None:
        self.enabled = enabled

    def select_move(
        self,
        board: BoardState,
        engine: ChessGWEngineClient,
        depth: int,
        movetime_ms: Optional[int],
    ) -> Tuple[EngineMoveResult, str]:
        """Select a move for Chess-GW, optionally using verified learned knowledge.

        Returns (EngineMoveResult, selection_source).
        """
        fen = board.to_fen()
        if not self.enabled:
            res = engine.get_best_move(fen, depth=depth, movetime_ms=movetime_ms)
            return res, "baseline_engine"

        pos_key = _position_key(fen)
        pos_entry = self.learned_moves.get("positions", {}).get(pos_key)
        if pos_entry and isinstance(pos_entry, dict):
            best_candidate = self._pick_verified_move(board, pos_entry)
            if best_candidate is not None:
                return (
                    EngineMoveResult(
                        best_move_uci=best_candidate["uci"],
                        eval_cp_stm=best_candidate.get("last_eval_cp_stm"),
                        depth_reached=depth,
                    ),
                    "learned_knowledge",
                )

        # Fallback to opening knowledge if in early plies (fullmove <= 8)
        if board.fullmove_number <= 8:
            op_entry = self.openings.get("positions", {}).get(pos_key)
            if op_entry and isinstance(op_entry, dict):
                best_op = self._pick_verified_move(board, op_entry)
                if best_op is not None:
                    return (
                        EngineMoveResult(
                            best_move_uci=best_op["uci"],
                            eval_cp_stm=best_op.get("last_eval_cp_stm"),
                            depth_reached=depth,
                        ),
                        "opening_knowledge",
                    )

        res = engine.get_best_move(fen, depth=depth, movetime_ms=movetime_ms)
        return res, "baseline_engine"

    def _pick_verified_move(self, board: BoardState, moves_map: Dict[str, Any]) -> Optional[Dict[str, Any]]:
        best: Optional[Dict[str, Any]] = None
        best_score = -1.0
        for uci, stats in moves_map.items():
            if not isinstance(stats, dict):
                continue
            count = int(stats.get("count", 0))
            avg_cp_loss = float(stats.get("avg_cp_loss", 999.0))
            confidence = float(stats.get("confidence", 0.0))
            max_opp_elo = int(stats.get("max_opponent_elo", 0))
            if (
                count >= self.min_sample_count
                and avg_cp_loss <= self.max_allowed_cp_loss
                and confidence >= self.min_confidence
                and max_opp_elo >= self.min_opponent_elo
            ):
                if parse_uci_move(board, uci) is None:
                    continue
                score = confidence * 100.0 - avg_cp_loss
                if score > best_score:
                    best_score = score
                    best = dict(stats)
                    best["uci"] = uci
        return best

    def record_match_experience(self, match_record: Dict[str, Any]) -> Dict[str, Any]:
        """Analyze a completed match and update persistent knowledge without neural nets.

        Distinguishes objectively strong moves from lucky wins and weak-opponent wins.
        Returns a summary dict of mistakes & learning updates.
        """
        result = match_record["result"]
        opponent_elo = int(match_record.get("opponent_elo", 1500))
        moves: List[Dict[str, Any]] = match_record.get("moves", [])

        blunders = 0
        mistakes = 0
        inaccuracies = 0
        cp_losses: List[float] = []
        tactical_hits = 0
        tactical_misses = 0

        for mv in moves:
            side = mv["side_to_move"]
            is_chessgw = (
                match_record["chessgw_color"] == "both"
                or match_record["chessgw_color"] == side
            )
            fen_before = mv["fen_before"]
            pos_key = _position_key(fen_before)
            uci = mv["uci"]

            # Store Stockfish position evaluation if available
            sf_before = mv.get("stockfish_eval_before_cp")
            sf_after = mv.get("stockfish_eval_after_cp")
            sf_best = mv.get("stockfish_best_uci")

            if sf_before is not None:
                self.evals.setdefault("positions", {})[pos_key] = {
                    "eval_cp_white": sf_before,
                    "best_uci": sf_best,
                    "source": mv.get("eval_source", "stockfish"),
                }

            # Record tactical motifs
            for motif in mv.get("tactical_motifs", []):
                if motif.get("executed") and motif.get("beneficial"):
                    tactical_hits += 1
                elif motif.get("missed_opportunity"):
                    tactical_misses += 1
                self.tactics.setdefault("motifs", []).append(motif)

            # Cap stored tactical motif history to last 5000 entries to keep JSON bounded
            if len(self.tactics["motifs"]) > 5000:
                self.tactics["motifs"] = self.tactics["motifs"][-5000:]

            if not is_chessgw:
                continue

            # Compute centipawn loss from side-to-move's perspective
            cp_loss: Optional[float] = None
            if sf_before is not None and sf_after is not None:
                sign = 1 if side == "w" else -1
                cp_loss = max(0.0, float((sf_before - sf_after) * sign))
                cp_losses.append(cp_loss)

                if cp_loss >= 200:
                    blunders += 1
                    self.storage.append_mistake(
                        {
                            "match_id": match_record["match_id"],
                            "fen": fen_before,
                            "side_to_move": side,
                            "played_uci": uci,
                            "best_uci": sf_best or uci,
                            "centipawn_loss": cp_loss,
                            "severity": "blunder",
                        }
                    )
                elif cp_loss >= 100:
                    mistakes += 1
                    self.storage.append_mistake(
                        {
                            "match_id": match_record["match_id"],
                            "fen": fen_before,
                            "side_to_move": side,
                            "played_uci": uci,
                            "best_uci": sf_best or uci,
                            "centipawn_loss": cp_loss,
                            "severity": "mistake",
                        }
                    )
                elif cp_loss >= 50:
                    inaccuracies += 1

            # Determine game outcome score for `side`
            if result == "1/2-1/2":
                outcome = 0.5
            elif (result == "1-0" and side == "w") or (result == "0-1" and side == "b"):
                outcome = 1.0
            else:
                outcome = 0.0

            # Objective move quality: never reward a high-cp-loss move even if game was won
            effective_cp_loss = cp_loss if cp_loss is not None else 50.0
            is_lucky_win = outcome == 1.0 and effective_cp_loss >= 100.0
            opp_weight = max(0.25, min(1.5, opponent_elo / 2000.0))

            # If Stockfish gave a better move when Chess-GW erred, record Stockfish's move as a strong candidate
            target_uci = uci
            recorded_cp_loss = effective_cp_loss
            if sf_best and effective_cp_loss >= 50.0:
                target_uci = sf_best
                recorded_cp_loss = 0.0
                move_quality = 0.9 * opp_weight
            elif is_lucky_win:
                # Penalize lucky win so it is not reinforced
                move_quality = 0.2
            else:
                quality_from_cp = max(0.0, 1.0 - (effective_cp_loss / 150.0))
                move_quality = (0.7 * quality_from_cp + 0.3 * outcome) * min(1.0, opp_weight)

            # Update learned_moves
            self._update_move_stat(
                self.learned_moves.setdefault("positions", {}),
                pos_key,
                target_uci,
                recorded_cp_loss,
                move_quality,
                opponent_elo,
                mv.get("engine_eval_cp_stm"),
            )

            # Update openings if early game (move_number <= 8)
            if int(mv.get("move_number", 99)) <= 8:
                self._update_move_stat(
                    self.openings.setdefault("positions", {}),
                    pos_key,
                    target_uci,
                    recorded_cp_loss,
                    move_quality,
                    opponent_elo,
                    mv.get("engine_eval_cp_stm"),
                )

        self.save_all()
        return {
            "blunders": blunders,
            "mistakes": mistakes,
            "inaccuracies": inaccuracies,
            "avg_cp_loss": round(sum(cp_losses) / len(cp_losses), 2) if cp_losses else None,
            "tactical_hits": tactical_hits,
            "tactical_misses": tactical_misses,
        }

    @staticmethod
    def _update_move_stat(
        positions_map: Dict[str, Any],
        pos_key: str,
        uci: str,
        cp_loss: float,
        move_quality: float,
        opponent_elo: int,
        eval_cp_stm: Optional[int],
    ) -> None:
        pos_moves = positions_map.setdefault(pos_key, {})
        entry = pos_moves.get(
            uci,
            {
                "count": 0,
                "avg_cp_loss": 0.0,
                "confidence": 0.0,
                "max_opponent_elo": 0,
                "last_eval_cp_stm": None,
            },
        )
        n = int(entry["count"])
        new_n = n + 1
        entry["avg_cp_loss"] = round(((float(entry["avg_cp_loss"]) * n) + cp_loss) / new_n, 2)
        entry["confidence"] = round(((float(entry["confidence"]) * n) + move_quality) / new_n, 3)
        entry["count"] = new_n
        entry["max_opponent_elo"] = max(int(entry["max_opponent_elo"]), opponent_elo)
        if eval_cp_stm is not None:
            entry["last_eval_cp_stm"] = eval_cp_stm
        pos_moves[uci] = entry
