#!/usr/bin/env python3
"""
ChessGW GUI Server - Simple Flask server that bridges HTML UI to Rust engine.
Run with: python gui-server.py
"""

from flask import Flask, request, jsonify, send_from_directory
from flask_cors import CORS
import subprocess
import threading
import os
import sys

app = Flask(__name__)
CORS(app)
engine_process = None
engine_lock = threading.Lock()

def start_engine():
    """Start the Rust chess engine process."""
    global engine_process
    
    with engine_lock:
        if engine_process is not None:
            try:
                engine_process.terminate()
                engine_process.wait(timeout=2)
            except:
                pass
        
        engine_path = os.path.join(os.path.dirname(__file__), 'target', 'release', 'chessgw-engine')
        if not os.path.exists(engine_path):
            print(f"Engine not found at: {engine_path}")
            return False
        
        print(f"Starting engine: {engine_path}")
        engine_process = subprocess.Popen(
            [engine_path],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
            universal_newlines=True
        )
        
        # Initialize UCI
        print("Initializing UCI...")
        engine_process.stdin.write('uci\n')
        engine_process.stdin.flush()
        
        # Wait for uciok
        while True:
            line = engine_process.stdout.readline()
            if not line:
                print("Engine closed during init")
                return False
            print(f"Init: {line.strip()}")
            if 'uciok' in line:
                break
        
        engine_process.stdin.write('isready\n')
        engine_process.stdin.flush()
        
        # Wait for readyok
        while True:
            line = engine_process.stdout.readline()
            if not line:
                print("Engine closed during ready")
                return False
            print(f"Init: {line.strip()}")
            if 'readyok' in line:
                print("Engine ready")
                return True

def send_command(cmd):
    """Send a command to the engine without waiting for a response.
    Used for ucinewgame and position fen which produce no output."""
    with engine_lock:
        if engine_process is None or engine_process.poll() is not None:
            if not start_engine():
                return False
        print(f"Sending to engine: {cmd}")
        engine_process.stdin.write(cmd + '\n')
        engine_process.stdin.flush()
        return True

def send_to_engine(cmd):
    """Send a command to the engine and read until bestmove.
    Used for go depth N which produces bestmove output."""
    with engine_lock:
        if engine_process is None or engine_process.poll() is not None:
            if not start_engine():
                return None, "Failed to start engine"
        
        print(f"Sending to engine: {cmd}")
        engine_process.stdin.write(cmd + '\n')
        engine_process.stdin.flush()
        
        # Read all output until bestmove
        while True:
            line = engine_process.stdout.readline()
            if not line:
                return None, "Engine closed"
            
            line = line.strip()
            if line:
                print(f"Engine output: {line}")
            
            if line.startswith('bestmove'):
                parts = line.split()
                if len(parts) >= 2:
                    return parts[1], None
                return None, "Invalid bestmove format"

@app.route('/')
def index():
    """Serve the HTML UI."""
    return send_from_directory('ui-prototype', 'index.html')

@app.route('/api/move', methods=['POST', 'OPTIONS'])
def get_move():
    """Get best move from engine."""
    if request.method == 'OPTIONS':
        return '', 200
    
    data = request.get_json()
    if not data:
        return jsonify({'error': 'No JSON data'}), 400
    
    fen = data.get('fen', 'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1')
    depth = data.get('depth', 5)
    
    # Send position and go command
    send_command('ucinewgame')
    send_command(f'position fen {fen}')
    bestmove, error = send_to_engine(f'go depth {depth}')
    
    if error:
        return jsonify({'error': error}), 500
    
    print(f"Engine returned: {bestmove}")
    return jsonify({'bestmove': bestmove})

if __name__ == '__main__':
    print("Starting ChessGW GUI server on http://localhost:8082")
    
    # Start engine immediately
    start_engine()
    
    # Open browser
    import webbrowser
    import time
    threading.Thread(target=lambda: (time.sleep(1), webbrowser.open('http://localhost:8082')), daemon=True).start()
    
    app.run(host='0.0.0.0', port=8082, debug=False)
