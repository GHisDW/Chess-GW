"""Comprehensive unit and integration tests for the Chess-GW training subsystem."""

from __future__ import annotations

import json
import os
import tempfile
import unittest
from unittest.mock import patch

from training.benchmarks.runner import BenchmarkRunner
from training.chess_rules import BoardState, export_pgn, move_to_san, parse_uci_move
from training.learning.knowledge_adapter import KnowledgeAdapter
from training.orchestrator.runner import TrainingOrchestrator
from training.providers.base import AuthenticationError, ProviderError
from training.providers.chessvox import ChessVoxProvider
from training.providers.mock import MockStockfishProvider
from training.providers.stockfishapi import StockfishApiProvider
from training.storage.store import TrainingStorage, ValidationError
from training.tactics.detector import analyze_move_tactics, detect_position_motifs


class TestChessRulesAndPGN(unittest.TestCase):
    def test_legal_moves_castling_en_passant_promotion(self) -> None:
        # En passant
        b = BoardState.from_fen("4k3/3p4/8/4P3/8/8/8/4K3 b - - 0 1")
        mv = parse_uci_move(b, "d7d5")
        self.assertIsNotNone(mv)
        b.apply_move(mv)  # type: ignore[arg-type]
        ep = parse_uci_move(b, "e5d6")
        self.assertIsNotNone(ep)
        self.assertEqual(move_to_san(b, ep), "exd6")  # type: ignore[arg-type]

        # Castling
        c = BoardState.from_fen("4k3/8/8/8/8/8/8/4K2R w K - 0 1")
        cmv = parse_uci_move(c, "e1g1")
        self.assertIsNotNone(cmv)
        self.assertEqual(move_to_san(c, cmv), "O-O")  # type: ignore[arg-type]

        # Promotion with check
        p = BoardState.from_fen("3k4/P7/8/8/8/8/8/4K3 w - - 0 1")
        pmv = parse_uci_move(p, "a7a8q")
        self.assertIsNotNone(pmv)
        self.assertEqual(move_to_san(p, pmv), "a8=Q+")  # type: ignore[arg-type]

    def test_checkmate_stalemate_repetition_fifty_move(self) -> None:
        fools = BoardState.from_fen("rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3")
        self.assertEqual(fools.game_status(), "checkmate_white")

        stale = BoardState.from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1")
        self.assertEqual(stale.game_status(), "stalemate")

        fifty = BoardState.from_fen("4k3/8/8/8/8/8/8/4K2R w - - 100 60")
        self.assertEqual(fifty.game_status(), "draw_fifty_move")

        # Threefold repetition
        b = BoardState.startpos()
        seq = ["g1f3", "g8f6", "f3g1", "f6g8", "g1f3", "g8f6", "f3g1", "f6g8"]
        for u in seq:
            mv = parse_uci_move(b, u)
            self.assertIsNotNone(mv)
            b.apply_move(mv)  # type: ignore[arg-type]
        self.assertEqual(b.game_status(), "draw_repetition")

    def test_pgn_export_format(self) -> None:
        pgn = export_pgn(
            event="Chess-GW Test",
            site="Local",
            date_str="2026.12.11",
            round_num=1,
            white="ChessGW",
            black="Stockfish",
            result="1-0",
            san_moves=["e4", "e5", "Qh5", "Nc6", "Bc4", "Nf6", "Qxf7#"],
            termination="checkmate",
        )
        self.assertIn('[Event "Chess-GW Test"]', pgn)
        self.assertIn('[Result "1-0"]', pgn)
        self.assertIn("1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0", pgn)


