'use strict';

// The browser version's files, and the gateway that carries its Telnet bytes.
// The client in the page speaks Telnet itself.
//
// serve() answers with the files and the list of games. connect() joins one
// WebSocket to one game from that list, never to another address. In between,
// a Rewriter for each direction reads the Telnet and writes it again, so that
// the gateway can answer the game's questions about the player's address and
// passkey login itself.
const dns = require('node:dns');
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const tls = require('node:tls');

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.wasm': 'application/wasm',
};
const POLICY = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; style-src 'self'; " +
  "connect-src 'self'; img-src 'self' data: blob:; media-src blob:; base-uri 'none'; form-action 'none'; " +
  "frame-src 'self'; frame-ancestors 'self'";

const SE = 240, NOP = 241, AYT = 246, SB = 250, WILL = 251, WONT = 252, DO = 253, DONT = 254, IAC = 255;
const ECHO = 1, ENVIRON = 36, COMPRESS = 85, COMPRESS2 = 86;
const ENVIRON_SEND = 1, ENVIRON_IP_VAR = 5, ENVIRON_TICKET_VAR = 6;
const PASSKEY_TAKEN = Buffer.from('0 0 8 1 passkey');
// The driver gives up on a subnegotiation at 20480 bytes and reads what
// follows as new input. A player's must stay below that with every IAC doubled.
const MAX_FROM_PLAYER = 8192;
// The client ignores a longer one, so there is no use in holding it here.
const MAX_FROM_MUD = 1024 * 1024;
const MAX_FRAME = 1024 * 1024;
const MAX_WAITING = 1024 * 1024;
// What a waiting message takes besides its bytes, roughly. Tiny ones are mostly this.
const MESSAGE_COST = 1024;
// A page asks once for each login. One that keeps asking may never read the answers.
const MAX_EARLY = 100;
const CONNECT_TIMEOUT = 15000;

function subnegotiation(option, data) {
  const out = Buffer.allocUnsafe(data.length * 2 + 5);
  let length = 0;
  for (const byte of [IAC, SB, option]) out[length++] = byte;
  for (const byte of data) {
    out[length++] = byte;
    if (byte === IAC) out[length++] = IAC;
  }
  out[length++] = IAC;
  out[length++] = SE;
  return out.subarray(0, length);
}

const NOTHING = Buffer.alloc(0);

// Reads Telnet and writes it again from scratch, so what comes out can only be
// read one way. The handlers return true for what must not be passed on, and
// `text` only listens.
class Rewriter {
  constructor(limit, { negotiation, subnegotiation: block, command = () => false, tooLong = () => {}, text = () => {} }) {
    Object.assign(this, { limit, negotiation, block, command, tooLong, text });
    this.state = 'data';
    this.clear();
  }

  push(input) {
    // One growing buffer: a buffer of its own for each command would let a
    // stream of nothing but commands hold up everybody's game.
    let out = Buffer.allocUnsafe(input.length + 2), length = 0;
    let from = 0;
    const room = more => {
      if (length + more <= out.length) return;
      const larger = Buffer.allocUnsafe((length + more) * 2);
      out.copy(larger, 0, 0, length);
      out = larger;
    };
    const text = to => {
      if (to <= from) return;
      const part = input.subarray(from, to);
      room(part.length);
      length += part.copy(out, length);
      this.text(part);
    };
    const command = (first, second) => {
      room(3);
      out[length++] = IAC;
      out[length++] = first;
      if (second !== undefined) out[length++] = second;
    };
    for (let i = 0; i < input.length; i++) {
      const byte = input[i];
      switch (this.state) {
        case 'data':
          if (byte !== IAC) continue;
          // A doubled IAC is an ordinary character.
          if (input[i + 1] === IAC) {
            i++;
            continue;
          }
          text(i);
          this.state = 'iac';
          break;
        case 'iac':
          this.state = 'data';
          if (byte === IAC) command(IAC);
          else if (byte >= WILL) {
            this.verb = byte;
            this.state = 'option';
          } else if (byte === SB) this.state = 'sb option';
          else if (byte !== SE && !this.command(byte)) command(byte);
          break;
        case 'option':
          this.state = 'data';
          if (!this.negotiation(this.verb, byte)) command(this.verb, byte);
          break;
        case 'sb option':
          this.option = byte;
          this.clear();
          this.state = 'sb';
          break;
        case 'sb':
          if (byte === IAC) this.state = 'sb iac';
          else this.keep(byte);
          break;
        case 'sb iac':
          this.state = 'sb';
          if (byte === IAC) this.keep(byte);
          else if (byte === SE) {
            this.state = 'data';
            const { option } = this, data = this.data.subarray(0, this.length);
            this.clear();
            if (data.length > this.limit) this.tooLong();
            else if (!this.block(option, data)) {
              const block = subnegotiation(option, data);
              room(block.length);
              length += block.copy(out, length);
            }
          }
          break;
      }
      from = i + 1;
    }
    if (this.state === 'data') text(input.length);
    const result = out.subarray(0, length);
    // A few bytes that wait for a slow player must not keep the whole buffer.
    return length < out.length / 2 ? Buffer.from(result) : result;
  }

