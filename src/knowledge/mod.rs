//! Local chess knowledge libraries (openings, tactics, endgames).
//!
//! Each library is a small, versioned JSON file under data/ with a
//! documented schema (see docs/KNOWLEDGE_SCHEMA.md). This module loads and
//! validates entries; it deliberately does NOT claim these sample files are
//! a comprehensive chess knowledge base — they exist only to prove the
//! architecture (project spec, Section 6).

pub mod json;

use json::JsonValue;
use std::fmt;
use std::fs;

#[derive(Debug, Clone)]
pub struct OpeningEntry {
    pub name: String,
    pub eco: String,
    pub moves_uci: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TacticEntry {
    pub id: String,
    pub fen: String,
    pub theme: String,
    pub solution_uci: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct EndgameEntry {
    pub id: String,
    pub fen: String,
    pub category: String,
    pub description: String,
}

#[derive(Debug)]
pub enum KnowledgeError {
    Io(String),
    Parse(String),
    Schema(String),
}

impl fmt::Display for KnowledgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KnowledgeError::Io(e) => write!(f, "I/O error: {e}"),
            KnowledgeError::Parse(e) => write!(f, "parse error: {e}"),
            KnowledgeError::Schema(e) => write!(f, "schema error: {e}"),
        }
    }
}

fn load_json_file(path: &str) -> Result<JsonValue, KnowledgeError> {
    let contents = fs::read_to_string(path).map_err(|e| KnowledgeError::Io(format!("{path}: {e}")))?;
    json::parse(&contents).map_err(|e| KnowledgeError::Parse(format!("{path}: {e}")))
}

fn require_string(obj: &JsonValue, key: &str, context: &str) -> Result<String, KnowledgeError> {
    obj.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| KnowledgeError::Schema(format!("{context}: missing required string field '{key}'")))
}

fn require_string_array(obj: &JsonValue, key: &str, context: &str) -> Result<Vec<String>, KnowledgeError> {
    let arr = obj
        .get(key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| KnowledgeError::Schema(format!("{context}: missing required array field '{key}'")))?;
    arr.iter()
        .map(|v| {
            v.as_str()
                .map(|s| s.to_string())
                .ok_or_else(|| KnowledgeError::Schema(format!("{context}: '{key}' must contain only strings")))
        })
        .collect()
}

fn require_version(root: &JsonValue, path: &str) -> Result<(), KnowledgeError> {
    match root.get("schema_version").and_then(|v| v.as_f64()) {
        Some(_) => Ok(()),
        None => Err(KnowledgeError::Schema(format!("{path}: missing required top-level 'schema_version' field"))),
    }
}

pub fn load_openings(path: &str) -> Result<Vec<OpeningEntry>, KnowledgeError> {
    let root = load_json_file(path)?;
    require_version(&root, path)?;
    let entries = root
        .get("openings")
        .and_then(|v| v.as_array())
        .ok_or_else(|| KnowledgeError::Schema(format!("{path}: missing top-level 'openings' array")))?;
    entries
        .iter()
        .map(|e| {
            Ok(OpeningEntry {
                name: require_string(e, "name", path)?,
                eco: require_string(e, "eco", path)?,
                moves_uci: require_string_array(e, "moves_uci", path)?,
            })
        })
        .collect()
}

pub fn load_tactics(path: &str) -> Result<Vec<TacticEntry>, KnowledgeError> {
    let root = load_json_file(path)?;
    require_version(&root, path)?;
    let entries = root
        .get("tactics")
        .and_then(|v| v.as_array())
        .ok_or_else(|| KnowledgeError::Schema(format!("{path}: missing top-level 'tactics' array")))?;
    entries
        .iter()
        .map(|e| {
            Ok(TacticEntry {
                id: require_string(e, "id", path)?,
                fen: require_string(e, "fen", path)?,
                theme: require_string(e, "theme", path)?,
                solution_uci: require_string_array(e, "solution_uci", path)?,
            })
        })
        .collect()
}

pub fn load_endgames(path: &str) -> Result<Vec<EndgameEntry>, KnowledgeError> {
    let root = load_json_file(path)?;
    require_version(&root, path)?;
    let entries = root
        .get("endgames")
        .and_then(|v| v.as_array())
        .ok_or_else(|| KnowledgeError::Schema(format!("{path}: missing top-level 'endgames' array")))?;
    entries
        .iter()
        .map(|e| {
            Ok(EndgameEntry {
                id: require_string(e, "id", path)?,
                fen: require_string(e, "fen", path)?,
                category: require_string(e, "category", path)?,
                description: require_string(e, "description", path)?,
            })
        })
        .collect()
}
