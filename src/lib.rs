//! ChessGW engine library crate.
//!
//! Exposed as a library (in addition to the `chessgw-engine` binary) so
//! that integration tests under tests/ — and any future native GUI — can
//! use the chess/search/evaluation logic directly without going through
//! the UCI text protocol.

pub mod chess;
pub mod evaluation;
pub mod hardware;
pub mod interface;
pub mod knowledge;
pub mod learning;
pub mod memory;
pub mod opening_book;
pub mod search;
pub mod training;