  // One byte over the limit marks the block as too long.
  keep(byte) {
    if (this.length > this.limit) return;
    if (this.length === this.data.length) {
      // A Buffer, because an array takes eight times the memory.
      const larger = Buffer.allocUnsafe(Math.min(Math.max(64, this.length * 2), this.limit + 1));
      this.data.copy(larger);
      this.data = larger;
    }
    this.data[this.length++] = byte;
  }

  clear() {
    this.data = NOTHING;
    this.length = 0;
  }
}

// What a passkey login gave the page: a ticket that works once, and whose it is.
function passkeyLogin(text) {
  let login;
  try { login = JSON.parse(text); } catch { return null; }
  const { ticket, account, character } = login ?? {};
  if (typeof ticket !== 'string' || !/^[0-9a-f]{64}$/.test(ticket)) return null;
  if (typeof account !== 'string' || !/^[a-z0-9]{1,32}$/i.test(account)) return null;
  if (character && (typeof character !== 'string' || !/^[a-z]{1,32}$/i.test(character))) return null;
  return { ticket, name: (character ? `${character}@${account}` : account).toLowerCase() };
}

// True for a request that comes from this gateway's own pages.
function ownPage(req) {
  let origin = null;
  try { origin = new URL(req.headers.origin).host; } catch { /* no page */ }
  return Boolean(origin) && origin === req.headers.host;
}

// The game that a request asks for, but only one of `games`: the address comes
// from the player and picks from the list, nothing more.
function askedGame(req, games) {
  const asked = new URL(req.url, 'http://gateway').searchParams;
  const address = `${asked.get('host')}:${asked.get('port')}`.toLowerCase();
  return games.find(({ host, port }) => `${host}:${port}`.toLowerCase() === address);
}

// An IPv4 range also counts as ::ffff:10.0.0.0 by itself, and here behind the prefix
// of NAT64, which IPv6-only networks use.
function addRange(list, range) {
  const [address, bits] = range.split('/');
  if (net.isIPv6(address)) return list.addSubnet(address, Number(bits), 'ipv6');
  list.addSubnet(address, Number(bits), 'ipv4');
  list.addSubnet(`64:ff9b::${address}`, 96 + Number(bits), 'ipv6');
}

// Addresses inside the host's own network, or that no game can have.
const INSIDE = new net.BlockList();
for (const range of ['0.0.0.0/8', '10.0.0.0/8', '100.64.0.0/10', '127.0.0.0/8', '169.254.0.0/16', '172.16.0.0/12',
  '192.0.0.0/24', '192.168.0.0/16', '198.18.0.0/15', '224.0.0.0/3',
  '::/96', '64:ff9b:1::/48', '2002::/16', 'fc00::/7', 'fe80::/10', 'fec0::/10', 'ff00::/8']) addRange(INSIDE, range);

// The networks this server is in, also those with public addresses. They can change while it runs.
function ownNetworks() {
  const own = new net.BlockList();
  for (const { address, cidr } of Object.values(os.networkInterfaces()).flat()) {
    addRange(own, cidr || `${address}/${net.isIPv6(address) ? 128 : 32}`);
  }
  return own;
}

// Finds the address of a game listed with M*st. Its owner decides where the name
// points, also later, and it must never lead players into the host's network.
function outsideOnly(name, options, done) {
  let own;
  // A service may be forbidden to look. An error that nobody catches would end every game here.
  try { own = ownNetworks(); } catch (error) { return done(error); }
  dns.lookup(name, { ...options, all: true }, (error, found) => {
    if (error) return done(error);
    const outside = found.filter(({ address, family }) => ![INSIDE, own].some(list => list.check(address, `ipv${family}`)));
    if (!outside.length) return done(new Error(`${name} has no address outside this network`));
    if (options.all) return done(null, outside);
    done(null, outside[0].address, outside[0].family);
  });
}

