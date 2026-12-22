'use strict';

const { contextBridge, ipcRenderer } = require('electron');

// The renderer has no direct Node access. It talks to the main process
// through these small, purpose-built functions.
contextBridge.exposeInMainWorld('chessGW', {
  getEngineMove: (fen, depth, options) => ipcRenderer.invoke('engine:move', { fen, depth, options }),
  getBotMove: (fen, depth) => ipcRenderer.invoke('bot:move', { fen, depth }),
  getEngineStatus: () => ipcRenderer.invoke('engine:status'),
  copyText: (text) => ipcRenderer.invoke('clipboard:write', text),
  savePgn: (text, suggestedName) => ipcRenderer.invoke('pgn:save', { text, suggestedName }),
  autoSavePgn: (text, suggestedName) => ipcRenderer.invoke('pgn:auto', { text, suggestedName }),
});
