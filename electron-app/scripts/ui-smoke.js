'use strict';

// Dev/verification helper: drives the ChessGW window through all three game
// modes, takes screenshots with Electron's capturePage(), checks PGN copying,
// and writes a summary. It is loaded only when CHESSGW_TEST_SCRIPT is set:
//
//   CHESSGW_TEST_SCRIPT=scripts/ui-smoke.js CHESSGW_CAPTURE_DIR=/tmp/shots npm start
//
// On a machine without a screen, run it under Xvfb (Linux).

const fs = require('fs');
const path = require('path');
const { clipboard } = require('electron');

module.exports = function smoke(app, win) {
  const outDir = process.env.CHESSGW_CAPTURE_DIR || path.join(__dirname, '..', 'screenshots');
  fs.mkdirSync(outDir, { recursive: true });

  const log = (...args) => console.log('[smoke]', ...args);
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const js = (code) => win.webContents.executeJavaScript(code, true);

  const shot = async (name) => {
    const img = await win.webContents.capturePage();
    const file = path.join(outDir, name);
    fs.writeFileSync(file, img.toPNG());
    log('captured', name, JSON.stringify(img.getSize()));
    return file;
  };

  const waitFor = async (code, timeoutMs, label) => {
    const t0 = Date.now();
    while (Date.now() - t0 < timeoutMs) {
      try {
        if (await js(code)) return true;
      } catch (_) {
        // page may still be loading
      }
      await sleep(250);
    }
    log('TIMEOUT waiting for', label);
    return false;
  };

  const setSlider = (id, value) => js(`(() => { const s = document.getElementById('${id}'); s.value = '${value}'; s.dispatchEvent(new Event('input', { bubbles: true })); return s.value; })()`);
  const clickSel = (sel) => js(`(() => { const el = document.querySelector(${JSON.stringify(sel)}); if (!el) return false; el.click(); return true; })()`);
  const text = (id) => js(`document.getElementById('${id}').textContent`);
  const moveCount = () => js(`document.querySelectorAll('#history .mv').length`);
  const gameOver = () => js(`document.getElementById('statusSub').textContent.startsWith('Game over')`);
  const statusText = () => js(`document.getElementById('statusLine').textContent`);
  const pgnText = () => js(`document.getElementById('pgnBox').textContent`);

  win.webContents.on('console-message', (_e, level, message) => {
    if (level >= 2) log('page console:', message);
  });

  win.webContents.once('did-finish-load', async () => {
    const summary = { startedAt: new Date().toISOString(), modes: {}, errors: [] };
    try {
      await js(`window.__errs = []; window.addEventListener('error', (e) => window.__errs.push(String(e.message))); window.addEventListener('unhandledrejection', (e) => window.__errs.push('unhandledrejection: ' + String(e.reason))); true`);

      await waitFor(`document.getElementById('engineBadge').textContent === 'ready'`, 10000, 'engine ready');
      log('engine badge:', await text('engineBadge'));
      await sleep(600);
      await shot('01-launch.png');

      // ---------- Self-play ----------
      await clickSel('.mode-card[data-mode="selfplay"]');
      await setSlider('depthSlider', 3);
      await setSlider('delaySlider', 150);
      await clickSel('#startBtn');
      await waitFor(`document.querySelectorAll('#history .mv').length >= 4`, 20000, 'selfplay first moves');
      await shot('02-selfplay-live.png');
      await waitFor(`document.querySelectorAll('#history .mv').length >= 20`, 30000, 'selfplay 20 plies');
      await sleep(1600);
      await shot('03-selfplay-midgame.png');
      const selfDone = await waitFor(`document.getElementById('statusSub').textContent.startsWith('Game over')`, 90000, 'selfplay game over');
      await sleep(400);
      await shot('04-selfplay-end.png');
      const selfPgn = await pgnText();
      const selfStatus = await statusText();
      fs.writeFileSync(path.join(outDir, 'selfplay.pgn'), selfPgn.trim() + '\n');
      let copiedOk = false;
      if ((await moveCount()) > 0) {
        await clickSel('#copyPgnBtn');
        await sleep(900);
        const clip = clipboard.readText();
        copiedOk = clip.trim() === selfPgn.trim();
        if (!copiedOk && clip.length > 0) {
          // Normalise line endings for comparison.
          copiedOk = clip.replace(/\r\n/g, '\n').trim() === selfPgn.replace(/\r\n/g, '\n').trim();
        }
      }
      summary.modes.selfplay = {
        finished: selfDone,
        status: selfStatus,
        plies: await moveCount(),
        pgnStartsWith: selfPgn.slice(0, 160),
        pgnEndsWith: selfPgn.slice(-80),
        copyPgnMatchedClipboard: copiedOk,
      };
      log('selfplay:', JSON.stringify({ finished: selfDone, status: selfStatus, plies: summary.modes.selfplay.plies, copiedOk }));

      // ---------- ChessGW vs ChessVox ----------
      await clickSel('#newGameBtn');
      await sleep(500);
      await clickSel('.mode-card[data-mode="bot"]');
      await setSlider('depthSlider', 3);
      await setSlider('delaySlider', 150);
      await clickSel('#startBtn');
      await waitFor(`document.querySelectorAll('#history .mv').length >= 4`, 30000, 'bot first moves');
      await sleep(700);
      await shot('05-bot-start.png');
      await waitFor(`document.querySelectorAll('#history .mv').length >= 14`, 45000, 'bot 14 plies');
      await sleep(1200);
      await shot('06-bot-midgame.png');
      await waitFor(`document.getElementById('statusSub').textContent.startsWith('Game over')`, 45000, 'bot game over');
      await sleep(400);
      await shot('07-bot-progress.png');
      const botPgn = await pgnText();
      const botStatus = await statusText();
      fs.writeFileSync(path.join(outDir, 'bot-game.pgn'), botPgn.trim() + '\n');
      summary.modes.bot = {
        status: botStatus,
        plies: await moveCount(),
        pgnStartsWith: botPgn.slice(0, 200),
        pgnEndsWith: botPgn.slice(-100),
      };
      log('bot:', JSON.stringify({ status: botStatus, plies: summary.modes.bot.plies }));

      // ---------- Human vs engine ----------
      await clickSel('#newGameBtn');
      await sleep(500);
      await clickSel('.mode-card[data-mode="human"]');
      await setSlider('depthSlider', 3);
      await clickSel('#startBtn');
      await sleep(700);
      const e2 = 12;
      const e4 = 28;
      await js(`document.querySelector('[data-square="${e2}"]').click(); document.querySelector('[data-square="${e4}"]').click(); true`);
      await sleep(300);
      const humanShot1 = await shot('08-human-after-e4.png');
      await waitFor(`document.querySelectorAll('#history .mv').length >= 2`, 20000, 'engine reply');
      await sleep(500);
      await shot('09-human-after-engine-reply.png');
      const humanStatus = await statusText();
      const humanPgn = await pgnText();
      const pliesBeforeUndo = await moveCount();
      await clickSel('#undoBtn');
      await sleep(400);
      const pliesAfterUndo = await moveCount();
      summary.modes.human = {
        firstShot: path.basename(humanShot1),
        statusAfterReply: humanStatus,
        pgnStartsWith: humanPgn.slice(0, 220),
        pliesBeforeUndo,
        pliesAfterUndo,
      };
      log('human:', JSON.stringify({ status: humanStatus, pliesBeforeUndo, pliesAfterUndo }));

      summary.errors = await js('window.__errs');
    } catch (err) {
      summary.errors.push('SMOKE FAILURE: ' + (err && err.stack ? err.stack : String(err)));
      log('FAILURE', err);
      try { await shot('99-failure.png'); } catch (_) {}
    } finally {
      summary.finishedAt = new Date().toISOString();
      fs.writeFileSync(path.join(outDir, 'summary.json'), JSON.stringify(summary, null, 2));
      log('SUMMARY', JSON.stringify(summary, null, 2));
      app.quit();
    }
  });
};
