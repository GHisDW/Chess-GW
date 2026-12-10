//! User-facing interfaces to the engine.
//!
//! `uci` is implemented and is how any UCI-compatible chess GUI (and the
//! project's own future native desktop UI) talks to the engine.
//!
//! A native desktop GUI (the chessboard, move history, evaluation bar,
//! hardware/memory configuration screen described in the project spec
//! Sections 3-4) is NOT IMPLEMENTED in Rust in this prototype — see
//! docs/ARCHITECTURE.md for why, and `ui-prototype/` at the project root
//! for a working (non-Rust) standalone demonstration of the intended board
//! look and interaction model.

pub mod uci;
