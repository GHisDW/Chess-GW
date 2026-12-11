"""Stockfish provider factory with automatic keyless fallback."""

from __future__ import annotations

from typing import Any, Dict, List, Optional

from .base import ProviderError, RateLimitError, StockfishProvider, StockfishResponse
from .chessvox import ChessVoxProvider
from .mock import MockStockfishProvider
from .stockfish_online import StockfishOnlineProvider
from .stockfishapi import StockfishApiProvider


class FallbackStockfishProvider(StockfishProvider):
    """Tries primary provider and falls back to secondary keyless provider on rate limits."""

    def __init__(self, primary: StockfishProvider, fallbacks: List[StockfishProvider]) -> None:
        super().__init__(
            name=primary.name,
            timeout_sec=primary.timeout_sec,
            max_retries=primary.max_retries,
            min_request_interval_sec=0.0,
            opponent_strength_elo=primary.opponent_strength_elo,
        )
        self.primary = primary
        self.fallbacks = fallbacks

    def get_best_move(self, fen: str, depth: int = 8, movetime_ms: Optional[int] = None) -> StockfishResponse:
        try:
            res = self.primary.get_best_move(fen, depth=depth, movetime_ms=movetime_ms)
            self.request_count = self.primary.request_count + sum(f.request_count for f in self.fallbacks)
            return res
        except RateLimitError:
            last_err: Optional[Exception] = None
            for fb in self.fallbacks:
                try:
                    res = fb.get_best_move(fen, depth=depth, movetime_ms=movetime_ms)
                    self.request_count = self.primary.request_count + sum(f.request_count for f in self.fallbacks)
                    return res
                except ProviderError as e:
                    last_err = e
                    continue
            self.request_count = self.primary.request_count + sum(f.request_count for f in self.fallbacks)
            raise RateLimitError(
                f"{self.primary.name}: rate limit exceeded and fallback providers failed: {last_err}"
            )


def create_provider(config: Dict[str, Any]) -> StockfishProvider:
    sf_cfg = config.get("stockfish", {})
    provider_name = sf_cfg.get("provider", "chessvox")
    providers_cfg = sf_cfg.get("providers", {})
    pcfg = providers_cfg.get(provider_name, {})

    timeout_sec = float(sf_cfg.get("timeout_sec", 15.0))
    max_retries = int(sf_cfg.get("max_retries", 4))
    min_interval = float(sf_cfg.get("min_request_interval_sec", 2.0))
    elo = int(pcfg.get("opponent_strength_elo", 2600))

    if provider_name == "chessvox":
        primary = ChessVoxProvider(
            base_url=pcfg.get("base_url", "https://chessvox.com/api/v1/best-move"),
            timeout_sec=timeout_sec,
            max_retries=max_retries,
            min_request_interval_sec=min_interval,
            opponent_strength_elo=elo,
        )
        sf_online_cfg = providers_cfg.get("stockfish_online", {})
        fallback = StockfishOnlineProvider(
            base_url=sf_online_cfg.get("base_url", "https://stockfish.online/api/s/v2.php"),
            timeout_sec=timeout_sec,
            max_retries=max_retries,
            min_request_interval_sec=min_interval,
            opponent_strength_elo=elo,
        )
        return FallbackStockfishProvider(primary, [fallback])
    if provider_name == "stockfish_online":
        return StockfishOnlineProvider(
            base_url=pcfg.get("base_url", "https://stockfish.online/api/s/v2.php"),
            timeout_sec=timeout_sec,
            max_retries=max_retries,
            min_request_interval_sec=min_interval,
            opponent_strength_elo=elo,
        )
    if provider_name == "stockfishapi":
        return StockfishApiProvider(
            base_url=pcfg.get("base_url", "https://stockfishapi.com/v1"),
            api_key_env=pcfg.get("api_key_env", "STOCKFISH_API_KEY"),
            timeout_sec=timeout_sec,
            max_retries=max_retries,
            min_request_interval_sec=min_interval,
            opponent_strength_elo=elo,
        )
    if provider_name == "mock":
        return MockStockfishProvider(opponent_strength_elo=elo)

    raise ProviderError(f"Unknown Stockfish provider: '{provider_name}'")
