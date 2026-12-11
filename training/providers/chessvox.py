"""ChessVox hosted Stockfish API adapter (https://chessvox.com/developers).

Requires no API key or sign-up.
Documented endpoint: GET/POST https://chessvox.com/api/v1/best-move?fen=<FEN>&depth=<1..16>
"""

from __future__ import annotations

import json
from typing import Optional
import urllib.parse
import urllib.request

from .base import ProviderError, StockfishProvider, StockfishResponse


class ChessVoxProvider(StockfishProvider):
    """Stockfish provider backed by ChessVox's keyless REST API."""

    def __init__(
        self,
        base_url: str = "https://chessvox.com/api/v1/best-move",
        timeout_sec: float = 15.0,
        max_retries: int = 3,
        min_request_interval_sec: float = 0.6,
        opponent_strength_elo: int = 2600,
    ) -> None:
        super().__init__(
            name="chessvox",
            timeout_sec=timeout_sec,
            max_retries=max_retries,
            min_request_interval_sec=min_request_interval_sec,
            opponent_strength_elo=opponent_strength_elo,
        )
        self.base_url = base_url.rstrip("/")

    def get_best_move(self, fen: str, depth: int = 8, movetime_ms: Optional[int] = None) -> StockfishResponse:
        clamped_depth = max(1, min(16, int(depth)))
        query = urllib.parse.urlencode({"fen": fen, "depth": clamped_depth})
        url = f"{self.base_url}?{query}"
        req = urllib.request.Request(
            url,
            headers={
                "Accept": "application/json",
                "User-Agent": "ChessGW-Training/1.0",
            },
            method="GET",
        )
        raw = self._http_request(req)
        try:
            data = json.loads(raw.decode("utf-8"))
        except Exception as e:
            raise ProviderError(f"chessvox: invalid JSON response: {e}") from e

        if data.get("error"):
            raise ProviderError(f"chessvox: API error: {data.get('error')}")

        best_move_obj = data.get("bestMove") or {}
        uci = best_move_obj.get("uci") if isinstance(best_move_obj, dict) else None
        score_cp = data.get("scoreCp")
        mate_in = data.get("mateIn")

        # ChessVox returns scoreCp from side-to-move or white? Let's normalize:
        # Verified on "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1" -> scoreCp: -36 (black's perspective)
        # Convert to White's perspective if sideToMove == "black"
        side_to_move = str(data.get("sideToMove", "")).lower()
        if score_cp is not None:
            score_cp = int(score_cp)
            if side_to_move == "black":
                score_cp = -score_cp
        if mate_in is not None:
            mate_in = int(mate_in)
            if side_to_move == "black":
                mate_in = -mate_in

        pv_obj = data.get("pv") or {}
        pv_uci = pv_obj.get("uci", []) if isinstance(pv_obj, dict) else []

        return StockfishResponse(
            best_move_uci=uci,
            eval_cp=score_cp,
            mate_in=mate_in,
            pv_uci=[str(m) for m in pv_uci],
            depth=data.get("depth", clamped_depth),
            provider_name=self.name,
            raw_source=self.base_url,
        )
