'use strict';

// Passkey sign-in for the desktop client. It cannot use a passkey itself, so
// the player does that in the browser:
//
// 1. The client opens a WebSocket to the site and starts an attempt. It then
//    opens the page `desktop` with the attempt's id.
// 2. The page gets a ticket from the game's website and posts it here. It takes
//    a code back to the client, on the same computer.
// 3. The client sends the code on its WebSocket. Only then does the game get
//    the ticket. The client never sees it.
//
// After that this gateway speaks Telnet with the game, and JSON with the client.
const crypto = require('node:crypto');
const { StringDecoder } = require('node:string_decoder');
const { MAX_FROM_PLAYER, TYPES, askedGame, dial, ownPage, pace, passkeyLogin, subnegotiation } = require('./gateway');

const WILL = 251, WONT = 252, DO = 253, DONT = 254, IAC = 255;
const ECHO = 1, GMCP = 201;
const HEX = /^[0-9a-f]{64}$/;
const BASE64URL = /^[\w-]{43}$/;
const MAX_BODY = 4096;
// Nothing the client sends before the game has let the player in is longer.
const MAX_BEFORE = 1024;
// The client closes the connection at a larger one.
const MAX_TO_CLIENT = 2 * 1024 * 1024;
// GMCP messages kept for a game that has not offered GMCP yet.
const MAX_HELD = 20;
// Milliseconds for the client's first message, for the player in the browser
// and for the game; and the number of attempts at the same time, from everybody
// and from one network.
const LIMITS = { begin: 10000, attempt: 90000, game: 15000, attempts: 1000, near: 100 };

const random = () => crypto.randomBytes(32).toString('hex');
const is = (form, value) => typeof value === 'string' && form.test(value);
const same = (one, other) => one.length === other.length && crypto.timingSafeEqual(Buffer.from(one), Buffer.from(other));

// The fields of a JSON object; none for anything else.
function fields(text) {
  try { return JSON.parse(text) ?? {}; } catch { return {}; }
}

