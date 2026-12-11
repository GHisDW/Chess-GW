"""Deterministic mock Stockfish provider for offline unit/integration tests."""

from __future__ import annotations

from typing import Callable, Optional

from .base import ProviderError, StockfishProvider, StockfishResponse
from ..chess_rules import BoardState, parse_uci_move


class MockStockfishProvider(StockfishProvider):
    """Offline mock provider returning legal moves and deterministic evaluations."""

    def __init__(
        self,
        move_fn: Optional[Callable[[BoardState], tuple[str, int]]] = None,
        fail_after: Optional[int] = None,
        opponent_strength_elo: int = 2000,
    ) -> None:
        super().__init__(
            name="mock_stockfish",
            timeout_sec=1.0,
            max_retries=0,
            min_request_interval_sec=0.0,
            opponent_strength_elo=opponent_strength_elo,
        )
        self.move_fn = move_fn
        self.fail_after = fail_after

    def get_best_move(self, fen: str, depth: int = 4, movetime_ms: Optional[int] = None) -> StockfishResponse:
        self.request_count += 1
        if self.fail_after is not None and self.request_count > self.fail_after:
            raise ProviderError("mock_stockfish: simulated API failure")

        board = BoardState.from_fen(fen)
        if self.move_fn is not None:
            uci, cp = self.move_fn(board)
            return StockfishResponse(
                best_move_uci=uci,
                eval_cp=cp,
                depth=depth,
                provider_name=self.name,
                raw_source="mock://local",
            )

        legal = board.generate_legal_moves()
        if not legal:
            return StockfishResponse(
                best_move_uci=None,
                eval_cp=0,
                depth=depth,
                provider_name=self.name,
                raw_source="mock://local",
            )

        # Deterministic heuristic: prefer captures/checks, otherwise first legal move
        best_mv = legal[0]
        best_score = -999999
        for mv in legal:
            score = 0
            if mv.captured:
                score += 100
            if mv.promotion:
                score += 800
            clone = board.copy()
            clone.apply_move(mv)
            if clone.in_check(clone.side_to_move):
                score += 50
            if score > best_score:
                best_score = score
                best_mv = mv

        eval_cp = board.material_balance_cp()
        return StockfishResponse(
            best_move_uci=best_mv.to_uci(),
            eval_cp=eval_cp,
            pv_uci=[best_mv.to_uci()],
            depth=depth,
            provider_name=self.name,
            raw_source="mock://local",
        )
