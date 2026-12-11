"""Benchmark suite comparing Original Chess-GW Baseline vs Learned Knowledge Enabled."""

from __future__ import annotations

import datetime
import os
from typing import Any, Dict, List, Optional

from ..chess_rules import BoardState, parse_uci_move
from ..engine_client import ChessGWEngineClient
from ..learning.knowledge_adapter import KnowledgeAdapter
from ..orchestrator.runner import TrainingOrchestrator
from ..providers.base import StockfishProvider
from ..providers.mock import MockStockfishProvider
from ..storage.store import TrainingStorage, atomic_write_json


# Independent test positions (tactical & opening/middlegame) — not from training matches
BENCHMARK_POSITIONS = [
    {
        "id": "back_rank_mate",
        "fen": "6k1/5ppp/8/8/8/8/8/3R2K1 w - - 0 1",
        "expected_best": ["d1d8"],
        "category": "tactical",
    },
    {
        "id": "fork_knight_e5",
        "fen": "r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4",
        "expected_best": ["f3g5", "d2d3", "b1c3", "e1g1"],
        "category": "opening",
    },
    {
        "id": "pin_bishop_b5",
        "fen": "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3",
        "expected_best": ["f1b5", "f1c4", "d2d4"],
        "category": "opening",
    },
    {
        "id": "queen_promotion",
        "fen": "4k3/P7/8/8/8/8/8/4K3 w - - 0 1",
        "expected_best": ["a7a8q"],
        "category": "endgame",
    },
]


class BenchmarkRunner:
    """Runs reproducible A/B comparisons: Baseline Chess-GW vs Knowledge-Enabled."""

    def __init__(self, config: Dict[str, Any], storage: Optional[TrainingStorage] = None) -> None:
        self.config = config
        base_dir = config.get("storage", {}).get("base_dir", "training")
        self.storage = storage or TrainingStorage(base_dir=base_dir)

    def _eval_positions(self, knowledge_enabled: bool, depth: int = 3) -> Dict[str, Any]:
        eng_cfg = self.config.get("engine", {})
        adapter = KnowledgeAdapter(self.storage, self.config)
        adapter.set_enabled(knowledge_enabled)

        hits = 0
        details: List[Dict[str, Any]] = []
        with ChessGWEngineClient(
            eng_cfg.get("binary_path", "target/release/chessgw-engine.exe"),
            eng_cfg.get("fallback_binary_path", "target/release/chessgw-engine"),
        ) as engine:
            for item in BENCHMARK_POSITIONS:
                board = BoardState.from_fen(item["fen"])
                res, source = adapter.select_move(board, engine, depth=depth, movetime_ms=300)
                mv_uci = res.best_move_uci or ""
                legal = parse_uci_move(board, mv_uci) is not None
                matched = legal and mv_uci in item["expected_best"]
                if matched:
                    hits += 1
                details.append(
                    {
                        "id": item["id"],
                        "category": item["category"],
                        "selected_uci": mv_uci,
                        "source": source,
                        "legal": legal,
                        "matched_expected": matched,
                    }
                )

        total = len(BENCHMARK_POSITIONS)
        return {
            "tactical_and_opening_accuracy": round(hits / total, 3) if total else 0.0,
            "hits": hits,
            "total_positions": total,
            "details": details,
        }

    def _eval_matches(
        self,
        knowledge_enabled: bool,
        num_games: int = 2,
        provider: Optional[StockfishProvider] = None,
    ) -> Dict[str, Any]:
        cfg_copy = {k: (dict(v) if isinstance(v, dict) else v) for k, v in self.config.items()}
        cfg_copy.setdefault("knowledge_integration", {})["enabled"] = knowledge_enabled
        cfg_copy.setdefault("training", {})["use_stockfish_analysis"] = False

        opp = provider or MockStockfishProvider(opponent_strength_elo=1800)
        orch = TrainingOrchestrator(cfg_copy, storage=self.storage, provider=opp)
        eng_cfg = cfg_copy.get("engine", {})
        engine = ChessGWEngineClient(
            eng_cfg.get("binary_path", "target/release/chessgw-engine.exe"),
            eng_cfg.get("fallback_binary_path", "target/release/chessgw-engine"),
        )

        wins = 0
        losses = 0
        draws = 0
        by_color = {"w": {"wins": 0, "losses": 0, "draws": 0}, "b": {"wins": 0, "losses": 0, "draws": 0}}
        total_plies = 0

        try:
            engine.start()
            for idx in range(num_games):
                color = "w" if idx % 2 == 0 else "b"
                match = orch.play_single_match(
                    session_id="benchmark",
                    round_num=idx + 1,
                    workflow="vs_stockfish",
                    chessgw_color=color,
                    engine=engine,
                    provider=opp,
                    engine_depth=2,
                    engine_movetime_ms=150,
                    sf_depth=2,
                    sf_movetime_ms=150,
                    max_moves=40,
                )
                total_plies += len(match["moves"])
                res = match["result"]
                if (res == "1-0" and color == "w") or (res == "0-1" and color == "b"):
                    wins += 1
                    by_color[color]["wins"] += 1
                elif res == "1/2-1/2":
                    draws += 1
                    by_color[color]["draws"] += 1
                else:
                    losses += 1
                    by_color[color]["losses"] += 1
        finally:
            engine.close()

        return {
            "games": num_games,
            "wins": wins,
            "losses": losses,
            "draws": draws,
            "win_rate": round(wins / num_games, 3) if num_games else 0.0,
            "draw_rate": round(draws / num_games, 3) if num_games else 0.0,
            "loss_rate": round(losses / num_games, 3) if num_games else 0.0,
            "avg_plies": round(total_plies / num_games, 1) if num_games else 0.0,
            "by_color": by_color,
        }

    def run(self, games_per_config: int = 2, provider: Optional[StockfishProvider] = None) -> Dict[str, Any]:
        baseline_pos = self._eval_positions(knowledge_enabled=False)
        trained_pos = self._eval_positions(knowledge_enabled=True)
        baseline_matches = self._eval_matches(knowledge_enabled=False, num_games=games_per_config, provider=provider)
        trained_matches = self._eval_matches(knowledge_enabled=True, num_games=games_per_config, provider=provider)

        report = {
            "timestamp_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
            "baseline": {
                "positions": baseline_pos,
                "matches": baseline_matches,
            },
            "knowledge_enabled": {
                "positions": trained_pos,
                "matches": trained_matches,
            },
        }
        report_path = os.path.join(self.storage.reports_dir, "benchmark_report.json")
        atomic_write_json(report_path, report)
        return report
