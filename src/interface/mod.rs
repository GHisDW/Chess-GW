//! User-facing interfaces to the engine.
//!
//! `uci` is implemented and is how any UCI-compatible chess GUI talks to
//! the engine. The ChessGW desktop app in `electron-app/` is one such GUI:
//! it spawns `chessgw-engine` and exchanges UCI commands over stdin/stdout.

pub mod uci;