// Connects to a game and answers its questions about the player's address,
// compression and passkey login. The handlers are those of a Rewriter, for
// everything else that the game sends.
// `ip` is the player's address for a game that asks this gateway for it.
// A game with `passkey`, {api, prompt}, takes login tickets from this gateway.
// The page gets them from the website at `api`, and they are only sent when the
// game's last words are `prompt`. `answer` hears then: 'done' or 'refused'.
function dial(game, ip, { answer: tell, negotiation = () => false, subnegotiation: block = () => false, text = () => {} }) {
  const to = game.reach || game;
  const place = { host: to.host, port: to.port, ...(game.listed && { lookup: outsideOnly }) };
  // Node checks a TLS game's certificate and closes the connection if it is wrong.
  const mud = to.tls
    ? tls.connect({ ...place, servername: net.isIP(to.host) ? '' : to.host })
    : net.createConnection(place);
  const slow = setTimeout(() => mud.destroy(new Error('timeout')), CONNECT_TIMEOUT);
  mud.once(to.tls ? 'secureConnect' : 'connect', () => clearTimeout(slow));
  mud.setKeepAlive(true, 30000);
  mud.setNoDelay(true);
  let lastWords = '', redeeming = false, answers = null, unsent = 0;
  // Answers the game. Those to one chunk leave together, because a game can ask
  // thousands of questions in one.
  const say = bytes => {
    if (answers) return answers.push(bytes);
    unsent++;
    mud.write(bytes, () => { unsent--; });
  };
  const atPrompt = () => lastWords.endsWith(game.passkey.prompt);
  const answer = result => {
    if (!redeeming) return;
    redeeming = false;
    tell(result);
  };
  // Hands over the ticket, or returns false when the game is not asking for a name.
  const redeem = login => {
    if (redeeming || !atPrompt()) return false;
    redeeming = true;
    lastWords = '';
    const address = ip ? `${ENVIRON_IP_VAR} 1 ${ip} 0 ` : '';
    mud.write(subnegotiation(ENVIRON, Buffer.from(`0 0 ${address}${ENVIRON_TICKET_VAR} 1 ${login.ticket}`, 'ascii')));
    mud.write(`${login.name}\r\n`);
    return true;
  };
  const fromMud = new Rewriter(MAX_FROM_MUD, {
    negotiation: (verb, option) => {
      // Asking for a password means that the ticket was not taken.
      if (option === ECHO && verb === WILL) answer('refused');
      if (option === ENVIRON) {
        if (verb === DO) say(Buffer.from([IAC, ip || game.passkey ? WILL : WONT, ENVIRON]));
        return true;
      }
      // Compressed output could not be read here.
      if (option === COMPRESS || option === COMPRESS2) {
        if (verb === WILL) say(Buffer.from([IAC, DONT, option]));
        return true;
      }
      return negotiation(verb, option);
    },
    subnegotiation: (option, data) => {
      if (option !== ENVIRON) return block(option, data);
      if (ip && data[0] === ENVIRON_SEND && data.includes(ENVIRON_IP_VAR)) {
        say(subnegotiation(ENVIRON, Buffer.from(`0 0 ${ENVIRON_IP_VAR} 1 ${ip}`, 'ascii')));
      }
      if (PASSKEY_TAKEN.equals(data)) answer('done');
      return true;
    },
    text: part => {
      if (game.passkey) {
        lastWords = (lastWords + part.subarray(-200).toString('latin1')).slice(-200);
        if (atPrompt()) answer('refused');
      }
      text(part);
    },
  });
  mud.on('close', () => clearTimeout(slow));
  const read = chunk => {
    answers = [];
    const rest = fromMud.push(chunk), all = answers;
    answers = null;
    if (all.length) say(Buffer.concat(all));
    return rest;
  };
  const waiting = () => mud.writableLength + unsent * MESSAGE_COST;
  return { mud, redeem, read, say, waiting, typed: () => { lastWords = ''; } };
}

// Reads the game only while the player has taken most of what the game sent, and
// the game most of the answers to its own questions. Everything for the player
// goes through `send`, and `check` is for after each chunk.
function pace(ws, { mud, waiting }) {
  let unsent = 0;
  const check = () => {
    if (ws.bufferedAmount + unsent * MESSAGE_COST < MAX_WAITING && waiting() < MAX_WAITING) mud.resume();
    else mud.pause();
  };
  const send = message => {
    unsent++;
    ws.send(message, () => {
      unsent--;
      check();
    });
  };
  mud.on('drain', check);
  return { check, send };
}