function signIn(games, limits) {
  const { begin: beginTime, attempt: attemptTime, game: gameTime, attempts: most, near } = { ...LIMITS, ...limits };
  // Those that wait for the browser, by id. A finished one also has `login` and `code`.
  const attempts = new Map();

  // Joins one desktop client to a game with passkey login. `from` is the
  // address that server.js counts, or null.
  function connect(ws, req, from) {
    ws.on('error', () => {});
    // Browsers always name the page. A page must not start a sign-in.
    if (req.headers.origin !== undefined) return ws.close(1008, 'Wrong origin');
    const listed = askedGame(req, games);
    if (!listed?.passkey) return ws.close(1008, 'This site has no passkey login for that game');

    // One IPv6 customer can have a whole /48, with 65536 addresses that count alone.
    const network = from?.split(':').slice(0, 3).join(':');
    let stage = 'begin', id, attempt, game, timer, paced;
    const end = (code, reason) => {
      if (stage === 'over') return;
      stage = 'over';
      clearTimeout(timer);
      attempts.delete(id);
      game?.mud.destroy();
      ws.close(code, reason);
    };
    const limit = (time, then) => {
      clearTimeout(timer);
      timer = setTimeout(then, time);
    };
    const send = message => (paced ? paced.send(message) : ws.send(message));
    const tell = message => send(JSON.stringify(message));
    const refuse = () => {
      if (stage === 'over') return;
      tell({ type: 'desktop.refused' });
      end(1000);
    };
    const tooLate = () => end(1008, 'The sign-in took too long');

    const begin = ({ port, state, challenge }) => {
      const nearby = network ? [...attempts.values()].filter(other => other.network === network).length : 0;
      if (attempts.size >= most || nearby >= near) return end(1013, 'Too many sign-ins at the moment');
      stage = 'browser';
      id = random();
      attempt = { network, listed, port, state, challenge };
      attempts.set(id, attempt);
      limit(attemptTime, tooLate);
      tell({ type: 'desktop.pending', id, echo: true, gmcp: true });
    };

    const redeem = ({ code, verifier }) => {
      attempts.delete(id);
      if (!attempt.login || !is(HEX, code) || !is(BASE64URL, verifier)) return refuse();
      const challenge = crypto.createHash('sha256').update(verifier).digest('base64url');
      if (!same(code, attempt.code) || !same(challenge, attempt.challenge)) return refuse();
      stage = 'game';
      limit(gameTime, refuse);
      play(attempt.login);
    };

    let toGame;
    const play = login => {
      const decoder = new StringDecoder('utf8');
      const agreed = new Set();
      let waiting = '', held = [], given = false, hidden = false;
      // The client hears of ECHO only when something follows it, so a game that
      // keeps switching it costs no messages.
      const switched = () => hidden !== agreed.has(`game ${ECHO}`);
      const flush = () => {
        if (stage !== 'playing') return;
        if (waiting) tell({ type: 'text', data: waiting });
        waiting = '';
        if (!switched()) return;
        hidden = !hidden;
        tell({ type: 'desktop.echo', hidden });
      };
      const accept = () => {
        stage = 'playing';
        clearTimeout(timer);
        tell({ type: 'desktop.accepted' });
      };
      const speaksGmcp = () => agreed.has(`game ${GMCP}`) || agreed.has(`gateway ${GMCP}`);
      const write = bytes => { if (!mud.write(bytes)) ws.pause(); };

      game = dial(listed, null, {
        answer: result => (result === 'done' ? accept() : refuse()),
        // GMCP from either side and ECHO from the game, nothing else.
        negotiation: (verb, option) => {
          const offer = verb === WILL || verb === DO, theirs = verb === WILL || verb === WONT;
          const key = `${theirs ? 'game' : 'gateway'} ${option}`;
          const [yes, no] = theirs ? [DO, DONT] : [WILL, WONT];
          if (offer && option !== GMCP && !(theirs && option === ECHO)) game.say(Buffer.from([IAC, no, option]));
          else if (offer !== agreed.has(key)) {
            if (offer) agreed.add(key);
            else agreed.delete(key);
            game.say(Buffer.from([IAC, offer ? yes : no, option]));
            if (option === GMCP && offer) held.splice(0).forEach(game.say);
          }
          return true;
        },
        subnegotiation: (option, data) => {
          if (option !== GMCP || stage !== 'playing' || !speaksGmcp()) return true;
          flush();
          const message = JSON.stringify({ type: 'gmcp', raw: data.toString() });
          if (Buffer.byteLength(message) <= MAX_TO_CLIENT) send(message);
          return true;
        },
        // IAC is never part of UTF-8.
        text: part => {
          if (stage !== 'playing') return;
          if (switched()) flush();
          waiting += decoder.write(part.includes(IAC) ? part.filter(byte => byte !== IAC) : part);
        },
      });
      const { mud } = game;
      paced = pace(ws, game);
      mud.on('data', chunk => {
        // One chunk can hold thousands of messages. They leave together.
        req.socket.cork();
        game.read(chunk);
        flush();
        req.socket.uncork();
        if (stage === 'over') return;
        if (!given) given = game.redeem(login);
        paced.check();
      });
      mud.on('error', () => {});
      mud.on('close', () => (stage === 'playing' ? end(1000) : refuse()));
      mud.on('drain', () => ws.resume());

      toGame = {
        // UTF-8 never contains IAC, so this can hold no Telnet command.
        input: text => write(Buffer.from(text)),
        gmcp: text => {
          const data = Buffer.from(text);
          if (data.length > MAX_FROM_PLAYER) return;
          const block = subnegotiation(GMCP, data);
          if (speaksGmcp()) write(block);
          else if (held.length < MAX_HELD) held.push(block);
        },
      };
    };

    limit(beginTime, tooLate);
    ws.on('message', (data, binary) => {
      if (stage === 'over') return;
      const message = binary || (stage !== 'playing' && data.length > MAX_BEFORE) ? {} : fields(data);
      const { type, port, state, challenge } = message;
      if (stage === 'begin' && type === 'desktop.begin' && Number.isInteger(port) && port >= 1024 && port <= 65535
        && is(BASE64URL, state) && is(BASE64URL, challenge)) return begin(message);
      if (stage === 'browser' && type === 'desktop.redeem') return redeem(message);
      if (stage === 'playing' && type === 'input' && typeof message.data === 'string') return toGame.input(message.data);
      if (stage === 'playing' && type === 'gmcp' && typeof message.raw === 'string') return toGame.gmcp(message.raw);
      end(1008, 'Unexpected data');
    });
    ws.on('close', () => end());
  }

  // Answers the page's two posts, desktop/attempt and desktop/finish.
  function post(req, res, name) {
    const reply = (status, body = {}) => {
      res.writeHead(status, {
        'Content-Type': TYPES['.json'],
        'Cache-Control': 'no-store',
        'X-Content-Type-Options': 'nosniff',
        // The rest of a refused request is not read.
        ...(status !== 200 && { Connection: 'close' }),
      });
      res.end(JSON.stringify(body));
    };
    if (!['attempt', 'finish'].includes(name)) return reply(404);
    if (req.method !== 'POST') return reply(405);
    if (!ownPage(req)) return reply(403);
    if (!/^application\/json *(;|$)/i.test(req.headers['content-type'])) return reply(415);
    const parts = [];
    let size = 0;
    req.on('error', () => {});
    req.on('data', part => {
      if (size > MAX_BODY) return;
      size += part.length;
      if (size > MAX_BODY) reply(413);
      else parts.push(part);
    });
    req.on('end', () => {
      if (size > MAX_BODY) return;
      const text = Buffer.concat(parts).toString();
      const { id } = fields(text);
      if (!is(HEX, id)) return reply(400);
      const login = name === 'finish' && passkeyLogin(text);
      if (login === null) return reply(400);
      const attempt = attempts.get(id);
      if (!attempt || attempt.login) return reply(410);
      const { listed, port, state } = attempt;
      if (!login) return reply(200, { name: listed.name, api: listed.passkey.api });
      attempt.login = login;
      attempt.code = random();
      reply(200, { port, state, code: attempt.code });
    });
  }

  return { connect, post };
}

module.exports = { signIn };
