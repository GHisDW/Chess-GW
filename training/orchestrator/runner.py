"""Training orchestrator: continuous match execution, PGN recording, and recovery."""

from __future__ import annotations

import datetime
import os
import signal
import time
import uuid
from typing import Any, Dict, List, Optional

from ..chess_rules import (
    STARTPOS_FEN,
    BoardState,
    export_pgn,
    move_to_san,
    parse_uci_move,
)
from ..engine_client import ChessGWEngineClient
from ..learning.knowledge_adapter import KnowledgeAdapter
from ..providers import create_provider
from ..providers.base import ProviderError, StockfishProvider
from ..storage.store import TrainingStorage, atomic_write_json, safe_load_json
from ..tactics.detector import analyze_move_tactics


class TrainingOrchestrator:
    """Runs continuous chess training workflows (vs_stockfish and self_play)."""

    def __init__(
        self,
        config: Dict[str, Any],
        storage: Optional[TrainingStorage] = None,
        provider: Optional[StockfishProvider] = None,
        engine: Optional[ChessGWEngineClient] = None,
    ) -> None:
        self.config = config
        st_cfg = config.get("storage", {})
        base_dir = st_cfg.get("base_dir", "training")
        history_file = st_cfg.get("history_json_file", "chesstraininghistory.json")
        self.storage = storage or TrainingStorage(base_dir=base_dir, history_json_file=history_file)
        self.provider = provider
        self.engine = engine
        self.knowledge = KnowledgeAdapter(self.storage, config)
        self.stop_sentinel = os.path.join(self.storage.matches_dir, ".stop")
        self._abrupt_signal: Optional[str] = None

    def _install_signal_handlers(self) -> None:
        def _handler(signum: int, _frame: Any) -> None:
            sig_name = signal.Signals(signum).name if hasattr(signal, "Signals") else str(signum)
            self._abrupt_signal = f"Received signal {sig_name}"
            raise KeyboardInterrupt(self._abrupt_signal)

        try:
            signal.signal(signal.SIGINT, _handler)
            if hasattr(signal, "SIGTERM"):
                signal.signal(signal.SIGTERM, _handler)
        except Exception:
            pass

    def _clear_stop_sentinel(self) -> None:
        if os.path.exists(self.stop_sentinel):
            try:
                os.remove(self.stop_sentinel)
            except OSError:
                pass

    def _should_gracefully_stop(self) -> bool:
        return os.path.exists(self.stop_sentinel)

    def _ensure_engine(self) -> ChessGWEngineClient:
        if self.engine is not None:
            self.engine.start()
            return self.engine
        eng_cfg = self.config.get("engine", {})
        self.engine = ChessGWEngineClient(
            binary_path=eng_cfg.get("binary_path", "target/release/chessgw-engine.exe"),
            fallback_binary_path=eng_cfg.get("fallback_binary_path", "target/release/chessgw-engine"),
        )
        self.engine.start()
        return self.engine

    def _ensure_provider(self) -> StockfishProvider:
        if self.provider is None:
            self.provider = create_provider(self.config)
        return self.provider

    def run_session(
        self,
        *,
        workflow: Optional[str] = None,
        max_matches: Optional[int] = None,
        continuous: Optional[bool] = None,
        resume: bool = False,
        initial_fen: str = STARTPOS_FEN,
    ) -> Dict[str, Any]:
        """Execute a training session until completion, graceful stop, or abrupt interruption."""
        self._install_signal_handlers()
        self._clear_stop_sentinel()

        t_cfg = self.config.get("training", {})
        sf_cfg = self.config.get("stockfish", {})
        eng_cfg = self.config.get("engine", {})
        st_cfg = self.config.get("storage", {})

        wf = workflow or t_cfg.get("workflow", "vs_stockfish")
        if wf not in ("vs_stockfish", "self_play"):
            raise ValueError(f"Unsupported workflow '{wf}'. Expected 'vs_stockfish' or 'self_play'.")

        is_continuous = bool(t_cfg.get("continuous_mode", False)) if continuous is None else continuous
        target_matches = int(t_cfg.get("max_matches", 10)) if max_matches is None else int(max_matches)
        alternate = bool(t_cfg.get("alternate_colors", True))
        delay_sec = float(t_cfg.get("delay_between_matches_sec", 1.0))
        max_moves = int(t_cfg.get("max_moves_per_game", 200))
        backup_freq = int(st_cfg.get("backup_frequency_matches", 5))
        auto_backup = bool(st_cfg.get("automatic_backups", True))
        api_limit = int(sf_cfg.get("api_request_limit_per_session", 2000))

        checkpoint = self.storage.load_checkpoint() if resume else None
        if resume and checkpoint:
            session_id = checkpoint.get("session_id", f"sess_{uuid.uuid4().hex[:8]}")
            completed_in_session = int(checkpoint.get("completed_matches", 0))
            next_color = checkpoint.get("next_color", "w")
            wf = checkpoint.get("workflow", wf)
            print(f"[RESUME] Resuming session {session_id} ({wf}) from match {completed_in_session + 1}")
        else:
            session_id = f"sess_{datetime.datetime.now(datetime.timezone.utc).strftime('%Y%m%dT%H%M%SZ')}_{uuid.uuid4().hex[:6]}"
            completed_in_session = 0
            next_color = "w"

        engine = self._ensure_engine()
        provider = self._ensure_provider() if wf == "vs_stockfish" else None

        status = "completed"
        abrupt_reason: Optional[str] = None

        try:
            while is_continuous or completed_in_session < target_matches:
                if self._should_gracefully_stop():
                    status = "stopped_gracefully"
                    print(f"[STOP] Graceful stop requested via {self.stop_sentinel}.")
                    break

                if provider is not None and provider.request_count >= api_limit:
                    status = "api_limit_reached"
                    print(f"[LIMIT] Session API request limit ({api_limit}) reached.")
                    break

                round_num = completed_in_session + 1
                chessgw_color = next_color if wf == "vs_stockfish" else "both"

                match_record = self.play_single_match(
                    session_id=session_id,
                    round_num=round_num,
                    workflow=wf,
                    chessgw_color=chessgw_color,
                    engine=engine,
                    provider=provider,
                    engine_depth=int(eng_cfg.get("search_depth", 4)),
                    engine_movetime_ms=eng_cfg.get("move_time_ms"),
                    sf_depth=int(sf_cfg.get("depth", 8)),
                    sf_movetime_ms=sf_cfg.get("movetime_ms"),
                    max_moves=max_moves,
                    initial_fen=initial_fen,
                )

                pgn_path = self.storage.append_match(match_record)
                analysis_summary = self.knowledge.record_match_experience(match_record)
                self._update_performance_stats(match_record, analysis_summary)

                completed_in_session += 1
                if alternate and wf == "vs_stockfish":
                    next_color = "b" if next_color == "w" else "w"

                self.storage.save_checkpoint(
                    {
                        "session_id": session_id,
                        "workflow": wf,
                        "status": "running",
                        "completed_matches": completed_in_session,
                        "next_color": next_color,
                        "last_match_id": match_record["match_id"],
                        "last_result": match_record["result"],
                        "updated_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
                    }
                )

                if auto_backup and backup_freq > 0 and completed_in_session % backup_freq == 0:
                    self.storage.create_backup()

                print(
                    f"[MATCH {completed_in_session}] {match_record['white']} vs {match_record['black']} "
                    f"-> {match_record['result']} ({match_record['termination']}, "
                    f"{len(match_record['moves'])} plies) | PGN: {pgn_path}"
                )

                if not is_continuous and completed_in_session >= target_matches:
                    break
                if delay_sec > 0:
                    time.sleep(delay_sec)

        except KeyboardInterrupt as e:
            status = "abruptly_stopped"
            abrupt_reason = self._abrupt_signal or str(e) or "KeyboardInterrupt / workflow cancelled"
            print(f"\n[ABRUPT STOP] Training workflow '{wf}' stopped abruptly: {abrupt_reason}")
        except ProviderError as e:
            status = "abruptly_stopped"
            abrupt_reason = f"Stockfish provider failure: {e}"
            print(f"\n[ABRUPT STOP] Training workflow '{wf}' stopped abruptly: {abrupt_reason}")
        except Exception as e:
            status = "abruptly_stopped"
            abrupt_reason = f"Unexpected error: {e}"
            print(f"\n[ABRUPT STOP] Training workflow '{wf}' stopped abruptly: {abrupt_reason}")
        finally:
            self.storage.save_checkpoint(
                {
                    "session_id": session_id,
                    "workflow": wf,
                    "status": status,
                    "abrupt_stop_reason": abrupt_reason,
                    "completed_matches": completed_in_session,
                    "next_color": next_color,
                    "updated_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
                }
            )
            if self.engine is not None:
                self.engine.close()

        return {
            "session_id": session_id,
            "workflow": wf,
            "status": status,
            "abrupt_stop_reason": abrupt_reason,
            "completed_matches": completed_in_session,
        }

    def play_single_match(
        self,
        *,
        session_id: str,
        round_num: int,
        workflow: str,
        chessgw_color: str,
        engine: ChessGWEngineClient,
        provider: Optional[StockfishProvider],
        engine_depth: int = 4,
        engine_movetime_ms: Optional[int] = 500,
        sf_depth: int = 8,
        sf_movetime_ms: Optional[int] = 1000,
        max_moves: int = 200,
        initial_fen: str = STARTPOS_FEN,
    ) -> Dict[str, Any]:
        """Play one complete game, validating all moves and generating PGN + analysis."""
        engine.new_game()
        board = BoardState.from_fen(initial_fen)

        engine_version = self.config.get("engine", {}).get("version", "0.1.0")
        gw_label = f"ChessGW-{engine_version}" + ("-Knowledge" if self.knowledge.enabled else "-Baseline")
        sf_label = f"Stockfish({provider.name})" if provider else gw_label

        if workflow == "self_play":
            white_name = gw_label
            black_name = gw_label
            opponent_elo = 1600
        elif chessgw_color == "w":
            white_name = gw_label
            black_name = sf_label
            opponent_elo = provider.opponent_strength_elo if provider else 2600
        else:
            white_name = sf_label
            black_name = gw_label
            opponent_elo = provider.opponent_strength_elo if provider else 2600

        recorded_moves: List[Dict[str, Any]] = []
        san_moves: List[str] = []
        termination = "normal"
        result = "*"
        use_sf_analysis = bool(self.config.get("training", {}).get("use_stockfish_analysis", False))

        for ply in range(1, max_moves * 2 + 1):
            game_state = board.game_status()
            if game_state != "ongoing":
                result, termination = self._map_status(game_state)
                break

            side = board.side_to_move
            fen_before = board.to_fen()
            move_num = board.fullmove_number
            is_gw_turn = workflow == "self_play" or side == chessgw_color

            engine_eval_stm: Optional[int] = None
            sf_before_cp: Optional[int] = None
            sf_after_cp: Optional[int] = None
            sf_best_uci: Optional[str] = None
            eval_source = "chessgw_search"

            if is_gw_turn:
                if provider is not None and use_sf_analysis:
                    try:
                        pre = provider.get_best_move(fen_before, depth=sf_depth, movetime_ms=sf_movetime_ms)
                        sf_before_cp = pre.eval_cp
                        sf_best_uci = pre.best_move_uci
                    except ProviderError:
                        sf_before_cp = None
                        sf_best_uci = None

                res, sel_source = self.knowledge.select_move(
                    board, engine, depth=engine_depth, movetime_ms=engine_movetime_ms
                )
                uci = res.best_move_uci
                engine_eval_stm = res.eval_cp_stm
                eval_source = sel_source
            else:
                assert provider is not None
                sf_res = provider.get_best_move(fen_before, depth=sf_depth, movetime_ms=sf_movetime_ms)
                uci = sf_res.best_move_uci
                sf_before_cp = sf_res.eval_cp
                sf_best_uci = sf_res.best_move_uci
                eval_source = f"stockfish:{sf_res.provider_name}:d{sf_res.depth}"

            if not uci:
                result = "1/2-1/2"
                termination = "no_move_returned"
                break

            legal_mv = parse_uci_move(board, uci)
            if legal_mv is None:
                raise RuntimeError(
                    f"Illegal move '{uci}' returned by {'Chess-GW' if is_gw_turn else 'Stockfish'} "
                    f"on FEN '{fen_before}'"
                )

            san = move_to_san(board, legal_mv)
            board_before = board.copy()
            board.apply_move(legal_mv)

            # Evaluate the exact post-move position for Chess-GW's move
            if is_gw_turn and provider is not None and use_sf_analysis:
                post_status = board.game_status()
                if post_status == "ongoing":
                    try:
                        post = provider.get_best_move(board.to_fen(), depth=sf_depth, movetime_ms=sf_movetime_ms)
                        sf_after_cp = post.eval_cp
                    except ProviderError:
                        sf_after_cp = None
                elif post_status == "checkmate_black":
                    sf_after_cp = 10000
                elif post_status == "checkmate_white":
                    sf_after_cp = -10000
                else:
                    sf_after_cp = 0

            motifs = analyze_move_tactics(
                board_before,
                legal_mv,
                best_move_uci=sf_best_uci,
                eval_before_cp=sf_before_cp,
                eval_after_cp=sf_after_cp,
            )

            san_moves.append(san)
            recorded_moves.append(
                {
                    "ply": ply,
                    "move_number": move_num,
                    "side_to_move": side,
                    "fen_before": fen_before,
                    "uci": legal_mv.to_uci(),
                    "san": san,
                    "engine_eval_cp_stm": engine_eval_stm,
                    "stockfish_eval_before_cp": sf_before_cp,
                    "stockfish_eval_after_cp": sf_after_cp,
                    "stockfish_best_uci": sf_best_uci,
                    "eval_source": eval_source,
                    "tactical_motifs": [m.to_dict() for m in motifs],
                }
            )
        else:
            result = "1/2-1/2"
            termination = "max_moves_draw"

        if result == "*":
            game_state = board.game_status()
            if game_state != "ongoing":
                result, termination = self._map_status(game_state)
            else:
                result = "1/2-1/2"
                termination = "max_moves_draw"

        match_id = f"{session_id}_g{round_num:04d}"
        event_name = f"Chess-GW Training ({workflow})"
        pgn = export_pgn(
            event=event_name,
            site="Chess-GW Local Training",
            date_str=None,
            round_num=round_num,
            white=white_name,
            black=black_name,
            result=result,
            san_moves=san_moves,
            initial_fen=initial_fen,
            termination=termination,
            extra_tags={
                "SessionID": session_id,
                "EngineVersion": engine_version,
                "KnowledgeEnabled": str(self.knowledge.enabled).lower(),
            },
        )

        return {
            "match_id": match_id,
            "session_id": session_id,
            "workflow": workflow,
            "engine_version": engine_version,
            "knowledge_enabled": self.knowledge.enabled,
            "white": white_name,
            "black": black_name,
            "chessgw_color": chessgw_color,
            "opponent_elo": opponent_elo,
            "result": result,
            "termination": termination,
            "initial_fen": initial_fen,
            "moves": recorded_moves,
            "pgn": pgn,
            "timestamp_utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        }

    @staticmethod
    def _map_status(status: str) -> tuple[str, str]:
        if status == "checkmate_white":
            return "0-1", "checkmate"
        if status == "checkmate_black":
            return "1-0", "checkmate"
        if status == "stalemate":
            return "1/2-1/2", "stalemate"
        if status == "draw_fifty_move":
            return "1/2-1/2", "fifty_move_rule"
        if status == "draw_repetition":
            return "1/2-1/2", "threefold_repetition"
        if status == "draw_insufficient":
            return "1/2-1/2", "insufficient_material"
        return "1/2-1/2", status

    def _update_performance_stats(self, match: Dict[str, Any], analysis: Dict[str, Any]) -> None:
        perf = safe_load_json(
            self.storage.performance_path,
            {
                "total_matches": 0,
                "wins": 0,
                "losses": 0,
                "draws": 0,
                "by_color": {"w": {"wins": 0, "losses": 0, "draws": 0}, "b": {"wins": 0, "losses": 0, "draws": 0}},
                "by_workflow": {},
                "total_blunders": 0,
                "total_mistakes": 0,
                "tactical_hits": 0,
                "tactical_misses": 0,
            },
            self.storage.archive_dir,
        )

        perf["total_matches"] += 1
        perf["total_blunders"] += int(analysis.get("blunders", 0))
        perf["total_mistakes"] += int(analysis.get("mistakes", 0))
        perf["tactical_hits"] += int(analysis.get("tactical_hits", 0))
        perf["tactical_misses"] += int(analysis.get("tactical_misses", 0))

        wf = match["workflow"]
        wf_stats = perf.setdefault("by_workflow", {}).setdefault(wf, {"matches": 0, "wins": 0, "losses": 0, "draws": 0})
        wf_stats["matches"] += 1

        c = match["chessgw_color"]
        res = match["result"]
        if c in ("w", "b"):
            if (res == "1-0" and c == "w") or (res == "0-1" and c == "b"):
                perf["wins"] += 1
                perf["by_color"][c]["wins"] += 1
                wf_stats["wins"] += 1
            elif res == "1/2-1/2":
                perf["draws"] += 1
                perf["by_color"][c]["draws"] += 1
                wf_stats["draws"] += 1
            else:
                perf["losses"] += 1
                perf["by_color"][c]["losses"] += 1
                wf_stats["losses"] += 1
        else:
            if res == "1/2-1/2":
                perf["draws"] += 1
                wf_stats["draws"] += 1
            else:
                perf["wins"] += 1
                wf_stats["wins"] += 1

        atomic_write_json(self.storage.performance_path, perf)
