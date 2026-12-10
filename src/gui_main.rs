//! ChessGW GUI server - bridges HTML UI to Rust engine via UCI.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::{Command, Stdio, Child};
use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Mutex};
use std::thread;
use tiny_http::{Server, Response, StatusCode, Method};

struct EngineProcess {
    #[allow(dead_code)]
    child: Child,
    reader: BufReader<std::process::ChildStdout>,
    writer: std::process::ChildStdin,
}

impl EngineProcess {
    fn new() -> Result<Self, String> {
        // Get the directory of the current executable and find the engine
        let mut exe_path = std::env::current_exe()
            .map_err(|e| format!("Failed to get current exe: {}", e))?;
        exe_path.pop(); // Remove the gui exe name
        exe_path.push(if cfg!(windows) { "chessgw-engine.exe" } else { "chessgw-engine" });

        let exe_path_str = exe_path.to_str().ok_or("Invalid path")?;

        let mut child = Command::new(exe_path_str)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to spawn engine {}: {}", exe_path_str, e))?;

        let reader = BufReader::new(
            child.stdout.take().ok_or("Failed to get stdout")?
        );
        let writer = child.stdin.take().ok_or("Failed to get stdin")?;

        // Initialize UCI
        let mut process = Self { child, reader, writer };
        println!("Sending uci command...");
        process.send_command("uci")?;
        
        // Read all uci output until readyok
        let start = std::time::Instant::now();
        loop {
            if start.elapsed().as_millis() > 10000 {
                return Err("UCI init timeout".to_string());
            }
            let mut line = String::new();
            if process.reader.read_line(&mut line).is_err() {
                break;
            }
            let line = line.trim();
            if !line.is_empty() {
                println!("UCI init: {}", line);
            }
            if line == "uciok" {
                break;
            }
        }
        
        process.send_command("isready")?;
        let ready = process.read_until("readyok", 5000)?;
        println!("Engine ready: {}", ready);

        Ok(process)
    }

    fn send_command(&mut self, cmd: &str) -> Result<(), String> {
        writeln!(self.writer, "{}", cmd).map_err(|e| format!("Failed to write: {}", e))?;
        self.writer.flush().map_err(|e| format!("Failed to flush: {}", e))?;
        Ok(())
    }

    fn read_until(&mut self, prefix: &str, timeout_ms: u64) -> Result<String, String> {
        let start = std::time::Instant::now();
        loop {
            if start.elapsed().as_millis() > timeout_ms as u128 {
                return Err(format!("Timeout waiting for '{}'", prefix));
            }
            
            let mut line = String::new();
            match self.reader.read_line(&mut line) {
                Ok(0) => return Err("Engine closed connection".to_string()),
                Ok(_) => {
                    let line = line.trim();
                    if !line.is_empty() {
                        println!("Engine output: {}", line);
                    }
                    if line.starts_with(prefix) {
                        return Ok(line.to_string());
                    }
                }
                Err(e) => return Err(format!("Failed to read: {}", e)),
            }
        }
    }

    fn get_best_move(&mut self, fen: &str, depth: u32) -> Result<String, String> {
        self.send_command("ucinewgame")?;
        self.send_command(&format!("position fen {}", fen))?;
        self.send_command(&format!("go depth {}", depth))?;
        
        let response = self.read_until("bestmove", 30000)?; // 30 second timeout
        let parts: Vec<&str> = response.split_whitespace().collect();
        if parts.len() >= 2 {
            Ok(parts[1].to_string())
        } else {
            Err("No bestmove found".to_string())
        }
    }
}

fn main() {
    println!("Starting ChessGW GUI server on http://localhost:8080");
    println!("The engine will start automatically when you make a move.");

    let server = match Server::http("0.0.0.0:8080") {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Failed to start server: {}", e);
            return;
        }
    };

    let engine = Arc::new(Mutex::new(None));

    // Open browser after a short delay
    let _ = thread::spawn(|| {
        thread::sleep(std::time::Duration::from_secs(1));
        let _ = if cfg!(windows) {
            Command::new("cmd").args(["/C", "start", "http://localhost:8080"]).spawn()
        } else if cfg!(target_os = "macos") {
            Command::new("open").arg("http://localhost:8080").spawn()
        } else {
            Command::new("xdg-open").arg("http://localhost:8080").spawn()
        };
    });

    let html_content = include_str!("../ui-prototype/index.html");

    for mut request in server.incoming_requests() {
        let url = request.url().to_string();
        let method = request.method();

        match (method, url.as_str()) {
            (Method::Get, "/") => {
                let response = Response::from_string(html_content)
                    .with_status_code(StatusCode(200))
                    .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap());
                let _ = request.respond(response);
            }
            (Method::Post, "/api/move") => {
                let mut body = String::new();
                let reader = request.as_reader();
                let _ = reader.read_to_string(&mut body);
                println!("Received move request: {}", body);
                
                // Parse JSON: {"fen": "...", "depth": 5}
                let fen = body.find("\"fen\":")
                    .and_then(|pos| {
                        let start = body[pos + 6..].find('"')
                            .map(|o| pos + 6 + o + 1)?;
                        let end = body[start..].find('"')
                            .map(|e| start + e)?;
                        Some(body[start..end].to_string())
                    })
                    .unwrap_or_else(|| "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_string());
                
                let depth = body.find("\"depth\":")
                    .and_then(|pos| {
                        let start = pos + 8;
                        let end = body[start..].find('}')
                            .or_else(|| body[start..].find(','))
                            .unwrap_or(body.len() - pos - 8);
                        body[start..start + end].parse().ok()
                    })
                    .unwrap_or(5);

                // Ensure engine is running
                if engine.lock().unwrap().is_none() {
                    println!("Starting engine...");
                    match EngineProcess::new() {
                        Ok(e) => {
                            *engine.lock().unwrap() = Some(e);
                            println!("Engine started successfully");
                        }
                        Err(e) => {
                            println!("Engine start failed: {}", e);
                            let response = Response::from_string(format!("{{\"error\": \"{}\"}}", e))
                                .with_status_code(StatusCode(500))
                                .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap());
                            let _ = request.respond(response);
                            continue;
                        }
                    }
                }

                let best_move = {
                    let mut eng = engine.lock().unwrap();
                    if let Some(ref mut e) = *eng {
                        println!("Getting best move for fen: {}, depth: {}", fen, depth);
                        match e.get_best_move(&fen, depth) {
                            Ok(mv) => {
                                println!("Engine returned: {}", mv);
                                Ok(mv)
                            }
                            Err(e) => {
                                println!("Engine error: {}", e);
                                Err(e)
                            }
                        }
                    } else {
                        Err("Engine not initialized".to_string())
                    }
                };

                let json = match best_move {
                    Ok(mv) => format!("{{\"bestmove\": \"{}\"}}", mv),
                    Err(e) => format!("{{\"error\": \"{}\"}}", e),
                };

                let response = Response::from_string(json)
                    .with_status_code(StatusCode(200))
                    .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap());
                let _ = request.respond(response);
            }
            _ => {
                let response = Response::from_string("Not Found")
                    .with_status_code(StatusCode(404));
                let _ = request.respond(response);
            }
        }
    }
}

