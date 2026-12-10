# ChessGW — First Prototype

An original, offline, formula-driven chess engine and desktop chess
application, written primarily in Rust.

> **Read this before anything else.** This prototype was authored in a
> sandboxed environment with **no Rust toolchain and no network access**.
> The Rust source was written as carefully and completely as I could manage
> by hand, but **it has not been compiled or executed**, and none of the
> tests in `tests/` have actually been run. This is disclosed in detail in
> `docs/ARCHITECTURE.md` Section 1. Please run the build and test commands
> below yourself before relying on any of this — and expect to find and fix
> at least a few compile errors or logic bugs, since no compiler has looked
> at this code yet.
>
> The one part of this deliverable that **is** fully working right now,
> with no build step, is the standalone chessboard demo at
> `ui-prototype/index.html` — open it directly in any browser.

## Quick start

```bash
# 1. Install Rust if you don't already have it: https://rustup.rs

# 2. Build the engine
cd ChessGW
cargo build --release

# 3. Run the automated test suite (move generation, perft, search, eval, knowledge libraries)
cargo test

# 4. Run the expensive perft tests too (several million nodes; slower)
cargo test --release -- --ignored

# 5. Sanity-check move generation directly against a known node count
cargo run --release -- perft 4
# Expected output: perft(4) = 197281 nodes in ...

# 6. Check what the engine detects on your machine
cargo run --release -- hardware

# 7. Run the engine itself (speaks UCI over stdin/stdout — type these lines in):
cargo run --release
uci
isready
position startpos moves e2e4 e7e5
go depth 5
quit
```

```bash
# The playable chessboard demo needs no Rust at all — just open it:
open ui-prototype/index.html        # macOS
xdg-open ui-prototype/index.html    # Linux
# or just double-click the file / drag it into a browser window.

# To play with the real Rust engine via the web UI:
python gui-server.py
# Then open http://localhost:8081 in your browser
```

If any `cargo` command above fails, that is expected per the warning
above — please open an issue (or just fix it) rather than assuming the
problem is on your end.

## What's actually implemented

| Area | Status |
|---|---|
| Legal move generation (all piece types, castling, en passant, promotion) | Implemented in `src/chess/movegen.rs`. Validated by perft tests in `tests/perft_tests.rs` — **once you run them**. |
| Check / checkmate / stalemate detection | Implemented, covered by `tests/movegen_tests.rs`. |
| FEN parsing/serialization | Implemented, round-trip tested. |
| Zobrist hashing | Implemented (`src/chess/board.rs`). |
| Search: negamax + alpha-beta, iterative deepening, quiescence, MVV-LVA move ordering, transposition table | Implemented in `src/search/mod.rs`. |
| Null-move pruning, late-move reductions, aspiration windows | **NOT IMPLEMENTED** — explicitly out of scope for prototype 1 per the spec. |
| Evaluation: material, piece-square tables, mobility, king safety (pawn shield only), bishop pair, doubled/isolated/passed pawns | Implemented in `src/evaluation/mod.rs`. |
| Endgame-specific king PST (e.g. centralize king in endgames) | **NOT IMPLEMENTED** — one king PST is used for the whole game. |
| UCI protocol: `uci`, `isready`, `ucinewgame`, `position`, `go depth`/`go movetime`, `stop`, `quit` | Implemented in `src/interface/uci.rs`. |
| UCI clock-based time management (`wtime`/`btime`/increments), `setoption`, `go infinite`, pondering | **NOT IMPLEMENTED**. |
| Knowledge libraries (openings/tactics/endgames): schema, loader, validation | Implemented in `src/knowledge/`, with a hand-rolled JSON parser (see "Why no dependencies" below). Sample data only — not comprehensive. |
| Match memory budget → transposition table sizing, and cleanup on match end | Implemented in `src/memory/mod.rs` (`Drop` clears the table). Sizing is entry-count based, not exact-byte based — see `docs/ARCHITECTURE.md` Section 5. |
| RAM detection | Implemented for **Linux only**, via `/proc/meminfo` (`src/hardware/mod.rs`). Windows/macOS: **NOT IMPLEMENTED**. |
| GPU/VRAM detection | **NOT IMPLEMENTED** on every platform. GPU remains fully optional everywhere, as required. |
| Native desktop GUI (chessboard, move history, eval bar, etc.) in Rust | **NOT IMPLEMENTED.** No GUI crate could be fetched/tested in this environment — see `docs/ARCHITECTURE.md` Section 6. |
| Standalone chessboard UI demonstrating the intended look/interaction | Implemented as a separate static HTML/JS page, `ui-prototype/index.html` — works today, in any browser, no build step. Connected to the Rust engine via `gui-server.py` (Flask bridge). |
| Original chess piece artwork | 12 original, hand-authored geometric SVGs in `assets/pieces/` (not a reused third-party set — no licensing concerns). Not currently used by the HTML demo — see next row. |
| Piece rendering in `ui-prototype/index.html` | Uses the standard Unicode chess figurine glyphs (♔♕♖♗♘♙ / ♚♛♜♝♞♟) instead of the SVG files. This was a deliberate fix: an `<img src="../assets/pieces/...">` reference depends on the HTML file staying at a fixed location relative to `assets/`, and silently renders nothing if the page is opened from a different location or preview context. Unicode glyphs are plain text rendered by the browser's own font, so there is nothing to fail to load. |

