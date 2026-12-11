"""Provider-independent Stockfish adapter interfaces and shared HTTP/retry logic."""

from __future__ import annotations

from abc import ABC, abstractmethod
from dataclasses import dataclass, field
import time
from typing import List, Optional
import urllib.error
import urllib.request


class ProviderError(Exception):
    """Base error for Stockfish API provider failures."""


class RateLimitError(ProviderError):
    """Raised when an API provider returns HTTP 429 or quota exceeded."""


class AuthenticationError(ProviderError):
    """Raised when required API credentials are missing or rejected."""


@dataclass
class StockfishResponse:
    """Normalized response from any Stockfish provider."""

    best_move_uci: Optional[str]
    eval_cp: Optional[int] = None  # Centipawns from White's perspective
    mate_in: Optional[int] = None
    pv_uci: List[str] = field(default_factory=list)
    depth: Optional[int] = None
    provider_name: str = ""
    raw_source: str = ""


class StockfishProvider(ABC):
    """Abstract interface for hosted or mock Stockfish opponents/evaluators."""

    def __init__(
        self,
        name: str,
        timeout_sec: float = 15.0,
        max_retries: int = 3,
        min_request_interval_sec: float = 0.6,
        opponent_strength_elo: int = 2600,
    ) -> None:
        self.name = name
        self.timeout_sec = timeout_sec
        self.max_retries = max_retries
        self.min_request_interval_sec = min_request_interval_sec
        self.opponent_strength_elo = opponent_strength_elo
        self._last_request_ts: float = 0.0
        self.request_count: int = 0

    def _throttle(self) -> None:
        if self.min_request_interval_sec <= 0:
            return
        elapsed = time.monotonic() - self._last_request_ts
        if elapsed < self.min_request_interval_sec:
            time.sleep(self.min_request_interval_sec - elapsed)
        self._last_request_ts = time.monotonic()

    def _http_request(self, req: urllib.request.Request) -> bytes:
        last_err: Optional[Exception] = None
        for attempt in range(self.max_retries + 1):
            self._throttle()
            self.request_count += 1
            try:
                with urllib.request.urlopen(req, timeout=self.timeout_sec) as resp:
                    return resp.read()
            except urllib.error.HTTPError as e:
                last_err = e
                if e.code in (401, 403):
                    raise AuthenticationError(f"{self.name}: HTTP {e.code} authentication failed") from e
                if e.code == 429:
                    if attempt == self.max_retries:
                        raise RateLimitError(f"{self.name}: rate limit exceeded (HTTP 429)") from e
                    retry_after = e.headers.get("Retry-After") if e.headers else None
                    try:
                        wait_sec = float(retry_after) if retry_after else float(5 * (2 ** attempt))
                    except ValueError:
                        wait_sec = float(5 * (2 ** attempt))
                    time.sleep(min(wait_sec, 60.0))
                    continue
                if e.code >= 500 and attempt < self.max_retries:
                    time.sleep(min(1.5 ** (attempt + 1), 10.0))
                    continue
                raise ProviderError(f"{self.name}: HTTP error {e.code}: {e.reason}") from e
            except (urllib.error.URLError, TimeoutError, OSError) as e:
                last_err = e
                if attempt < self.max_retries:
                    time.sleep(min(1.5 ** (attempt + 1), 10.0))
                    continue
                raise ProviderError(f"{self.name}: network/timeout failure: {e}") from e
        raise ProviderError(f"{self.name}: request failed after retries: {last_err}")

    @abstractmethod
    def get_best_move(self, fen: str, depth: int = 8, movetime_ms: Optional[int] = None) -> StockfishResponse:
        """Query the provider for best move and evaluation of `fen`."""
