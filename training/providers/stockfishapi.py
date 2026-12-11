"""Stockfish API adapter (https://stockfishapi.com/docs/api/bestMove).

Requires STOCKFISH_API_KEY environment variable (Bearer token).
"""

from __future__ import annotations

import json
import os
from typing import Optional
import urllib.request

from .base import AuthenticationError, ProviderError, StockfishProvider, StockfishResponse


class StockfishApiProvider(StockfishProvider):
    """Stockfish provider backed by stockfishapi.com (requires API key)."""

    def __init__(
        self,
        base_url: str = "https://stockfishapi.com/v1",
        api_key_env: str = "STOCKFISH_API_KEY",
        timeout_sec: float = 15.0,
        max_retries: int = 3,
        min_request_interval_sec: float = 0.6,
        opponent_strength_elo: int = 2600,
    ) -> None:
        super().__init__(
            name="stockfishapi",
            timeout_sec=timeout_sec,
            max_retries=max_retries,
            min_request_interval_sec=min_request_interval_sec,
            opponent_strength_elo=opponent_strength_elo,
        )
        self.base_url = base_url.rstrip("/")
        self.api_key_env = api_key_env

    def _get_api_key(self) -> str:
        key = os.environ.get(self.api_key_env, "").strip()
        if not key:
            raise AuthenticationError(
                f"stockfishapi: missing API key in environment variable '{self.api_key_env}'"
            )
        return key

    def get_best_move(self, fen: str, depth: int = 8, movetime_ms: Optional[int] = None) -> StockfishResponse:
        key = self._get_api_key()
        payload: dict = {"fen": fen}
        if movetime_ms is not None:
            payload["movetime_ms"] = int(movetime_ms)
        else:
            payload["depth"] = int(depth)

        body = json.dumps(payload).encode("utf-8")
        req = urllib.request.Request(
            f"{self.base_url}/bestmove",
            data=body,
            headers={
                "Authorization": f"Bearer {key}",
                "Content-Type": "application/json",
                "Accept": "application/json",
                "User-Agent": "ChessGW-Training/1.0",
            },
            method="POST",
        )
        raw = self._http_request(req)
        try:
            data = json.loads(raw.decode("utf-8"))
        except Exception as e:
            raise ProviderError(f"stockfishapi: invalid JSON response: {e}") from e

        bestmove = data.get("bestmove")
        eval_cp = data.get("score_cp") or data.get("eval_cp")
        if eval_cp is not None:
            eval_cp = int(eval_cp)

        return StockfishResponse(
            best_move_uci=bestmove,
            eval_cp=eval_cp,
            mate_in=data.get("mate"),
            pv_uci=[str(m) for m in data.get("pv", [])],
            depth=data.get("depth", depth),
            provider_name=self.name,
            raw_source=f"{self.base_url}/bestmove",
        )