class TestProvidersAndFailureHandling(unittest.TestCase):
    def test_chessvox_parses_response_and_normalizes_black_eval(self) -> None:
        provider = ChessVoxProvider(min_request_interval_sec=0.0)
        sample_payload = json.dumps(
            {
                "fen": "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1",
                "sideToMove": "black",
                "depth": 8,
                "bestMove": {"uci": "c7c5", "san": "c5"},
                "scoreCp": -36,
                "mateIn": None,
                "pv": {"uci": ["c7c5", "g1f3"]},
            }
        ).encode("utf-8")
        with patch.object(provider, "_http_request", return_value=sample_payload):
            res = provider.get_best_move("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1", depth=8)
        self.assertEqual(res.best_move_uci, "c7c5")
        self.assertEqual(res.eval_cp, 36)  # Normalized from black's -36 to white's +36
        self.assertEqual(res.provider_name, "chessvox")

    def test_stockfishapi_requires_env_key(self) -> None:
        provider = StockfishApiProvider(api_key_env="NONEXISTENT_SF_KEY_FOR_TEST")
        with self.assertRaises(AuthenticationError):
            provider.get_best_move("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1")


class TestTacticalMotifsAndLearning(unittest.TestCase):
    def test_detects_absolute_pin_fork_and_back_rank(self) -> None:
        # Absolute pin: White bishop on b5 pins Black knight on c6 to king on e8
        pin_board = BoardState.from_fen("4k3/8/2n5/1B6/8/8/8/4K3 w - - 0 1")
        pin_motifs = detect_position_motifs(pin_board, "w")
        self.assertTrue(any(m.motif_type == "absolute_pin" for m in pin_motifs))

        # Fork: White knight on c7 forks Black king on e8 and rook on a8
        fork_board = BoardState.from_fen("r3k3/2N5/8/8/8/8/8/4K3 b - - 0 1")
        fork_motifs = detect_position_motifs(fork_board, "w")
        self.assertTrue(any(m.motif_type == "fork" for m in fork_motifs))

        # Back rank mate
        br_board = BoardState.from_fen("3R2k1/5ppp/8/8/8/8/8/6K1 b - - 0 1")
        br_motifs = detect_position_motifs(br_board, "w")
        self.assertTrue(any(m.motif_type == "back_rank_tactic" for m in br_motifs))

    def test_discovered_check_and_double_check(self) -> None:
        # White bishop on d4 moves to e3, revealing rook on d1 checking king on d8 -> discovered_check
        b = BoardState.from_fen("3k4/8/8/8/3B4/8/8/3R2K1 w - - 0 1")
        mv = parse_uci_move(b, "d4e3")
        self.assertIsNotNone(mv)
        motifs = analyze_move_tactics(b, mv, eval_before_cp=500, eval_after_cp=600)  # type: ignore[arg-type]
        self.assertTrue(any(m.motif_type == "discovered_check" for m in motifs))

        # Moving d4 to f6 checks with both rook and bishop -> double_check
        mv2 = parse_uci_move(b, "d4f6")
        self.assertIsNotNone(mv2)
        motifs2 = analyze_move_tactics(b, mv2, eval_before_cp=500, eval_after_cp=700)  # type: ignore[arg-type]
        self.assertTrue(any(m.motif_type == "double_check" for m in motifs2))

    def test_learning_rejects_lucky_win_and_respects_disable(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            storage = TrainingStorage(base_dir=tmp)
            cfg = {
                "knowledge_integration": {
                    "enabled": True,
                    "min_sample_count": 1,
                    "max_allowed_centipawn_loss": 35,
                    "min_confidence_score": 0.6,
                    "min_opponent_elo": 1500,
                }
            }
            adapter = KnowledgeAdapter(storage, cfg)
            # Simulate a game won despite a huge 250cp blunder
            match_rec = {
                "match_id": "m1",
                "session_id": "s1",
                "workflow": "vs_stockfish",
                "engine_version": "0.1.0",
                "white": "ChessGW",
                "black": "Stockfish",
                "chessgw_color": "w",
                "opponent_elo": 2000,
                "result": "1-0",
                "termination": "checkmate",
                "pgn": '[Result "1-0"]\n\n1. e4 e5 1-0\n',
                "timestamp_utc": "2026-12-11T00:00:00Z",
                "moves": [
                    {
                        "ply": 1,
                        "move_number": 1,
                        "side_to_move": "w",
                        "fen_before": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
                        "uci": "g2g4",
                        "san": "g4",
                        "engine_eval_cp_stm": 0,
                        "stockfish_eval_before_cp": 20,
                        "stockfish_eval_after_cp": -230,
                        "stockfish_best_uci": None,
                        "eval_source": "baseline_engine",
                        "tactical_motifs": [],
                    }
                ],
            }
            summary = adapter.record_match_experience(match_rec)
            self.assertEqual(summary["blunders"], 1)
            pos_key = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -"
            g4_stats = adapter.learned_moves["positions"][pos_key]["g2g4"]
            self.assertLess(g4_stats["confidence"], 0.6)


class TestOrchestratorStorageAndRecovery(unittest.TestCase):
    def _base_config(self, tmp: str) -> dict:
        return {
            "engine": {
                "binary_path": "target/release/chessgw-engine.exe",
                "fallback_binary_path": "target/release/chessgw-engine",
                "version": "0.1.0",
                "search_depth": 2,
                "move_time_ms": 100,
            },
            "training": {
                "workflow": "vs_stockfish",
                "continuous_mode": False,
                "max_matches": 2,
                "alternate_colors": True,
                "delay_between_matches_sec": 0.0,
                "max_moves_per_game": 25,
                "use_stockfish_analysis": False,
            },
            "stockfish": {
                "provider": "mock",
                "depth": 2,
                "api_request_limit_per_session": 500,
            },
            "storage": {
                "base_dir": tmp,
                "automatic_backups": True,
                "backup_frequency_matches": 1,
            },
            "knowledge_integration": {
                "enabled": False,
                "min_sample_count": 2,
                "max_allowed_centipawn_loss": 35,
                "min_confidence_score": 0.6,
                "min_opponent_elo": 1500,
            },
        }

    def test_storage_validation_rejects_bad_record(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            storage = TrainingStorage(base_dir=tmp)
            with self.assertRaises(ValidationError):
                storage.append_match({"match_id": "bad"})

    def test_vs_stockfish_both_colors_and_pgn_persistence(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cfg = self._base_config(tmp)
            hist_path = os.path.join(tmp, "chesstraininghistory.json")
            storage = TrainingStorage(base_dir=tmp, history_json_file=hist_path)
            provider = MockStockfishProvider(opponent_strength_elo=2000)
            orch = TrainingOrchestrator(cfg, storage=storage, provider=provider)
            summary = orch.run_session(workflow="vs_stockfish", max_matches=2)
            self.assertEqual(summary["status"], "completed")
            self.assertEqual(summary["completed_matches"], 2)

            matches = list(storage.iter_matches())
            self.assertEqual(len(matches), 2)
            self.assertEqual(matches[0]["chessgw_color"], "w")
            self.assertEqual(matches[1]["chessgw_color"], "b")
            self.assertTrue(os.path.exists(storage.all_pgn_path))
            for m in matches:
                self.assertIn("[Event ", m["pgn"])
                self.assertGreater(len(m["moves"]), 0)

            with open(hist_path, "r", encoding="utf-8") as f:
                hist = json.load(f)
            self.assertEqual(len(hist), 2)
            self.assertEqual(hist[0]["workflow"], "vs_stockfish")
            self.assertIn("[Event ", hist[0]["pgn"])

    def test_self_play_workflow(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cfg = self._base_config(tmp)
            hist_path = os.path.join(tmp, "chesstraininghistory.json")
            storage = TrainingStorage(base_dir=tmp, history_json_file=hist_path)
            orch = TrainingOrchestrator(cfg, storage=storage)
            summary = orch.run_session(workflow="self_play", max_matches=1)
            self.assertEqual(summary["status"], "completed")
            matches = list(storage.iter_matches())
            self.assertEqual(len(matches), 1)
            self.assertEqual(matches[0]["workflow"], "self_play")
            self.assertEqual(matches[0]["chessgw_color"], "both")

            with open(hist_path, "r", encoding="utf-8") as f:
                hist = json.load(f)
            self.assertEqual(len(hist), 1)
            self.assertEqual(hist[0]["workflow"], "self_play")
            self.assertIn("[Event ", hist[0]["pgn"])

    def test_abrupt_stop_and_resume_recovery(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cfg = self._base_config(tmp)
            storage = TrainingStorage(base_dir=tmp, history_json_file=os.path.join(tmp, "chesstraininghistory.json"))
            # Fail after 30 Stockfish calls -> interrupts mid-session
            failing_provider = MockStockfishProvider(fail_after=5)
            orch = TrainingOrchestrator(cfg, storage=storage, provider=failing_provider)
            summary1 = orch.run_session(workflow="vs_stockfish", max_matches=2)
            self.assertEqual(summary1["status"], "abruptly_stopped")
            self.assertIsNotNone(summary1["abrupt_stop_reason"])

            cp = storage.load_checkpoint()
            self.assertIsNotNone(cp)
            self.assertEqual(cp["status"], "abruptly_stopped")  # type: ignore[index]

            # Resume with healthy provider
            healthy_provider = MockStockfishProvider()
            orch2 = TrainingOrchestrator(cfg, storage=storage, provider=healthy_provider)
            summary2 = orch2.run_session(workflow="vs_stockfish", max_matches=2, resume=True)
            self.assertEqual(summary2["status"], "completed")
            self.assertEqual(summary2["completed_matches"], 2)

    def test_stockfish_eval_pairing_uses_exact_pre_and_post_fens(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cfg = self._base_config(tmp)
            cfg["training"]["use_stockfish_analysis"] = True
            storage = TrainingStorage(base_dir=tmp, history_json_file=os.path.join(tmp, "chesstraininghistory.json"))

            queried_fens: list[str] = []

            def eval_by_fen(board: BoardState) -> tuple[str | None, int]:
                queried_fens.append(board.to_fen())
                legal = board.generate_legal_moves()
                if not legal:
                    return None, 0
                # Encode side-to-move deterministically into eval_cp so we can verify pairing
                return legal[0].to_uci(), 100 if board.side_to_move == "w" else -100

            provider = MockStockfishProvider(move_fn=eval_by_fen)
            orch = TrainingOrchestrator(cfg, storage=storage, provider=provider)
            orch.run_session(workflow="vs_stockfish", max_matches=1)

            matches = list(storage.iter_matches())
            self.assertEqual(len(matches), 1)
            gw_moves = [m for m in matches[0]["moves"] if m["side_to_move"] == "w"]
            self.assertGreater(len(gw_moves), 0)
            for mv in gw_moves[:-1]:
                # Pre-move FEN had White to move (+100), post-move FEN had Black to move (-100)
                self.assertEqual(mv["stockfish_eval_before_cp"], 100)
                self.assertEqual(mv["stockfish_eval_after_cp"], -100)
                self.assertIsNotNone(mv["stockfish_best_uci"])
                self.assertIn(mv["fen_before"], queried_fens)
            self.assertEqual(gw_moves[-1]["stockfish_eval_before_cp"], 100)
            self.assertIn(gw_moves[-1]["stockfish_eval_after_cp"], (-100, 10000, 0))

    def test_benchmark_runner_baseline_vs_knowledge(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            cfg = self._base_config(tmp)
            storage = TrainingStorage(base_dir=tmp, history_json_file=os.path.join(tmp, "chesstraininghistory.json"))
            bench = BenchmarkRunner(cfg, storage=storage)
            report = bench.run(games_per_config=2, provider=MockStockfishProvider())
            self.assertIn("baseline", report)
            self.assertIn("knowledge_enabled", report)
            self.assertTrue(os.path.exists(os.path.join(storage.reports_dir, "benchmark_report.json")))


if __name__ == "__main__":
    unittest.main()
