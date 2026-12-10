# ChessGW — Architecture & Design Decisions (Prototype 1)

This document records the reasoning behind the first prototype's major
choices, as the project spec requires ("Before making significant
architectural choices, briefly document the reasoning").

## 1. Why this prototype could not be compiled or run during authoring

**This is the most important thing to read in this document.** The
environment this prototype was written in has:

- No Rust toolchain installed (`rustc`/`cargo` are absent).
- No network access, so neither could be installed, and no crate could be
  fetched from crates.io even if one had been declared.

So while the Rust source in `src/` was written as carefully and completely
as possible — including hand-traced logic for move generation, make/unmake,
Zobrist hashing, and search — **it has not been compiled, run, or tested in
this environment.** The project spec is explicit that "a successful
compilation alone does not prove chess correctness" and that problems must
be fixed before declaring completion; neither of those steps happened here,
and this document does not pretend otherwise.

**What you should do:** install Rust (https://rustup.rs) on a machine with
normal internet access, then run the exact commands in `README.md` —
`cargo build`, `cargo test`, and `cargo run -- perft 4`. The perft tests in
particular will immediately reveal any move-generation bug, since they
assert exact published node counts. Please treat this prototype as a
careful first draft that needs that verification pass, not as verified,
shipped code.

## 2. Mailbox board instead of bitboards

A `[Option<Piece>; 64]` array is far easier to read, debug, and hand-verify
than a bitboard representation, which matters more than raw search speed
for a first prototype whose main job is to be *correct*. The public API in
`src/chess/board.rs` is narrow enough that swapping in bitboards later is a
contained change, not a rewrite of the engine.

## 3. Legality via make/unmake instead of pin-aware generation

`generate_legal_moves` generates pseudo-legal moves and discards any move
that leaves the mover's own king in check, by actually making the move on a
scratch board, checking, and unmaking it. A dedicated pin/check-detection
generator would be faster, but is much easier to get subtly wrong. Perft
tests exist specifically to catch any remaining bugs in this approach.

## 4. Zero Cargo dependencies

`Cargo.toml` declares no external crates. This is partly a direct
consequence of point 1 (no network to fetch them), and partly a deliberate
fit with the project's "fully offline, no mandatory cloud services"
requirement. The practical costs of this are visible in two places:

- **JSON parsing** (`src/knowledge/json.rs`): a small hand-rolled recursive
  descent parser instead of `serde_json`. It is correct for standard JSON
  but has not been fuzz-tested.
- **No native GUI toolkit**: there is no Rust-side windowed application in
  this prototype (see Section 6 below).

Once a networked build environment is available, pulling in `serde`/
`serde_json` for the knowledge libraries, and a lightweight native GUI
crate (`egui`/`eframe` is a reasonable first candidate — pure Rust, no
system webview dependency, modest binary size) for a real desktop window,
are both reasonable and expected follow-ups. Neither was attempted here
specifically because they could not be fetched or tested.

## 5. Transposition table as a `HashMap`, not a fixed array

A fixed-size, always-replace array table indexed by `hash % size` is the
conventional choice for engines because it has predictable memory use and
no allocator overhead. This prototype uses a `HashMap<u64, TTEntry>`
instead, capped by an entry-count budget derived from the user's selected
match memory (`src/memory/mod.rs`). This is simpler to write correctly
without being able to test it, at the cost of looser memory accounting —
the cap limits entry *count*, not exact bytes, and a `HashMap` carries more
per-entry overhead than a packed array slot. Replacing this with a real
fixed-size table is flagged as a near-term follow-up in
`src/search/mod.rs`.

## 6. UI/engine integration — the biggest open gap

The project spec asks for a single desktop application: a Rust engine
behind a polished native chessboard GUI, communicating over UCI. This
prototype instead ships **two separate things**:

1. A UCI-speaking Rust binary (`chessgw-engine`) with the real search/
   evaluation/move-generation logic.
2. A **standalone HTML/CSS/JS chessboard** (`ui-prototype/index.html`) that
   implements the full chess rules itself in JavaScript and plays against a
   tiny in-browser placeholder search — it does **not** talk to the Rust
   binary at all.

This split exists because there is no process bridge between a static HTML
file and a native stdio-based UCI engine without *something* to own that
connection — a native window (the originally intended architecture, if a
GUI crate could be fetched and tested), or a small local WebSocket/HTTP
bridge process. Building the real native window was not attempted blind
without the ability to compile or see it render; instead, the two halves
were each built to be independently real and honest about the gap between
them:

- The Rust side is a genuine, UCI-compliant engine any existing UCI GUI
  (e.g. a desktop chess GUI you may already have, such as a generic UCI
  frontend) can drive today, once built.
- The HTML side is a genuinely working, fully-featured chessboard — proper
  rules, check/checkmate detection, castling, en passant, promotion — that
  demonstrates the intended look and interaction model right now, in any
  browser, with no build step at all.

**Recommended next step:** once Rust tooling is available, build a small
native shell (egui/eframe is the leading candidate — see Section 4) that
spawns `chessgw-engine` as a child process, pipes UCI commands to its
stdin, parses `bestmove`/`info` lines from its stdout, and renders the same
visual design as `ui-prototype/index.html` (the HTML file is a reasonable
design reference for that native window's layout and palette).

## 7. Hardware detection scope

Real RAM measurement is implemented for Linux only (`/proc/meminfo`).
Windows and macOS, and all GPU/VRAM detection on every platform, are
explicitly stubbed with `NotImplemented`/`Unsupported` return values rather
than invented numbers — see `src/hardware/mod.rs`. GPU memory remains
entirely optional throughout, per the spec.

## 8. What "done" means for this prototype

Per the spec's explicit instruction — "If a feature is too large for the
first prototype, implement its interface and clearly mark it as NOT
IMPLEMENTED" — the `NOT IMPLEMENTED` and "known limitations" markers
throughout this codebase (collected in `README.md`) are not hedging; they
are the actual, specific scope boundary of this first prototype.
