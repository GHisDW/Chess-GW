'use strict';

// Manages the ChessGW Rust engine as a child process that speaks UCI over
// stdin/stdout. One search runs at a time; requests are queued.

const { spawn } = require('child_process');

class Engine {
  constructor(enginePath) {
    this.enginePath = enginePath;
    this.child = null;
    this.readyPromise = null;
    this.buf = '';
    this.pending = null;
    this.chain = Promise.resolve();
  }

  start() {
    if (this.readyPromise) return this.readyPromise;
    this.readyPromise = new Promise((resolve, reject) => {
      let started = false;
      let child;
      try {
        child = spawn(this.enginePath, [], { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
      } catch (err) {
        this.readyPromise = null;
        reject(new Error(`Cannot start engine at ${this.enginePath}: ${err.message}`));
        return;
      }
      this.child = child;
      this.buf = '';

      const fail = (err) => {
        if (!started) {
          this.readyPromise = null;
          reject(err);
        } else if (this.pending) {
          const p = this.pending;
          this.pending = null;
          clearTimeout(p.timer);
          p.reject(err);
        }
      };

      child.on('error', (err) => {
        this.child = null;
        this.readyPromise = null;
        fail(new Error(`Cannot start engine at ${this.enginePath}: ${err.message}`));
      });

      child.on('exit', (code, signal) => {
        if (this.child === child) this.child = null;
        this.readyPromise = null;
        fail(new Error(`Engine exited unexpectedly (${signal || 'code ' + code})`));
      });

      child.stderr.on('data', (chunk) => {
        process.stderr.write(`[engine] ${chunk.toString()}`);
      });

      child.stdout.on('data', (chunk) => {
        this.buf += chunk.toString();
        let idx;
        while ((idx = this.buf.indexOf('\n')) >= 0) {
          const line = this.buf.slice(0, idx).trim();
          this.buf = this.buf.slice(idx + 1);
          if (!line) continue;
          if (!started) {
            if (line === 'uciok') {
              child.stdin.write('isready\n');
            } else if (line === 'readyok') {
              started = true;
              resolve(true);
            }
          } else if (this.pending) {
            this.pending.onLine(line);
          }
        }
      });

      try {
        child.stdin.write('uci\n');
      } catch (err) {
        fail(err);
      }
    });
    return this.readyPromise;
  }

  requestMove(fen, depth, options) {
    const p = this.chain.catch(() => {}).then(() => this._move(fen, depth, options));
    this.chain = p.catch(() => {});
    return p;
  }

  async _move(fen, depth, options) {
    await this.start();
    const child = this.child;
    if (!child || !child.stdin || !child.stdin.writable) {
      throw new Error('Engine is not running');
    }
    const opts = options || {};
    const moveTimeMs = Math.max(0, Number(opts.movetime) || 0);

    return new Promise((resolve, reject) => {
      const info = { depth: 0, scoreCp: null, mateIn: null, pv: [], branches: [], plan: null, book: null, nodes: null, timeMs: null };
      let current;
      const finish = (err, result) => {
        if (this.pending !== current) return;
        this.pending = null;
        clearTimeout(timer);
        if (err) reject(err);
        else resolve(result);
      };
      const timer = setTimeout(() => {
        this.kill();
        finish(new Error('Engine search timed out'));
      }, Math.max(60000, moveTimeMs + 20000));

      current = {
        timer,
        reject,
        onLine: (line) => {
          if (line.startsWith('info string ')) {
            const s = line.slice('info string '.length);
            const plan = s.match(/^plan (offensive|defensive|balanced)/);
            if (plan) info.plan = plan[1];
            if (s.startsWith('book ')) info.book = s.slice(5).trim();
          } else if (line.startsWith('info ')) {
            const d = line.match(/\bdepth (\d+)/);
            const nd = d ? Number(d[1]) : info.depth;
            if (nd > info.depth) info.branches = [];
            if (d) info.depth = nd;
            const nn = line.match(/\bnodes (\d+)/);
            if (nn) info.nodes = Number(nn[1]);
            const tt = line.match(/\btime (\d+)/);
            if (tt) info.timeMs = Number(tt[1]);
            const cp = line.match(/\bscore cp (-?\d+)/);
            const mate = line.match(/\bscore mate (-?\d+)/);
            const pv = line.match(/\bpv (.+)$/);
            const mp = line.match(/\bmultipv (\d+)/);
            if (mp) {
              const idx = Number(mp[1]) - 1;
              info.branches[idx] = {
                rank: idx + 1,
                depth: info.depth,
                scoreCp: cp ? Number(cp[1]) : null,
                mateIn: mate ? Number(mate[1]) : null,
                pv: pv ? pv[1].trim().split(/\s+/) : [],
              };
              return;
            }
            if (cp) {
              info.scoreCp = Number(cp[1]);
              info.mateIn = null;
            } else if (mate) {
              info.mateIn = Number(mate[1]);
              info.scoreCp = null;
            }
            if (pv) info.pv = pv[1].trim().split(/\s+/);
          } else if (line.startsWith('bestmove')) {
            const parts = line.split(/\s+/);
            const best = parts[1];
            if (!best || best === '0000') {
              finish(new Error('Engine returned no move'));
              return;
            }
            finish(null, {
              bestmove: best,
              depth: info.depth || depth,
              scoreCp: info.scoreCp,
              mateIn: info.mateIn,
              pv: info.pv,
              branches: info.branches.filter(Boolean),
              plan: info.plan,
              book: info.book,
              nodes: info.nodes,
              timeMs: info.timeMs,
            });
          }
        },
      };
      this.pending = current;

      try {
        const setup = [];
        if (opts.multiPv != null) setup.push(`setoption name MultiPV value ${Math.max(1, Math.min(10, Number(opts.multiPv) || 5))}`);
        if (opts.bookVariety != null) setup.push(`setoption name BookVariety value ${Math.max(0, Math.min(200, Number(opts.bookVariety) || 0))}`);
        if (opts.ownBook != null) setup.push(`setoption name OwnBook value ${opts.ownBook ? 'true' : 'false'}`);
        if (opts.learning != null) setup.push(`setoption name Learning value ${opts.learning ? 'true' : 'false'}`);
        const go = `go depth ${depth}` + (moveTimeMs > 0 ? ` movetime ${Math.round(moveTimeMs)}` : '');
        child.stdin.write(`${setup.length ? setup.join('\n') + '\n' : ''}position fen ${fen}\n${go}\n`);
      } catch (err) {
        finish(err);
      }
    });
  }

  kill() {
    const child = this.child;
    this.child = null;
    this.readyPromise = null;
    if (this.pending) {
      const p = this.pending;
      this.pending = null;
      clearTimeout(p.timer);
      p.reject(new Error('Engine stopped'));
    }
    if (child) {
      try {
        if (child.stdin && child.stdin.writable) child.stdin.write('quit\n');
      } catch (_) {
        // ignore
      }
      try {
        child.kill();
      } catch (_) {
        // ignore
      }
    }
  }
}

module.exports = { Engine };
