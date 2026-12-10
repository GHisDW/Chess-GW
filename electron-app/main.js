const { app, BrowserWindow, ipcMain } = require('electron');
const path = require('path');
const { spawn } = require('child_process');

let mainWindow;
let engineProcess = null;

function createWindow() {
  mainWindow = new BrowserWindow({
    width: 1000,
    height: 750,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false
    },
    title: 'ChessGW - Offline Chess Engine'
  });

  mainWindow.loadFile(path.join(__dirname, 'index.html'));
}

function startEngine() {
  if (engineProcess) {
    engineProcess.kill();
  }

  const enginePath = path.join(__dirname, '../target/release/chessgw-engine.exe');
  
  console.log('Starting engine:', enginePath);
  
  try {
    engineProcess = spawn(enginePath, [], {
      stdio: ['pipe', 'pipe', 'pipe']
    });

    let buffer = '';

    engineProcess.stdout.on('data', (data) => {
      buffer += data.toString();
      const lines = buffer.split('\n');
      buffer = lines.pop();

      for (const line of lines) {
        const trimmed = line.trim();
        if (!trimmed) continue;
        
        console.log('Engine:', trimmed);
        
        if (trimmed.startsWith('bestmove')) {
          const parts = trimmed.split(/\s+/);
          const bestmove = parts[1];
          if (bestmove && mainWindow) {
            mainWindow.webContents.send('engine-move', bestmove);
          }
        }
      }
    });

    engineProcess.stderr.on('data', (data) => {
      console.error('Engine stderr:', data.toString());
    });

    engineProcess.on('close', (code) => {
      console.log('Engine exited with code:', code);
      engineProcess = null;
    });

    // Initialize UCI
    engineProcess.stdin.write('uci\n');
    engineProcess.stdin.write('isready\n');
  } catch (e) {
    console.error('Failed to start engine:', e);
  }
}

function sendCommand(cmd) {
  if (engineProcess && engineProcess.stdin.writable) {
    console.log('Sending to engine:', cmd);
    engineProcess.stdin.write(cmd + '\n');
  }
}

app.on('ready', () => {
  console.log('App ready');
  createWindow();
  startEngine();
});

app.on('activate', () => {
  if (BrowserWindow.getAllWindows().length === 0) {
    createWindow();
  }
});

app.on('window-all-closed', () => {
  if (process.platform !== 'darwin') {
    if (engineProcess) {
      engineProcess.kill();
    }
    app.quit();
  }
});

ipcMain.on('engine-move-request', (event, { fen, depth }) => {
  console.log('Move request:', fen, depth);
  sendCommand('ucinewgame');
  sendCommand(`position fen ${fen}`);
  sendCommand(`go depth ${depth}`);
});
