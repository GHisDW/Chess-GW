"""Stockfish Online keyless REST API adapter (https://stockfish.online)."""

from __future__ import annotations

import json
from typing import Optional
import urllib.parse
import urllib.request

from .base import ProviderError, StockfishProvider, StockfishResponse


class StockfishOnlineProvider(StockfishProvider):
    """Alternative keyless Stockfish provider via stockfish.online."""

    def __init__(
        self,
        base_url: str = "https://stockfish.online/api/s/v2.php",
        timeout_sec: float = 15.0,
        max_retries: int = 3,
        min_request_interval_sec: float = 0.6,
        opponent_strength_elo: int = 2600,
    ) -> None:
        super().__init__(
            name="stockfish_online",
            timeout_sec=timeout_sec,
            max_retries=max_retries,
            min_request_interval_sec=min_request_interval_sec,
            opponent_strength_elo=opponent_strength_elo,
        )
        self.base_url = base_url

    def get_best_move(self, fen: str, depth: int = 8, movetime_ms: Optional[int] = None) -> StockfishResponse:
        clamped_depth = max(1, min(15, int(depth)))
        query = urllib.parse.urlencode({"fen": fen, "depth": clamped_depth})
        url = f"{self.base_url}?{query}"
        req = urllib.request.Request(
            url,
            headers={"Accept": "application/json", "User-Agent": "ChessGW-Training/1.0"},
            method="GET",
        )
        raw = self._http_request(req)
        try:
            data = json.loads(raw.decode("utf-8"))
        except Exception as e:
            raise ProviderError(f"stockfish_online: invalid JSON response: {e}") from e

        if not data.get("success", False):
            raise ProviderError(f"stockfish_online: API returned success=false: {data}")

        best_raw = str(data.get("bestmove", "")).strip()
        # Format: "bestmove b7b6 ponder f3e5"
        uci: Optional[str] = None
        tokens = best_raw.split()
        if len(tokens) >= 2 and tokens[0] == "bestmove":
            uci = tokens[1]
        elif tokens:
            uci = tokens[0]

        eval_pawns = data.get("evaluation")
        eval_cp = int(round(float(eval_pawns) * 100)) if eval_pawns is not None else None
        mate_in = data.get("mate")
        if mate_in is not None:
            mate_in = int(mate_in)
        cont = str(data.get("continuation", "")).strip()
        pv_uci = cont.split() if cont else []

        return StockfishResponse(
            best_move_uci=uci,
            eval_cp=eval_cp,
            mate_in=mate_in,
            pv_uci=pv_uci,
            depth=clamped_depth,
            provider_name=self.name,
            raw_source=self.base_url,
        )
