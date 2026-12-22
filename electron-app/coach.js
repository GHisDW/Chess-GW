'use strict';

/* =========================================================================
 * Coach Gambit - the ChessGW mascot.
 *
 * The coach turns a chess move and the board position into short, friendly
 * sentences. All lines are predefined templates filled with facts from the
 * position (piece names, squares, threats, checks, evaluation). There is no
 * AI service and no network call: it works offline with the engine.
 * ========================================================================= */

(function () {
  const VAL = { P: 100, N: 320, B: 330, R: 500, Q: 900, K: 0 };
  const NAME = { P: 'pawn', N: 'knight', B: 'bishop', R: 'rook', Q: 'queen', K: 'king' };
  const NAMES = { P: 'pawns', N: 'knights', B: 'bishops', R: 'rooks', Q: 'queens', K: 'kings' };
  const FILES = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'];
  const CENTER = new Set([27, 28, 35, 36]);             // d4, e4, d5, e5
  const WIDE_CENTER = new Set([18, 19, 20, 21, 26, 29, 34, 37, 42, 43, 44, 45]);

  const fOf = (s) => s % 8;
  const rOf = (s) => Math.floor(s / 8);
  const sqName = (s) => FILES[fOf(s)] + (rOf(s) + 1);
  const other = (c) => (c === 'w' ? 'b' : 'w');

  function pieceWord(p) { return NAME[p.type] || 'piece'; }
  function pieceWords(p) { return NAMES[p.type] || 'pieces'; }
  function pick(list, seed) {
    if (!list.length) return '';
    const n = Math.abs(Number(seed) || 0);
    return list[n % list.length];
  }

  function attacksSquare(state, from, to) {
    if (from === to) return false;
    const p = state.squares[from];
    if (!p) return false;
    const ff = fOf(from), fr = rOf(from), tf = fOf(to), tr = rOf(to);
    const df = tf - ff, dr = tr - fr;
    if (p.type === 'P') {
      const dir = p.color === 'w' ? 1 : -1;
      return dr === dir && Math.abs(df) === 1;
    }
    if (p.type === 'N') return (Math.abs(df) === 1 && Math.abs(dr) === 2) || (Math.abs(df) === 2 && Math.abs(dr) === 1);
    if (p.type === 'K') return Math.abs(df) <= 1 && Math.abs(dr) <= 1;
    const diagonal = Math.abs(df) === Math.abs(dr) && df !== 0;
    const straight = (df === 0) !== (dr === 0);
    if (p.type === 'B' && !diagonal) return false;
    if (p.type === 'R' && !straight) return false;
    if (p.type === 'Q' && !diagonal && !straight) return false;
    const sf = Math.sign(df), sr = Math.sign(dr);
    let f = ff + sf, r = fr + sr;
    while (f !== tf || r !== tr) {
      if (state.squares[r * 8 + f]) return false;
      f += sf; r += sr;
    }
    return true;
  }

  function attackersOf(state, target, byColor) {
    const out = [];
    for (let s = 0; s < 64; s++) {
      const p = state.squares[s];
      if (p && p.color === byColor && attacksSquare(state, s, target)) out.push({ sq: s, piece: p });
    }
    return out;
  }

  function leastAttacker(state, target, byColor) {
    const list = attackersOf(state, target, byColor);
    if (!list.length) return null;
    list.sort((a, b) => VAL[a.piece.type] - VAL[b.piece.type]);
    return list[0];
  }

  /* Pieces of `byColor` that the other side can win right now. */
  function winningThreats(state, byColor) {
    const opponent = other(byColor);
    const out = [];
    for (let s = 0; s < 64; s++) {
      const victim = state.squares[s];
      if (!victim || victim.color !== opponent || victim.type === 'K') continue;
      const attacker = leastAttacker(state, s, byColor);
      if (!attacker) continue;
      const defended = attackersOf(state, s, opponent).length > 0;
      const av = VAL[attacker.piece.type], vv = VAL[victim.type];
      const good = av < vv || !defended;
      // A pawn attacking a defended pawn is not a real threat.
      if (!good || (vv <= 100 && defended)) continue;
      out.push({ sq: s, piece: victim, attackerSq: attacker.sq, attacker: attacker.piece, defended, value: vv - av });
    }
    out.sort((a, b) => b.value - a.value);
    return out;
  }

  function hangingPieces(state, color) {
    const opponent = other(color);
    const out = [];
    for (let s = 0; s < 64; s++) {
      const victim = state.squares[s];
      if (!victim || victim.color !== color || victim.type === 'K') continue;
      const attacker = leastAttacker(state, s, opponent);
      if (!attacker) continue;
      const defended = attackersOf(state, s, color).length > 0;
      if (!defended || VAL[attacker.piece.type] < VAL[victim.type]) {
        out.push({ sq: s, piece: victim, attackerSq: attacker.sq, attacker: attacker.piece, defended });
      }
    }
    out.sort((a, b) => VAL[b.piece.type] - VAL[a.piece.type]);
    return out;
  }

  function legalMovesFor(state, color) {
    const copy = Object.assign({}, state, { turn: color });
    return window.legalMoves(copy);
  }

  function checkMoveExists(state, color) {
    const moves = legalMovesFor(state, color);
    for (const mv of moves) {
      const next = window.applyMove(state, mv);
      if (window.inCheck(next, next.turn)) return true;
    }
    return false;
  }

  function detectOpening(history) {
    const sans = history.map((h) => h.san || '');
    const key = sans.slice(0, 6).join(' ');
    const starts = (prefix) => key.startsWith(prefix);
    if (starts('e4 e5 Nf3 Nc6 Bc4')) return 'Italian Game';
    if (starts('e4 e5 Nf3 Nc6 Bb5')) return 'Ruy Lopez';
    if (starts('e4 e5 Nf3 Nc6 d4')) return 'Scotch Game';
    if (starts('e4 e5 Nf3 Nf6')) return 'Petrov Defence';
    if (starts('e4 e5 f4')) return "King's Gambit";
    if (starts('e4 e5 Nc3')) return 'Vienna Game';
    if (starts('e4 e5')) return 'Open Game';
    if (starts('e4 c5 Nf3 d6 d4')) return 'Sicilian Defence';
    if (starts('e4 c5 c3')) return 'Sicilian Alapin';
    if (starts('e4 c5')) return 'Sicilian Defence';
    if (starts('e4 e6')) return 'French Defence';
    if (starts('e4 c6')) return 'Caro-Kann Defence';
    if (starts('e4 d5')) return 'Scandinavian Defence';
    if (starts('e4 d6')) return 'Pirc Defence';
    if (starts('e4 g6')) return 'Modern Defence';
    if (starts('e4 Nf6')) return 'Alekhine Defence';
    if (starts('d4 d5 c4 e6')) return "Queen's Gambit Declined";
    if (starts('d4 d5 c4 c6')) return 'Slav Defence';
    if (starts('d4 d5 c4 dxc4')) return "Queen's Gambit Accepted";
    if (starts('d4 d5 Bf4')) return 'London System';
    if (starts('d4 d5')) return 'Closed Game';
    if (starts('d4 Nf6 c4 g6')) return "King's Indian Defence";
    if (starts('d4 Nf6 c4 e6 Nc3 Bb4')) return 'Nimzo-Indian Defence';
    if (starts('d4 Nf6 c4 e6')) return 'Indian Defence';
    if (starts('d4 Nf6 c4 c5')) return 'Benoni Defence';
    if (starts('d4 Nf6 Bg5')) return 'Trompowsky Attack';
    if (starts('d4 f5')) return 'Dutch Defence';
    if (starts('c4')) return 'English Opening';
    if (starts('Nf3')) return 'Reti Opening';
    return '';
  }

  function moodFromEval(cp, mate, fallback) {
    if (mate !== null && mate !== undefined) return mate > 0 ? 'proud' : 'worried';
    if (cp === null || cp === undefined) return fallback || 'focused';
    if (cp >= 200) return 'happy';
    if (cp >= 60) return 'confident';
    if (cp <= -250) return 'sad';
    if (cp <= -70) return 'worried';
    return 'focused';
  }

  function evalSentence(cp, mate) {
    if (mate !== null && mate !== undefined) {
      if (mate > 0) return 'I see a forced mate in ' + mate + '.';
      return 'I see a forced mate against me in ' + Math.abs(mate) + '.';
    }
    if (cp === null || cp === undefined) return '';
    if (cp >= 400) return 'My evaluation says I am winning.';
    if (cp >= 150) return 'My evaluation says I have a clear edge.';
    if (cp >= 50) return 'My evaluation says I am a little better.';
    if (cp <= -400) return 'My evaluation says I am in deep trouble.';
    if (cp <= -150) return 'My evaluation says I am under pressure.';
    if (cp <= -50) return 'My evaluation says I am a little worse.';
    return 'My evaluation says the game is about equal.';
  }

  function planSentence(plan, mood) {
    if (plan === 'offensive') return mood === 'worried'
      ? 'My plan is to attack, but I must watch my own king first.'
      : 'My plan is to attack and keep making threats.';
    if (plan === 'defensive') return 'My plan is to defend and make my position safe.';
    if (plan === 'balanced') return 'My plan is to stay balanced and wait for a mistake.';
    return '';
  }

  function threatSentence(threats) {
    if (!threats.length) return '';
    const t = threats[0];
    const victim = pieceWord(t.piece);
    if (threats.length >= 2) {
      return 'I attack your ' + victim + ' on ' + sqName(t.sq) + ' and your ' +
        pieceWord(threats[1].piece) + ' on ' + sqName(threats[1].sq) + ' at the same time.';
    }
    const pawnNote = !t.defended ? ' It has no defender.' : '';
    return 'I now threaten your ' + victim + ' on ' + sqName(t.sq) + '.' + pawnNote;
  }

  function moveFacts(prev, mv, next) {
    const piece = prev.squares[mv.from];
    const mover = piece.color;
    const isEp = mv.flag === 'ep';
    const victim = isEp ? prev.squares[(rOf(mv.from) * 8) + fOf(mv.to)] : prev.squares[mv.to];
    const captured = victim && victim.color !== mover ? victim : null;
    const isCapture = !!captured || mv.flag === 'capture' || mv.flag === 'promo-capture' || isEp;
    const isCastle = mv.flag === 'castle-k' || mv.flag === 'castle-q';
    const isPromo = !!mv.promo;
    const givesCheck = window.inCheck(next, next.turn);
    let isMate = false;
    try { isMate = window.gameStatus(next).status === 'checkmate'; } catch (_) { isMate = false; }
    return { piece, mover, victim: captured, isCapture, isCastle, isPromo, givesCheck, isMate };
  }

  function reasonLines(prev, mv, next, f, san) {
    const lines = [];
    const mover = f.mover;
    const piece = f.piece;
    const beforeHanging = hangingPieces(prev, mover).some((h) => h.sq === mv.from);

    if (f.isMate) {
      lines.push('Checkmate! The king has no legal escape. That is a clean finish.');
    } else if (f.isPromo) {
      lines.push('I promote my pawn to a ' + NAME[mv.promo.toLowerCase()] + '. That gives me a brand new strong piece.');
    } else if (f.isCastle) {
      lines.push(mv.flag === 'castle-k'
        ? 'I castle short. My king goes to safety and my rook joins the center.'
        : 'I castle long. My king goes to safety and my rook takes the open file.');
    } else if (f.isCapture) {
      const victim = f.victim ? pieceWord(f.victim) : 'piece';
      const attackerValue = VAL[piece.type], victimValue = f.victim ? VAL[f.victim.type] : 100;
      if (victimValue > attackerValue) {
        lines.push('I take your ' + victim + ' with my ' + pieceWord(piece) + '. I win material.');
      } else if (victimValue === attackerValue) {
        lines.push('I trade my ' + pieceWord(piece) + ' for your ' + victim + '. The exchange is even.');
      } else {
        lines.push('I take your ' + victim + ' with my ' + pieceWord(piece) + '. It opens the position for my pieces.');
      }
    } else if (f.givesCheck) {
      lines.push('I give check with my ' + pieceWord(piece) + '. Your king must answer it right now.');
    } else if (beforeHanging) {
      lines.push('My ' + pieceWord(piece) + ' was under attack, so I move it to safety.');
    } else if (piece.type === 'P') {
      if (CENTER.has(mv.to)) {
        lines.push('I take the center with my pawn. This gives my pieces more room.');
      } else if (rOf(mv.to) === (mover === 'w' ? 1 : 6)) {
        lines.push('I move this pawn one step to open lines for my pieces.');
      } else {
        lines.push('I push my pawn to ' + sqName(mv.to) + ' to gain space and hold the square.');
      }
    } else if ((piece.type === 'N' || piece.type === 'B') && rOf(mv.from) === (mover === 'w' ? 0 : 7)) {
      lines.push('I bring my ' + pieceWord(piece) + ' out. It controls more squares and gets ready to attack.');
    } else if (piece.type === 'N' && (CENTER.has(mv.to) || WIDE_CENTER.has(mv.to))) {
      lines.push('I put my knight on a strong central square. From here it can attack many squares.');
    } else if (piece.type === 'R') {
      lines.push('I move my rook to ' + sqName(mv.to) + ' to use an open line.');
    } else if (piece.type === 'Q') {
      lines.push('I bring my queen to ' + sqName(mv.to) + ' to make threats.');
    } else if (piece.type === 'K') {
      lines.push('I move my king to ' + sqName(mv.to) + ' to make it safer.');
    } else {
      lines.push('I play ' + san + '. I improve the position of my ' + pieceWord(piece) + '.');
    }

    // Add concrete facts about what the move does next.
    if (f.givesCheck && !f.isMate) {
      lines.push('The check forces a reply, so I keep the initiative.');
    }
    const threatsAfter = winningThreats(next, mover);
    const threatsBefore = winningThreats(prev, mover);
    const fresh = threatsAfter.filter((t) => !threatsBefore.some((b) => b.sq === t.sq));
    const showThreats = fresh.length ? fresh : threatsAfter;
    if (showThreats.length && !f.isMate) {
      lines.push(threatSentence(showThreats));
    }
    const hangingAfter = hangingPieces(next, mover);
    if (hangingAfter.length && !f.isMate) {
      const h = hangingAfter[0];
      lines.push('Careful: my ' + pieceWord(h.piece) + ' on ' + sqName(h.sq) + ' is under attack.');
    }
    return { lines, threats: threatSentence(showThreats) };
  }

  function openingNote(history, book) {
    const ply = history.length;
    if (ply > 12) return '';
    const fromBook = book ? String(book).split('|')[0].trim() : '';
    const fromMoves = detectOpening(history);
    const name = fromMoves || fromBook;
    if (!name) return '';
    return 'We are in the ' + name + ' opening.';
  }

  function expectedReply(next, pv) {
    if (!pv || pv.length < 2) return '';
    try {
      const mv = window.uciToMove(next, pv[1]);
      if (!mv) return '';
      const san = window.moveToSan(next, mv);
      return 'I expect you to answer with ' + san + '.';
    } catch (_) {
      return '';
    }
  }

  /* ---------- Public: engine / own move ---------- */
  function onEngineMove(prev, mv, next, info, ctx) {
    ctx = ctx || {};
    const san = ctx.san || (info && info.pv && info.pv[0]) || 'my move';
    const engineColor = ctx.engineColor || ctx.moverColor || prev.turn;
    const f = moveFacts(prev, mv, next);
    const { lines, threats } = reasonLines(prev, mv, next, f, san);

    // Engine scores arrive from the side to move, and here the side to move is
    // always the engine that just moved. So no sign change is needed.
    const cp = info ? (info.scoreCp ?? null) : null;
    const mate = info ? (info.mateIn ?? null) : null;
    let mood = moodFromEval(cp === null ? null : cp, mate, f.givesCheck ? 'focused' : 'confident');
    if (f.isMate) mood = 'proud';
    if (f.givesCheck && mood === 'confident') mood = 'focused';

    const opening = openingNote(next.history, ctx.book);
    const plan = planSentence(ctx.plan, mood);
    const reply = expectedReply(next, info && info.pv);
    const evalLine = evalSentence(cp, mate);

    // Keep the spoken line short: 2-3 sentences.
    const speechParts = [];
    if (f.isMate) {
      speechParts.push('Checkmate! ' + san + ' ends the game.');
    } else {
      speechParts.push('I played ' + san + '.');
      speechParts.push(lines[0]);
    }
    if (threats && !f.isMate) speechParts.push(threats);
    else if (reply && !f.isMate) speechParts.push(reply);
    else if (evalLine && !f.isMate) speechParts.push(evalLine);

    const notes = [];
    for (const l of lines.slice(0, 4)) notes.push(l);
    if (reply) notes.push(reply);
    if (opening) notes.push(opening);
    if (plan) notes.push(plan);
    if (evalLine) notes.push(evalLine);
    if (ctx.depth) notes.push('Search depth: ' + ctx.depth + ' ply.');

    return { mood, speech: speechParts.join(' '), notes, threats };
  }

  /* ---------- Public: opponent move ---------- */
  function onOpponentMove(prev, mv, next, ctx) {
    ctx = ctx || {};
    const san = ctx.san || 'your move';
    const engineColor = ctx.engineColor || 'w';
    const oppColor = other(engineColor);
    const f = moveFacts(prev, mv, next);
    const ourThreats = winningThreats(next, engineColor);
    const theirThreats = winningThreats(next, oppColor);
    const weHang = hangingPieces(next, engineColor);
    const theyHang = hangingPieces(next, oppColor);
    const note = [];

    let mood = 'focused';
    let speech = '';

    if (f.isMate) {
      return {
        mood: 'sad',
        speech: san + ' is checkmate. You got me this time. Good game.',
        notes: ['I had no legal move left against the check.', 'I will look at this game and come back stronger.'],
      };
    }

    if (f.givesCheck) {
      mood = 'focused';
      speech = 'I see what you are doing. ' + san + ' gives check, so I must answer the threat to my king.';
      note.push('Your move gives check. My king must move, block, or capture the checking piece.');
    } else if (theirThreats.length) {
      const t = theirThreats[0];
      mood = VAL[t.piece.type] >= 500 ? 'worried' : 'focused';
      speech = 'I see what you are doing. You attack my ' + pieceWord(t.piece) + ' on ' + sqName(t.sq) + '. I will defend it or move it.';
      note.push('Your ' + pieceWord(t.attacker) + ' on ' + sqName(t.attackerSq) + ' attacks my ' + pieceWord(t.piece) + ' on ' + sqName(t.sq) + '.');
    } else if (theyHang.length) {
      const h = theyHang[0];
      mood = 'happy';
      speech = 'I see that! Your ' + pieceWord(h.piece) + ' on ' + sqName(h.sq) +
        (h.defended ? ' is attacked by a cheaper piece.' : ' has no defender.') + ' I can win it.';
      note.push('Your ' + pieceWord(h.piece) + ' on ' + sqName(h.sq) + ' is not safe.');
    } else if (f.isCapture) {
      const victim = f.victim ? pieceWord(f.victim) : 'piece';
      mood = 'focused';
      speech = 'I see what you are doing. You take my ' + victim + ' with your ' + pieceWord(f.piece) + '. I will look for a counter-threat.';
      note.push('You won my ' + victim + ' on ' + sqName(mv.to) + '.');
    } else if (f.isCastle) {
      mood = 'focused';
      speech = 'I see what you are doing. You castle to keep your king safe. I will open the center and attack.';
      note.push('Your king is now castled.');
    } else if (f.piece.type === 'P' && CENTER.has(mv.to)) {
      mood = 'focused';
      speech = 'I see what you are doing. You take the center with your pawn. I will challenge it.';
      note.push('You claim central space with ' + san + '.');
    } else if (f.piece.type === 'Q') {
      mood = 'confident';
      speech = 'I see what you are doing. You bring your queen to ' + sqName(mv.to) + '. I will try to gain time by attacking it.';
      note.push('Your queen is active on ' + sqName(mv.to) + '.');
    } else if ((f.piece.type === 'N' || f.piece.type === 'B') && rOf(mv.from) === (oppColor === 'w' ? 0 : 7)) {
      mood = 'focused';
      speech = 'I see what you are doing. You develop your ' + pieceWord(f.piece) + ' to ' + sqName(mv.to) + '. I will keep my pieces active too.';
      note.push('You developed your ' + pieceWord(f.piece) + '.');
    } else if (rOf(mv.to) === (oppColor === 'w' ? 0 : 7) && f.piece.type !== 'P') {
      mood = 'focused';
      speech = 'I see what you are doing. You pull your ' + pieceWord(f.piece) + ' back to defend. I will keep the pressure on.';
      note.push('You moved your ' + pieceWord(f.piece) + ' back toward your own back rank.');
    } else {
      mood = 'focused';
      const options = [
        'I see what you are doing. You play ' + san + ' and wait for me to make a mistake. I will stay careful.',
        'I see what you are doing. You improve your ' + pieceWord(f.piece) + ' on ' + sqName(mv.to) + '. I will answer with my own plan.',
        'I see what you are doing. You keep the position closed with ' + san + '. I will look for a way to open lines.',
      ];
      speech = pick(options, ctx.ply || san.length);
      note.push('You played ' + san + ' with your ' + pieceWord(f.piece) + '.');
    }

    if (weHang.length && !f.givesCheck && !f.isMate) {
      const h = weHang[0];
      note.push('My ' + pieceWord(h.piece) + ' on ' + sqName(h.sq) + ' is under attack.');
      if (mood === 'focused') mood = 'worried';
    }
    if (ourThreats.length && !f.isMate) {
      note.push(threatSentence(ourThreats));
    }
    const reply = expectedReply(next, ctx.expectedPv);
    if (reply) note.push(reply);
    const evalLine = ctx.evalText || '';
    if (evalLine) note.push(evalLine);

    return { mood, speech, notes: note.slice(0, 5) };
  }

  /* ---------- Public: simple states ---------- */
  function greeting(ctx) {
    ctx = ctx || {};
    if (ctx.mode === 'bot') {
      return {
        mood: 'confident',
        speech: 'Hi! I am Gambit, your coach. I will tell you every move I play and why. ChessVox is strong, but I will fight for a real checkmate, not a draw.',
        notes: ['ChessGW plays White against the ChessVox bot.', 'Open the Top 5 branches box to see what I am thinking.'],
      };
    }
    if (ctx.mode === 'selfplay') {
      return {
        mood: 'happy',
        speech: 'Hi! I am Gambit, your coach. I will explain the moves for both sides while ChessGW plays itself.',
        notes: ['Watch the plan, the evaluation, and my coach notes change each move.'],
      };
    }
    return {
      mood: 'happy',
      speech: 'Hi! I am Gambit, your coach. You play White and I play Black. I will tell you what I play and why, and I will point out threats.',
      notes: ['Click a white piece, then click a highlighted square to move.'],
    };
  }

  function thinking(ctx) {
    ctx = ctx || {};
    if (ctx.who === 'bot') {
      return {
        mood: 'focused',
        speech: 'ChessVox is thinking. I am watching the board for threats.',
        notes: ['ChessVox runs on a remote server at depth ' + (ctx.depth || 10) + '.'],
      };
    }
    if (ctx.who === 'human') {
      return {
        mood: 'focused',
        speech: 'I am watching your move. Take your time.',
        notes: [],
      };
    }
    return {
      mood: 'thinking',
      speech: 'Let me think... I am checking my top moves and looking for your best reply.',
      notes: ['Searching to depth ' + (ctx.depth || 6) + '.'],
    };
  }

  function gameOver(status, ctx) {
    ctx = ctx || {};
    const mode = ctx.mode || 'human';
    const engineColor = ctx.engineColor || (mode === 'human' ? 'b' : 'w');
    if (mode === 'selfplay') {
      if (status.status === 'checkmate') {
        return {
          mood: 'proud',
          speech: 'Checkmate! A clean finish. That is the kind of game I want to play.',
          notes: ['Game over by checkmate in ' + Math.ceil((ctx.plies || 0) / 2) + ' moves.'],
        };
      }
      return {
        mood: 'annoyed',
        speech: 'A draw. I wanted a real win, so I will look at this game and learn from it.',
        notes: ['Game over by ' + (status.status || 'draw') + '.'],
      };
    }
    if (status.status === 'checkmate') {
      const engineWon = status.loser !== engineColor;
      if (engineWon) {
        return {
          mood: 'ecstatic',
          speech: 'Checkmate! I found the finish and won the game properly. Good game!',
          notes: ['Win by checkmate in ' + Math.ceil((ctx.plies || 0) / 2) + ' moves.'],
        };
      }
      return {
        mood: 'sad',
        speech: 'Checkmate against me. You played well. I will study this defeat.',
        notes: ['Loss by checkmate in ' + Math.ceil((ctx.plies || 0) / 2) + ' moves.'],
      };
    }
    const drawText = {
      stalemate: 'Stalemate',
      'draw-fifty': 'The fifty-move rule',
      'draw-repetition': 'Threefold repetition',
      'draw-material': 'Not enough material',
    }[status.status] || 'A draw';
    return {
      mood: 'annoyed',
      speech: drawText + ' gives a draw. I do not like draws. I will push for a win next time.',
      notes: ['Game over: ' + drawText + '.'],
    };
  }

  window.ChessCoach = {
    onEngineMove,
    onOpponentMove,
    greeting,
    thinking,
    gameOver,
    // exposed for smoke tests / debugging
    _internals: { attacksSquare, attackersOf, winningThreats, hangingPieces, detectOpening },
  };
})();
