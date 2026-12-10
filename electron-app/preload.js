const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('chessGW', {
  requestMove: (fen, depth) => ipcRenderer.send('engine-move-request', { fen, depth }),
  onEngineMove: (callback) => ipcRenderer.on('engine-move', (event, move) => callback(move))
});