// Joins one browser to one of `games`; dial() explains `ip`.
function connect(ws, req, games, ip) {
  // First of all: a broken frame can still arrive after the refusals below, and
  // an error that nobody listens for ends the whole gateway.
  ws.on('error', () => {});
  if (!ownPage(req)) return ws.close(1008, 'Wrong origin');
  const listed = askedGame(req, games);
  if (!listed) {
    return ws.close(1008, games.length === 1 ? 'This site only connects to its own game' : 'This site does not connect to that game');
  }

  const game = dial(listed, ip, { answer: result => ws.send(result) });
  const { mud } = game;
  const paced = pace(ws, game);
  let early = 0;
  const redeem = text => {
    const login = passkeyLogin(text);
    if (!login) return ws.close(1008, 'Unexpected data');
    if (game.redeem(login)) return;
    if (++early > MAX_EARLY) return ws.close(1008, 'Too many logins');
    ws.send('early');
  };
  // A game may believe what its own gateway says about a player's address
  // (ENVIRON), so the browser never gets to speak that option.
  const fromPlayer = new Rewriter(MAX_FROM_PLAYER, {
    negotiation: (verb, option) => option === ENVIRON,
    subnegotiation: option => option === ENVIRON,
    command: byte => byte !== NOP && byte !== AYT,
    text: game.typed,
  });

  mud.on('data', chunk => {
    const data = game.read(chunk);
    if (data.length && ws.readyState === ws.OPEN) paced.send(data);
    paced.check();
  });
  let failed = false;
  mud.on('error', () => { failed = true; });
  mud.on('close', () => {
    ws.close(failed ? 1011 : 1000, failed ? 'The game could not be reached' : '');
  });
  mud.on('drain', () => ws.resume());
  ws.on('message', (data, binary) => {
    if (!binary && listed.passkey && data.length < 1024) return redeem(data.toString());
    if (!binary || data.length > MAX_FRAME) return ws.close(1008, 'Unexpected data');
    if (!mud.destroyed && !mud.write(fromPlayer.push(data))) ws.pause();
  });
  ws.on('close', () => mud.destroy());
}

// The files of the page stay in memory, one copy for all visitors: reading them
// again for each of many visitors at once would hold up everybody's game.
const kept = new Map();
function contents(file, done) {
  fs.stat(file, (err, stat) => {
    if (err || !stat.isFile()) return done(err || new Error('Not a file'));
    // A weak tag, since a web server in front that compresses files itself may remove a strong one.
    const tag = `W/"${stat.size.toString(36)}-${Math.trunc(stat.mtimeMs).toString(36)}"`;
    let entry = kept.get(file);
    if (entry?.tag !== tag) {
      entry = { tag, body: fs.promises.readFile(file) };
      kept.set(file, entry);
      entry.body.catch(() => { if (kept.get(file) === entry) kept.delete(file); });
    }
    entry.body.then(body => done(null, { tag, body }), done);
  });
}

// Answers a request for `name` in the folder `dir`. The page reads the games
// from games.json, and gets the same list that connect() goes by.
function serve(req, res, name, dir, games) {
  if (req.method !== 'GET' && req.method !== 'HEAD') {
    res.writeHead(405);
    return res.end();
  }
  const missing = () => {
    res.writeHead(404);
    res.end('Not found');
  };
  name ||= 'index.html';
  if (!/^[\w-][\w.-]*$/.test(name)) return missing();
  // Ask every time, so all files of one version arrive together.
  res.setHeader('Cache-Control', 'no-cache');
  res.setHeader('X-Content-Type-Options', 'nosniff');
  if (name === 'games.json') {
    res.setHeader('Content-Type', TYPES['.json']);
    return res.end(JSON.stringify(games.map(game => ({ ...game, reach: undefined }))));
  }
  const websites = games.filter(game => game.passkey).map(game => ` ${new URL(game.passkey.api).origin}`).join('');
  const file = path.join(dir, name);
  const zipped = /\bgzip\b/.test(req.headers['accept-encoding'] || '');
  const send = (from, encoding, otherwise) => contents(from, (err, { tag, body } = {}) => {
    if (err) return otherwise();
    res.setHeader('ETag', tag);
    res.setHeader('Vary', 'Accept-Encoding');
    res.setHeader('Content-Security-Policy', POLICY.replace("connect-src 'self'", `$&${websites}`));
    res.setHeader('Referrer-Policy', 'no-referrer');
    if ((req.headers['if-none-match'] || '').split(',').some(known => known.trim() === tag)) {
      res.writeHead(304);
      return res.end();
    }
    res.setHeader('Content-Type', TYPES[path.extname(name)] || 'application/octet-stream');
    res.setHeader('Content-Length', body.length);
    if (encoding) res.setHeader('Content-Encoding', encoding);
    res.writeHead(200);
    res.end(req.method === 'HEAD' ? undefined : body);
  });
  const plain = () => send(file, null, missing);
  if (zipped) send(`${file}.gz`, 'gzip', plain);
  else plain();
}

module.exports = { MAX_FROM_PLAYER, MAX_WAITING, Rewriter, TYPES, askedGame, connect, dial, ownPage, pace, passkeyLogin, serve, subnegotiation };