## Project layout

```
ChessGW/
  Cargo.toml              # zero external dependencies, by design (see below)
  README.md                # this file
  LICENSE
  src/
    main.rs                # CLI entry: UCI loop / perft / hardware summary
    lib.rs                 # library root (so tests/ can use engine internals directly)
    chess/                  # board, move types, move generation, perft
    evaluation/              # handcrafted scoring
    search/                  # negamax/alpha-beta/quiescence/TT
    memory/                   # match memory budget + cleanup
    hardware/                  # RAM/GPU detection
    knowledge/                   # JSON parser + opening/tactic/endgame loaders
    interface/                    # UCI protocol loop
  assets/
    pieces/                 # 12 original SVG chess pieces (w/b × P N B R Q K)
  data/
    openings/, tactics/, endgames/   # sample JSON knowledge libraries
  tests/                    # perft, move-generation, search, evaluation, knowledge tests
  docs/
    ARCHITECTURE.md          # design reasoning, and the honest gaps (read this)
    KNOWLEDGE_SCHEMA.md       # JSON schema for the data/ libraries
  ui-prototype/
    index.html                # standalone, fully working chessboard demo
```

## Why Cargo.toml has zero dependencies

Two reasons, not one: the project spec calls for a fully offline engine
with no mandatory external services, **and** the environment this was
built in had no network access to fetch any crate anyway. Both are
explained, along with what this costs (a hand-rolled JSON parser instead
of `serde_json`, no native GUI crate), in `docs/ARCHITECTURE.md` Section 4.

## Known limitations (read before reporting these as bugs)

- The Rust engine was written without compilation/testing. Run `cargo build` and `cargo test` to verify.
- The HTML UI connects to the Rust engine via `gui-server.py` - both must be running to play against the engine.
- RAM detection only works on Linux; GPU detection is a stub everywhere.
- The transposition table is a `HashMap` sized by entry count, not a
  fixed-size array sized by exact bytes.
- No opening book / tactics data is actually consulted by the search yet —
  the knowledge libraries are loaded and validated, but nothing in
  `src/search/` queries them. Wiring that up is future work.
- The HTML demo renders pieces as standard Unicode chess glyphs (text),
  not images — simple, universally supported, and immune to broken file
  paths, but plainer than a polished illustrated set. The original SVG
  artwork in `assets/pieces/` still exists for a future native UI (see
  `docs/ARCHITECTURE.md`) but is unused by the current HTML page.
- Time control support in `go` is depth/movetime only; clock-based
  (`wtime`/`btime`) management is not implemented.

## License

MIT — see `LICENSE`. The original SVG piece artwork in `assets/pieces/` is
original work released under the same license.
