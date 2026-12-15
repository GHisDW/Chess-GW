'use strict';

// Client for the ChessVox hosted Stockfish API (https://chessvox.com/developers).
// No API key is needed. The endpoint accepts GET with ?fen=...&depth=1..16.

const BASE_URL = 'https://chessvox.com/api/v1/best-move';
// ChessVox is a free public API with a rate limit. Space requests out
// (about 20 per minute) and retry patiently when it answers 429.
const MIN_INTERVAL_MS = 3000;
const MAX_RETRIES = 4;

let lastRequestAt = 0;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

class ChessVoxError extends Error {
  constructor(message, status) {
    super(message);
    this.name = 'ChessVoxError';
    this.status = status || 0;
  }
}

async function fetchBestMove(fen, depth, opts = {}) {
  const clampedDepth = Math.max(1, Math.min(16, Number(depth) || 8));
  const timeoutMs = opts.timeoutMs || 20000;
  let lastErr = null;
  let retryAfterMs = 0;

  for (let attempt = 0; attempt <= MAX_RETRIES; attempt++) {
    const wait = Math.max(0, MIN_INTERVAL_MS - (Date.now() - lastRequestAt));
    if (wait > 0) await sleep(wait);
    lastRequestAt = Date.now();

    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    try {
      const url = `${BASE_URL}?fen=${encodeURIComponent(fen)}&depth=${clampedDepth}`;
      const res = await fetch(url, {
        headers: { Accept: 'application/json', 'User-Agent': 'ChessGW-Desktop/0.2.0' },
        signal: controller.signal,
      });
      if (!res.ok) {
        const body = await res.text().catch(() => '');
        const retryAfter = res.headers.get('retry-after');
        retryAfterMs = retryAfter && !Number.isNaN(Number(retryAfter)) ? Number(retryAfter) * 1000 : 0;
        throw new ChessVoxError(`HTTP ${res.status}${body ? ': ' + body.slice(0, 120) : ''}`, res.status);
      }
      const data = await res.json();
      if (data.error) throw new ChessVoxError(String(data.error), 0);
      const uci = data.bestMove && data.bestMove.uci;
      if (!uci) throw new ChessVoxError('ChessVox returned no move', 0);
      return {
        bestMoveUci: uci,
        san: (data.bestMove && data.bestMove.san) || null,
        sideToMove: String(data.sideToMove || '').toLowerCase(),
        scoreCp: typeof data.scoreCp === 'number' ? data.scoreCp : null,
        mateIn: typeof data.mateIn === 'number' ? data.mateIn : null,
        depth: typeof data.depth === 'number' ? data.depth : clampedDepth,
        gameOver: !!data.gameOver,
      };
    } catch (err) {
      lastErr = err;
      const status = err && err.status;
      const retryable =
        err.name === 'AbortError' ||
        err.name === 'TypeError' ||
        status === 429 ||
        status >= 500 ||
        status === 0;
      if (attempt < MAX_RETRIES && retryable) {
        let backoff;
        if (status === 429) {
          backoff = retryAfterMs > 0 ? retryAfterMs : 7000 * (attempt + 1);
        } else {
          backoff = 1200 * (attempt + 1);
        }
        await sleep(Math.min(backoff, 30000));
        continue;
      }
      break;
    } finally {
      clearTimeout(timer);
    }
  }

  const status = (lastErr && lastErr.status) || 0;
  const msg = lastErr && lastErr.name === 'AbortError' ? 'request timed out' : (lastErr ? lastErr.message : 'unknown error');
  if (status === 429) {
    throw new ChessVoxError('ChessVox is rate-limiting right now (HTTP 429). Wait a minute and start the game again.', 429);
  }
  throw new ChessVoxError(`ChessVox request failed: ${msg}`, status);
}

module.exports = { fetchBestMove, ChessVoxError };
