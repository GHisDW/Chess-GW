'use strict';

const { app, BrowserWindow, ipcMain, dialog, clipboard } = require('electron');
const fs = require('fs');
const path = require('path');
const { Engine } = require('./engine');
const { fetchBestMove } = require('./chessvox');

const ENGINE_NAME = process.platform === 'win32' ? 'chessgw-engine.exe' : 'chessgw-engine';

let mainWindow = null;
let engine = null;

function resolveEnginePath() {
  if (process.env.CHESSGW_ENGINE) return process.env.CHESSGW_ENGINE;
  if (app.isPackaged) return path.join(process.resourcesPath, 'engine', ENGINE_NAME);
  return path.join(__dirname, '..', 'target', 'release', ENGINE_NAME);
}

function createWindow() {
  mainWindow = new BrowserWindow({
    width: 1060,
    height: 820,
    minWidth: 900,
    minHeight: 680,
    show: false,
    backgroundColor: '#15171c',
    title: 'ChessGW',
    autoHideMenuBar: true,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
    },
  });

  mainWindow.once('ready-to-show', () => mainWindow.show());
  mainWindow.loadFile(path.join(__dirname, 'index.html'));

  mainWindow.on('closed', () => {
    mainWindow = null;
  });
}

function registerIpc() {
  ipcMain.handle('engine:move', async (_event, args) => {
    const fen = args && typeof args.fen === 'string' ? args.fen.trim() : '';
    if (!fen) throw new Error('Missing board position (FEN)');
    const depth = Math.max(1, Math.min(64, Number(args && args.depth) || 6));
    const options = args && args.options && typeof args.options === 'object' ? args.options : undefined;
    return engine.requestMove(fen, depth, options);
  });

  ipcMain.handle('bot:move', async (_event, args) => {
    const fen = args && typeof args.fen === 'string' ? args.fen.trim() : '';
    if (!fen) throw new Error('Missing board position (FEN)');
    const depth = Math.max(1, Math.min(16, Number(args && args.depth) || 8));
    return fetchBestMove(fen, depth);
  });

  ipcMain.handle('engine:status', async () => {
    const enginePath = resolveEnginePath();
    try {
      await engine.start();
      return { ok: true, path: enginePath };
    } catch (err) {
      return { ok: false, path: enginePath, error: String(err.message || err) };
    }
  });

  ipcMain.handle('clipboard:write', (_event, text) => {
    clipboard.writeText(String(text == null ? '' : text));
    return true;
  });

  ipcMain.handle('pgn:save', async (_event, args) => {
    const text = String((args && args.text) || '');
    const suggested = String((args && args.suggestedName) || 'chessgw-game.pgn');
    const result = await dialog.showSaveDialog(mainWindow, {
      title: 'Save PGN',
      defaultPath: suggested,
      filters: [{ name: 'PGN chess game', extensions: ['pgn'] }],
    });
    if (result.canceled || !result.filePath) return { saved: false };
    await fs.promises.writeFile(result.filePath, text, 'utf8');
    return { saved: true, path: result.filePath };
  });

  // Save every finished game automatically so it can be reviewed and
  // learned from later. The games folder lives under the app's user data.
  ipcMain.handle('pgn:auto', async (_event, args) => {
    const text = String((args && args.text) || '');
    const name = path.basename(String((args && args.suggestedName) || 'chessgw-game.pgn'));
    const dir = path.join(app.getPath('userData'), 'games');
    try {
      await fs.promises.mkdir(dir, { recursive: true });
      const file = path.join(dir, name);
      await fs.promises.writeFile(file, text, 'utf8');
      return { saved: true, path: file };
    } catch (err) {
      return { saved: false, error: String(err.message || err) };
    }
  });
}

app.whenReady().then(() => {
  engine = new Engine(resolveEnginePath());
  registerIpc();
  createWindow();

  // Warm up the engine so the first move is fast. A missing engine is
  // reported in the UI, not as a crash.
  engine.start().catch((err) => {
    console.error('[engine]', err.message);
  });

  // Optional automation hook used by scripts/ui-smoke.js for live
  // screenshots. It does nothing unless the env var is set.
  if (process.env.CHESSGW_TEST_SCRIPT) {
    const hookPath = path.resolve(process.env.CHESSGW_TEST_SCRIPT);
    require(hookPath)(app, mainWindow);
  }

  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) createWindow();
  });
});

app.on('window-all-closed', () => {
  if (engine) engine.kill();
  if (process.platform !== 'darwin') app.quit();
});

app.on('before-quit', () => {
  if (engine) engine.kill();
});
