'use strict';

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const { before, after, test } = require('node:test');
const dns = require('node:dns');
const { once } = require('node:events');
const fs = require('node:fs');
const { execFileSync } = require('node:child_process');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const tls = require('node:tls');
const zlib = require('node:zlib');
const { WebSocket } = require('ws');
const { Rewriter, dial, pace } = require('./gateway');
const { read } = require('./settings');
const { caller, start } = require('./server');

const host = '127.0.0.1';
const [IAC, SE, SB, WILL, WONT, DO, DONT] = [255, 240, 250, 251, 252, 253, 254];
const ECHO = 1, ENVIRON = 36, GMCP = 201;
const passkey = { api: 'https://website.example/account/passkey', prompt: 'Name: ' };
const ticket = 'a1'.repeat(32);
const mud = net.createServer(), rival = net.createServer();
const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'mist-'));
const bases = {};
const servers = [];
let mudPort, rivalPort;

async function run(name, env, more) {
  const server = start({ ...read({ MIST_DIR: folder, MIST_PORT: '0', ...env }), ...more });
  servers.push(server);
  await once(server, 'listening');
  bases[name] = `http://${host}:${server.address().port}`;
}

before(async () => {
  for (const game of [mud, rival]) {
    game.listen(0, host);
    await once(game, 'listening');
  }
  mudPort = mud.address().port;
  rivalPort = rival.address().port;
  fs.writeFileSync(path.join(folder, 'index.html'), '<p>M*st</p>');
  fs.writeFileSync(path.join(folder, 'mist_client.wasm'), 'wasm');
  fs.writeFileSync(path.join(folder, 'mist_client.wasm.gz'), zlib.gzipSync('wasm'));
  const listed = [
    { name: 'Ours', host, port: mudPort, tls: false, note: 'A test' },
    { name: 'Rival', host, port: rivalPort, tls: false },
  ];
  fs.writeFileSync(path.join(folder, 'games.json'), JSON.stringify(listed));
  // Must never be sent in place of the list that the gateway goes by.
  fs.writeFileSync(path.join(folder, 'games.json.gz'), zlib.gzipSync('[]'));
  await run('open', {});
  await run('keyed', {}, { games: [{ ...listed[0], passkey }] });
  await run('quick', {}, { games: [{ ...listed[0], passkey }], limits: { begin: 300, attempt: 300, game: 300 } });
  await run('two', {}, { games: [{ ...listed[0], passkey }], limits: { attempts: 2 } });
  await run('near', {}, { games: [{ ...listed[0], passkey }], limits: { near: 2 } });
  await run('locked', { MIST_ONLY_GAME: `telnet://${host}:${mudPort}` });
});

after(() => {
  for (const server of servers) {
    server.close();
    server.closeAllConnections();
  }
  mud.close();
  rival.close();
  fs.rmSync(folder, { recursive: true });
});

function open(t, { site = 'open', address = host, port = mudPort, origin = bases[site] } = {}) {
  const ws = new WebSocket(`${bases[site].replace('http', 'ws')}/gateway?host=${address}&port=${port}`, { origin });
  t.after(() => ws.terminate());
  return ws;
}

// Both ends of one game, each with everything it has received.
async function play(t, site) {
  const arrived = once(mud, 'connection');
  const ws = open(t, { site });
  const got = { player: Buffer.alloc(0), mud: Buffer.alloc(0), answers: [] };
  ws.on('message', (data, binary) => {
    if (site === 'keyed' && !binary) return got.answers.push(String(data));
    assert.ok(binary);
    got.player = Buffer.concat([got.player, data]);
  });
  const [socket] = await arrived;
  t.after(() => socket.destroy());
  socket.on('error', () => {});
  socket.on('data', data => { got.mud = Buffer.concat([got.mud, data]); });
  if (ws.readyState !== ws.OPEN) await once(ws, 'open');
  const until = async (side, bytes) => {
    for (let tries = 0; !got[side].includes(bytes); tries++) {
      assert.ok(tries < 200, `${side} never received ${bytes}: ${got[side].toString('latin1')}`);
      await new Promise(done => setTimeout(done, 10));
    }
  };
  return { ws, socket, got, until };
}

const bytes = (...parts) => Buffer.concat(parts.map(part => Buffer.from(typeof part === 'number' ? [part] : part)));

test('the game does not get an address from the gateway or the browser', async t => {
  const { ws, socket, got, until } = await play(t);
  socket.write(bytes([IAC, DO, ENVIRON], [IAC, SB, ENVIRON, 1, 0, 5, IAC, SE], 'Welcome'));
  await until('player', 'Welcome');
  assert.deepEqual(got.player, Buffer.from('Welcome'));
  ws.send(Buffer.from('look\r\n'));
  await until('mud', 'look\r\n');
  assert.deepEqual(got.mud, bytes([IAC, WONT, ENVIRON], 'look\r\n'));
});

test('a browser cannot name an address or a ticket', async t => {
  const { ws, got, until } = await play(t);
  const claim = '0 0 5 1 198.51.100.1 0 6 1 ' + 'a1'.repeat(32);
  const whole = bytes([IAC, WILL, ENVIRON], [IAC, SB, ENVIRON], claim, [IAC, SE]);
  const tricks = [
    whole,
    // LDMud also ends a subnegotiation at IAC SB and starts the next one there.
    bytes([IAC, SB, GMCP], 'x', [IAC, SB, ENVIRON], claim, [IAC, SE]),
    // It leaves one at any other command as well.
    bytes([IAC, SB, GMCP], 'x', [IAC, 241], [IAC, SB, ENVIRON], claim, [IAC, SE]),
    // And it drops one that fills its buffer, wherever that happens.
    bytes([IAC, SB, GMCP], Buffer.alloc(40000, IAC), [SB, ENVIRON], claim, [IAC, SE]),
    // A request between two commands belongs to neither.
    bytes([IAC, 242], whole),
  ];
  for (const trick of tricks) ws.send(trick);
  for (const byte of whole) ws.send(Buffer.from([byte]));
  ws.send(Buffer.from('end\r\n'));
  await until('mud', 'end\r\n');
  // Read as the driver would: at any IAC SB outside a doubled IAC.
  const sent = got.mud.toString('latin1').replaceAll('\xff\xff', '');
  assert.ok(!sent.includes('\xff\xfa\x24'), 'no ENVIRON block');
  assert.ok(!sent.includes('\xff\xfb\x24'), 'no ENVIRON offer');
  assert.ok(!sent.includes('\xff\xf2'), 'no data mark');
});

test('everything else passes both ways, also byte by byte', async t => {
  const { ws, socket, got, until } = await play(t);
  const out = bytes([IAC, WILL, GMCP], [IAC, SB, GMCP], 'Core.Hello {}', [IAC, IAC], [IAC, SE], 'say ', [IAC, IAC], '\r\n');
  const back = bytes([IAC, DO, GMCP], [IAC, SB, GMCP], 'Room.Info {}', [IAC, SE], 'Hall', [IAC, 249], [IAC, 239], '>');
  for (const byte of out) ws.send(Buffer.from([byte]));
  for (const byte of back) {
    socket.write(Buffer.from([byte]));
    await new Promise(setImmediate);
  }
  await until('mud', '\r\n');
  await until('player', '>');
  assert.deepEqual(got.mud, out);
  assert.deepEqual(got.player, back);
});

test('compression is refused, because it would hide the address question', async t => {
  const { socket, got, until } = await play(t);
  socket.write(bytes([IAC, WILL, 86], [IAC, WILL, 85], 'Hi'));
  await until('player', 'Hi');
  await until('mud', Buffer.from([IAC, DONT, 85]));
  assert.deepEqual(got.player, Buffer.from('Hi'));
  assert.deepEqual(got.mud, Buffer.from([IAC, DONT, 86, IAC, DONT, 85]));
});

test('large output arrives whole at a slow browser', async t => {
  const { ws, socket, got } = await play(t);
  const text = Buffer.alloc(12 * 1024 * 1024, 'abcdefg\n');
  ws.pause();
  socket.write(text);
  await new Promise(done => setTimeout(done, 300));
  assert.ok(socket.writableLength > 0, 'the game waits for the browser');
  ws.resume();
  while (got.player.length < text.length) await once(ws, 'message');
  assert.ok(got.player.equals(text));
});

async function refused(t, options, reason) {
  const [code, why] = await once(open(t, options), 'close');
  assert.equal(code, 1008);
  assert.match(String(why), reason);
}

test('other sites, unlisted games and text frames are refused', { timeout: 5000 }, async t => {
  let reached = 0;
  const count = () => { reached++; };
  mud.on('connection', count);
  await refused(t, { origin: 'https://elsewhere.example' }, /origin/);
  await refused(t, { origin: '' }, /origin/);
  await refused(t, { address: 'other.example' }, /does not connect to that game/);
  await refused(t, { port: 22 }, /does not connect to that game/);
  assert.equal(reached, 0);
  mud.off('connection', count);
  const { ws } = await play(t);
  ws.send('{"type":"connect"}');
  assert.equal((await once(ws, 'close'))[0], 1008);
  // A passkey ticket too, unless the game takes them.
  const other = (await play(t)).ws;
  other.send(login);
  assert.equal((await once(other, 'close'))[0], 1008);
});

// A connection that speaks WebSocket by hand, for what a browser never sends.
async function raw(t, query) {
  const { host: site, port } = new URL(bases.open);
  const socket = net.connect(Number(port), host);
  t.after(() => socket.destroy());
  socket.on('error', () => {});
  socket.write(`GET /gateway?${query} HTTP/1.1\r\nHost: ${site}\r\nOrigin: ${bases.open}\r\nConnection: Upgrade\r\n` +
    'Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n');
  return socket;
}

test('a broken frame on a refused connection does not end the gateway', { timeout: 5000 }, async t => {
  const thrown = [];
  const note = error => thrown.push(error.message);
  // The test runner would hide what ends the real gateway.
  process.prependListener('uncaughtException', note);
  t.after(() => process.off('uncaughtException', note));
  const socket = await raw(t, 'host=other.example&port=1');
  socket.write(Buffer.from([0xf1, 0x80, 0, 0, 0, 0]));
  socket.resume();
  await once(socket, 'close');
  await new Promise(done => setTimeout(done, 50));
  assert.deepEqual(thrown, []);
});

test('a player who sends pings and never reads is dropped', { timeout: 20000 }, async t => {
  // The game's side too, or the next test could take it for its own.
  const arrived = once(mud, 'connection');
  const socket = await raw(t, `host=${host}&port=${mudPort}`);
  await once(socket, 'data');
  await arrived;
  socket.pause();
  const ping = Buffer.concat([Buffer.from([0x89, 0xfd, 0, 0, 0, 0]), Buffer.alloc(125)]);
  const pings = Buffer.concat(Array(1000).fill(ping));
  let sent = 0;
  while (!socket.destroyed && sent < 100e6) {
    sent += pings.length;
    if (!socket.write(pings)) await Promise.race([once(socket, 'drain'), once(socket, 'close')]).catch(() => {});
  }
  assert.ok(socket.destroyed, `still open after ${sent} bytes`);
});

const login = JSON.stringify({ ticket, account: 'Mabel', character: 'Seahorse' });
const redeemed = bytes([IAC, SB, ENVIRON], `0 0 6 1 ${ticket}`, [IAC, SE], 'seahorse@mabel\r\n');

async function answered(got, ...answers) {
  for (let tries = 0; got.answers.length < answers.length && tries < 200; tries++) await new Promise(done => setTimeout(done, 10));
  assert.deepEqual(got.answers, answers);
}

test('a passkey ticket goes to the game at its name prompt, once', async t => {
  const { ws, socket, got, until } = await play(t, 'keyed');
  socket.write('Welcome\r\n');
  await until('player', 'Welcome');
  ws.send(login);
  await answered(got, 'early');
  // The prompt may arrive in pieces, with an option after it.
  socket.write('Na');
  await until('player', 'Na');
  socket.write(bytes('me: ', [IAC, WILL, GMCP]));
  await until('player', Buffer.from([IAC, WILL, GMCP]));
  // An option is no answer to the prompt, a letter is.
  ws.send(Buffer.from([IAC, DO, GMCP]));
  await until('mud', Buffer.from([IAC, DO, GMCP]));
  got.mud = Buffer.alloc(0);
  ws.send(login);
  await until('mud', '\r\n');
  assert.deepEqual(got.mud, redeemed);
  ws.send(login);
  await answered(got, 'early', 'early');
  socket.write(bytes([IAC, SB, ENVIRON], '0 0 8 1 passkey', [IAC, SE], 'Hello'));
  await answered(got, 'early', 'early', 'done');
  await until('player', 'Hello');
  assert.ok(!got.player.includes('passkey') && !got.player.includes(ticket));
  assert.deepEqual(got.mud, redeemed);
  // The prompt counts only until the player answers it.
  socket.write('Name: ');
  await until('player', 'HelloName: ');
  ws.send(Buffer.from('r'));
  await until('mud', '\r\nr');
  ws.send(login);
  await answered(got, 'early', 'early', 'done', 'early');
});

test('a page that keeps sending logins too early is dropped', { timeout: 10000 }, async t => {
  const { ws, got } = await play(t, 'keyed');
  const closed = once(ws, 'close');
  for (let i = 0; i < 1000; i++) ws.send(login);
  assert.equal((await closed)[0], 1008);
  assert.equal(got.answers.length, 100);
});

test('a game that asks before it takes a ticket hears yes', async t => {
  const { socket, got, until } = await play(t, 'keyed');
  socket.write(bytes([IAC, DO, ENVIRON], 'Name: '));
  await until('player', 'Name: ');
  await until('mud', Buffer.from([ENVIRON]));
  assert.deepEqual(got.mud, Buffer.from([IAC, WILL, ENVIRON]));
});

test('a ticket that the game does not take is reported', async t => {
  for (const refusal of [bytes('Password: ', [IAC, WILL, ECHO]), Buffer.from('No.\r\nName: ')]) {
    const { ws, socket, got, until } = await play(t, 'keyed');
    socket.write('Name: ');
    await until('player', 'Name: ');
    ws.send(JSON.stringify({ ticket, account: 'mabel', character: '' }));
    await until('mud', '\r\n');
    assert.ok(got.mud.toString('latin1').endsWith('mabel\r\n'));
    socket.write(refusal);
    await answered(got, 'refused');
  }
});

test('anything else in a text frame ends the connection', { timeout: 5000 }, async t => {
  for (const bad of ['{', 'null', '"x"', { ticket: ticket.slice(1) }, { ticket: `${ticket} 0 5 1 198.51.100.1` }, { ticket: [ticket] },
    { account: 'mabel\r\nshout hi' }, { account: '' }, { account: undefined }, { character: 'a b' }, { character: ['a'] }, { x: 'x'.repeat(1024) }]) {
    const { ws, socket, got, until } = await play(t, 'keyed');
    socket.write('Name: ');
    await until('player', 'Name: ');
    ws.send(typeof bad === 'string' ? bad : JSON.stringify({ ticket, account: 'mabel', ...bad }));
    assert.equal((await once(ws, 'close'))[0], 1008, JSON.stringify(bad));
    assert.equal(got.mud.length, 0);
  }
});

test('the page may ask only the passkey website of its game', async () => {
  const policy = async site => (await fetch(bases[site])).headers.get('content-security-policy');
  assert.match(await policy('keyed'), /connect-src 'self' https:\/\/website\.example;/);
  assert.match(await policy('open'), /connect-src 'self';/);
});

test('MIST_ONLY_GAME allows that game and no other', async t => {
  let reached = 0;
  rival.on('connection', socket => { reached++; socket.destroy(); });
  // The same address works on a server without the setting.
  await once(open(t, { port: rivalPort }), 'close');
  assert.equal(reached, 1);
  await refused(t, { site: 'locked', port: rivalPort }, /only connects to its own game/);
  await refused(t, { site: 'locked', address: 'localhost' }, /only connects to its own game/);
  assert.equal(reached, 1);
  const arrived = once(mud, 'connection');
  await once(open(t, { site: 'locked' }), 'open');
  (await arrived)[0].destroy();
  const names = async site => (await (await fetch(`${bases[site]}/games.json`)).json()).map(game => game.name);
  assert.deepEqual(await names('open'), ['Ours', 'Rival']);
  assert.deepEqual(await names('locked'), ['Ours']);
});

test('the games listed with M*st are offered only when the host asks for them', async t => {
  const site = fs.mkdtempSync(path.join(folder, 'listed-'));
  const write = (name, games) => fs.writeFileSync(path.join(site, name), JSON.stringify(games));
  const listed = { name: 'Rival', host: 'rival.example', port: rivalPort, tls: false, about: 'Listed.', language: 'English', badge: 'listed-rival.png' };
  write('games.json', [{ name: 'Ours', host, port: mudPort, tls: false, passkey }, { name: 'Named', host: 'RIVAL.example', port: mudPort, tls: false }]);
  // The host's own entry for a game wins, however the address is written.
  write('listed.json', [listed, { ...listed, name: 'Twice', port: String(mudPort) }, { ...listed, name: 'Bare', host: '192.0.2.1' },
    { ...listed, name: 'Secure', host: 'secure.example', tls: true }]);
  fs.writeFileSync(path.join(site, 'listed-rival.png'), 'picture');
  const names = async name => (await (await fetch(`${bases[name]}/games.json`)).json()).map(game => [game.name, game.listed]);
  let reached = 0;
  rival.on('connection', socket => { reached++; socket.destroy(); });
  await run('without', { MIST_DIR: site });
  assert.deepEqual(await names('without'), [['Ours', undefined], ['Named', undefined]]);
  await refused(t, { site: 'without', address: 'rival.example', port: rivalPort }, /does not connect to that game/);
  assert.equal(read({ MIST_DIR: site, MIST_LISTED_GAMES: 'no' }).games.length, 2);
  assert.equal(reached, 0);
  await run('with', { MIST_DIR: site, MIST_LISTED_GAMES: 'yes' });
  assert.deepEqual(await names('with'), [['Ours', undefined], ['Named', undefined], ['Rival', true], ['Secure', true]]);
  // The name's owner decides where it points. `points` stands for DNS, and what may be reached leads to the rival.
  let points;
  t.mock.method(dns, 'lookup', (name, options, done) => done(null, points.map(address => ({ address, family: net.isIP(address) }))));
  const connect = net.createConnection, tried = [];
  let every;
  t.mock.method(net, 'createConnection', options => connect({ ...options, autoSelectFamily: false, lookup: (name, _, done) =>
    options.lookup(name, { all: false }, (error, address) => {
      if (error) return done(error);
      // Newer versions of Node ask for all addresses and may try each.
      options.lookup(name, { all: true }, (_, found) => { every = found.map(item => item.address); });
      tried.push(address);
      done(null, host, 4);
    }) }));
  const visit = async (addresses, address = 'rival.example') => {
    points = addresses;
    return (await once(open(t, { site: 'with', address, port: rivalPort }), 'close'))[0];
  };
  // A server on the internet has a public address of its own, and neighbours.
  const cards = t.mock.method(os, 'networkInterfaces', () => ({ tun0: [{ address: '203.0.113.5', cidr: null }, { address: '2001:db8:5::5', cidr: null }],
    eth0: [{ address: '198.51.100.9', cidr: '198.51.100.9/29' }, { address: '2001:db8::9', cidr: '2001:db8::9/64' }] }));
  for (const address of ['127.0.0.1', '127.8.8.8', '0.0.0.0', '10.1.2.3', '100.64.0.1', '169.254.169.254', '172.31.0.1', '192.168.1.2',
    '224.0.0.1', '255.255.255.255', '::', '::1', '::ffff:127.0.0.1', '::ffff:a01:203', 'fd00::1', 'fe80::1', '198.51.100.9', '2001:db8::9',
    '::ffff:198.51.100.9', '::ffff:c633:6409', '::127.0.0.1', '64:ff9b::127.0.0.1', '64:ff9b::a01:203', '64:ff9b:1::a01:203', '2002:7f00:1::',
    '198.51.100.10', '64:ff9b::198.51.100.10', '2001:db8::50', '203.0.113.5', '2001:db8:5::5']) {
    assert.equal(await visit([address]), 1011, address);
  }
  assert.equal(await visit(['127.0.0.1'], 'secure.example'), 1011);
  assert.equal(reached, 0);
  await visit(['192.168.1.2', '198.51.100.7', '2001:db8:1::7']);
  assert.deepEqual(every, ['198.51.100.7', '2001:db8:1::7']);
  await visit(['2001:db8:1::7']);
  await visit(['64:ff9b::198.51.100.7']);
  assert.deepEqual(tried, ['198.51.100.7', '2001:db8:1::7', '64:ff9b::198.51.100.7']);
  assert.equal(reached, 3);
  // A service that may not see its addresses refuses these games and stays up.
  cards.mock.mockImplementation(() => { throw new Error('not allowed'); });
  assert.equal(await visit(['198.51.100.7']), 1011);
  assert.equal(reached, 3);
  assert.throws(() => read({ MIST_DIR: site, MIST_LISTED_GAMES: 'yes' }), /needs to see .*AF_NETLINK/);
  cards.mock.restore();
  assert.equal((await fetch(`${bases.with}/listed-rival.png`)).headers.get('content-type'), 'image/png');
  // Without games of its own a site can offer only these.
  write('games.json', []);
  assert.equal(read({ MIST_DIR: site, MIST_LISTED_GAMES: 'yes' }).games.length, 3);
  assert.throws(() => read({ MIST_DIR: site }), /No game is set/);
  assert.throws(() => read({ MIST_DIR: site, MIST_LISTED_GAMES: 'true' }), /MIST_LISTED_GAMES must be yes or no/);
  assert.throws(() => read({ MIST_DIR: site, MIST_LISTED_GAMES: 'yes', MIST_ONLY_GAME: 'tls://game.example:4000' }), /allows one game/);
  fs.rmSync(path.join(site, 'listed.json'));
  assert.throws(() => read({ MIST_DIR: site, MIST_LISTED_GAMES: 'yes' }), /needs a page built/);
});

test('a setting that is not understood stops the server', () => {
  const settings = env => read({ MIST_DIR: folder, ...env });
  assert.equal(settings({}).games.length, 2);
  for (const address of ['', ' ', 'game.example:4000', 'game.example', 'telnet://game.example', 'https://game.example:1',
    'tls://game.example:0', 'tls://game.example:70000', 'tls://a@game.example:1', 'tls://game.example:1/x', 'tls://a.example:1,tls://b.example:1']) {
    assert.throws(() => settings({ MIST_ONLY_GAME: address }), /MIST_ONLY_GAME must be/, address);
  }
  assert.throws(() => settings({ MIST_ONLYGAME: 'tls://game.example:4000' }), /Unknown setting MIST_ONLYGAME/);
  assert.throws(() => settings({ MIST_BEHIND_PROXY: 'true' }), /MIST_BEHIND_PROXY must be yes, no or the number/);
  assert.throws(() => settings({ MIST_BEHIND_PROXY: '0' }), /MIST_BEHIND_PROXY must be/);
  assert.deepEqual(['yes', 'no', undefined, '2'].map(value => settings({ MIST_BEHIND_PROXY: value }).proxy), [1, 0, 0, 2]);
  assert.throws(() => settings({ MIST_ONLY_GAME_NAME: 'Mine' }), /needs MIST_ONLY_GAME/);
  assert.throws(() => read({ MIST_DIR: path.join(folder, 'none') }), /MIST_DIR must be/);
  // Players could only reach the first of two games with one address.
  const twice = fs.mkdtempSync(path.join(folder, 'twice-'));
  const list = (...games) => fs.writeFileSync(path.join(twice, 'games.json'), JSON.stringify(games));
  const one = { name: 'Safe', host: 'game.example', port: 4000, tls: true };
  for (const other of [{ port: 4000 }, { host: 'Game.Example' }, { port: '4000' }]) {
    list(one, { ...one, name: 'Plain', tls: false, ...other });
    assert.throws(() => read({ MIST_DIR: twice }), /lists game\.example:4000 twice, as "Safe" and "Plain"/, JSON.stringify(other));
    assert.throws(() => read({ MIST_DIR: twice, MIST_ONLY_GAME: 'tls://game.example:4000' }), /twice/);
  }
  list(one, { ...one, port: 4001 }, { ...one, host: 'other.example' });
  assert.equal(read({ MIST_DIR: twice }).games.length, 3);
  // The listed game's other settings are kept, however its host is written.
  list({ ...one, host: 'Game.Example', passkey });
  assert.deepEqual(read({ MIST_DIR: twice, MIST_ONLY_GAME: 'tls://game.example:4000' }).games[0].passkey, passkey);
  // A new build names no games. The server must not start and look broken.
  const fresh = fs.mkdtempSync(path.join(folder, 'fresh-'));
  fs.writeFileSync(path.join(fresh, 'games.json'), '[]');
  assert.throws(() => read({ MIST_DIR: fresh }), /No game is set\. Set MIST_ONLY_GAME=/);
  assert.equal(read({ MIST_DIR: fresh, MIST_ONLY_GAME: 'tls://game.example:4000' }).games[0].name, 'game.example');
  const { only, games } = settings({ MIST_ONLY_GAME: 'tls://Game.Example:4000', MIST_ONLY_GAME_NAME: 'Mine' });
  assert.equal(only, true);
  assert.deepEqual(games, [{ name: 'Mine', host: 'game.example', port: 4000, tls: true }]);
});

test('a TLS game with an untrusted certificate is refused', async t => {
  const key = path.join(folder, 'key.pem'), cert = path.join(folder, 'cert.pem');
  execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1', '-subj', '/CN=localhost',
    '-keyout', key, '-out', cert], { stdio: 'ignore' });
  const game = tls.createServer({ key: fs.readFileSync(key), cert: fs.readFileSync(cert) }, socket => socket.write('Welcome'));
  game.on('tlsClientError', () => {});
  game.listen(0, host);
  await once(game, 'listening');
  t.after(() => game.close());
  const { port } = game.address();
  await run('tls', { MIST_ONLY_GAME: `tls://localhost:${port}` });
  const ws = open(t, { site: 'tls', address: 'localhost', port });
  ws.on('message', () => assert.fail('nothing may pass'));
  const [code, why] = await once(ws, 'close');
  assert.equal(code, 1011);
  assert.equal(String(why), 'The game could not be reached');
});

test('either side leaving ends the other', async t => {
  const first = await play(t);
  first.socket.end('Bye');
  await once(first.ws, 'close');
  assert.equal(String(first.got.player), 'Bye');
  const second = await play(t);
  second.ws.terminate();
  await once(second.socket, 'close');
});

test('players on one server never see each other', async t => {
  const players = [];
  for (let i = 0; i < 20; i++) players.push(await play(t));
  const name = i => `<player ${i}>`;
  // Every game and every player speaks at once, in pieces.
  for (let part = 0; part < 10; part++) {
    players.forEach(({ ws, socket }, i) => {
      ws.send(Buffer.from(name(i)));
      socket.write(name(i));
    });
    await new Promise(done => setTimeout(done, 2));
  }
  const whole = i => name(i).repeat(10);
  await Promise.all(players.flatMap(({ until }, i) => [until('player', whole(i)), until('mud', whole(i))]));
  players.forEach(({ got }, i) => {
    assert.equal(got.player.toString(), whole(i));
    assert.equal(got.mud.toString(), whole(i));
  });
  // One leaves, the others play on.
  const left = once(players[0].socket, 'close');
  players[0].ws.close();
  await left;
  for (const { ws, socket, until } of players.slice(1)) {
    assert.equal(ws.readyState, ws.OPEN);
    socket.write('still here');
    await until('player', 'still here');
  }
});

test('files have their type, policy and version', async () => {
  const get = (name, headers = {}) => fetch(bases.open + name, { headers });
  const page = await get('/');
  assert.equal(await page.text(), '<p>M*st</p>');
  assert.match(page.headers.get('content-security-policy'), /default-src 'none'/);
  const wasm = await get('/mist_client.wasm');
  assert.equal(await wasm.text(), 'wasm');
  assert.equal(wasm.headers.get('content-encoding'), 'gzip');
  assert.equal(wasm.headers.get('content-type'), 'application/wasm');
  const tag = wasm.headers.get('etag');
  assert.match(tag, /^W\//);
  assert.equal((await get('/mist_client.wasm', { 'if-none-match': tag })).status, 304);
  assert.equal((await get('/mist_client.wasm', { 'if-none-match': `"other", ${tag}` })).status, 304);
  const plain = await get('/mist_client.wasm', { 'accept-encoding': 'identity' });
  assert.equal(plain.headers.get('content-encoding'), null);
  assert.equal(await plain.text(), 'wasm');
  assert.equal((await get('/none.js')).status, 404);
  assert.notEqual((await get('/..%2fserver.js')).status, 200);
});

test('many visitors share one copy of a file, and a new version replaces it', { timeout: 20000 }, async t => {
  const big = path.join(folder, 'big.wasm');
  const size = 16 * 1024 * 1024;
  fs.writeFileSync(big, Buffer.alloc(size, 'a'));
  let reads = 0;
  const { readFile } = fs.promises;
  t.after(() => { fs.promises.readFile = readFile; });
  fs.promises.readFile = (...args) => { reads++; return readFile(...args); };
  // Some leave before the end. That must not disturb the others.
  const { port } = new URL(bases.open);
  for (let i = 0; i < 5; i++) {
    const socket = net.connect(port, host);
    t.after(() => socket.destroy());
    socket.write(`GET /big.wasm HTTP/1.1\r\nHost: ${host}\r\n\r\n`);
    await once(socket, 'data');
    socket.destroy();
  }
  const get = async () => Buffer.from(await (await fetch(`${bases.open}/big.wasm`)).arrayBuffer());
  for (const body of await Promise.all(Array.from({ length: 5 }, get))) assert.ok(body.equals(Buffer.alloc(size, 'a')));
  assert.equal(reads, 1);
  fs.writeFileSync(big, 'the next version');
  assert.equal((await get()).toString(), 'the next version');
  assert.equal(reads, 2);
  fs.rmSync(big);
  assert.equal((await fetch(`${bases.open}/big.wasm`)).status, 404);
});

test('a block over the limit is dropped whole', () => {
  let dropped = 0;
  const pass = () => false;
  const rewriter = new Rewriter(4, { negotiation: pass, subnegotiation: pass, tooLong: () => { dropped++; } });
  const fits = bytes([IAC, SB, GMCP], '1234', [IAC, SE]);
  assert.deepEqual(rewriter.push(bytes(fits, [IAC, SB, GMCP], '12345', [IAC, SE], 'on')), bytes(fits, 'on'));
  assert.equal(dropped, 1);
});

test('unfinished blocks take little more memory than their bytes', () => {
  const pass = () => false;
  const { heapUsed, arrayBuffers } = process.memoryUsage();
  const open = [];
  for (let i = 0; i < 20; i++) {
    const rewriter = new Rewriter(1024 * 1024, { negotiation: pass, subnegotiation: pass });
    rewriter.push(bytes([IAC, SB, GMCP], 'x'.repeat(1024 * 1024)));
    open.push(rewriter);
  }
  const now = process.memoryUsage();
  const used = now.heapUsed - heapUsed + now.arrayBuffers - arrayBuffers;
  assert.ok(used < 100 * 1024 * 1024, `${used} bytes for ${open.length} blocks`);
  assert.equal(open[0].push(Buffer.from([IAC, SE])).length, 1024 * 1024 + 5);
});

test('a few bytes left of a chunk do not keep the whole chunk', () => {
  const pass = () => false;
  const rewriter = new Rewriter(1024 * 1024, { negotiation: pass, subnegotiation: () => true });
  const rest = rewriter.push(bytes([IAC, SB, GMCP], 'x'.repeat(60000), [IAC, SE], 'left'));
  assert.equal(String(rest), 'left');
  assert.ok(rest.buffer.byteLength < 60000, `${rest.buffer.byteLength} bytes are kept`);
});

test('many tiny messages that a player does not take stop the game', () => {
  const taken = [], calls = [];
  const game = { mud: { on() {}, pause: () => calls.push('pause'), resume: () => calls.push('resume') }, waiting: () => 0 };
  const paced = pace({ bufferedAmount: 0, send: (message, done) => taken.push(done) }, game);
  for (let i = 0; i < 1000; i++) paced.send('x');
  paced.check();
  assert.equal(calls.pop(), 'resume');
  for (let i = 0; i < 1000; i++) paced.send('x');
  paced.check();
  assert.equal(calls.pop(), 'pause');
  taken.forEach(done => done());
  assert.equal(calls.pop(), 'resume');
});

test('answers to a game leave together and count until they are gone', async t => {
  const game = dial({ host, port: mudPort, tls: false }, null, {});
  t.after(() => game.mud.destroy());
  await once(game.mud, 'connect');
  const written = [];
  game.mud.write = (data, done) => written.push({ data, done });
  const questions = Buffer.alloc(3000, Buffer.from([IAC, DO, ENVIRON]));
  for (let i = 0; i < 20; i++) game.read(questions);
  assert.equal(written.length, 20);
  assert.deepEqual(written[0].data, Buffer.alloc(3000, Buffer.from([IAC, WONT, ENVIRON])));
  assert.ok(game.waiting() >= 20 * 1024, `${game.waiting()} for 20 messages`);
  written.forEach(({ done }) => done());
  assert.equal(game.waiting(), 0);
});

test('a stream of commands does not hold up the server', () => {
  const pass = () => false;
  const chunk = 64 * 1024, chunks = 640;
  // Compared with plain text of the same size, so a slow computer passes too.
  const time = input => {
    const rewriter = new Rewriter(8192, { negotiation: pass, subnegotiation: pass });
    const start = process.hrtime.bigint();
    for (let i = 0; i < chunks; i++) assert.equal(rewriter.push(input).length, chunk);
    return Number(process.hrtime.bigint() - start) / 1e6;
  };
  const text = Buffer.alloc(chunk, 'a');
  time(text);
  const plain = time(text);
  for (const input of [Buffer.alloc(chunk, IAC), Buffer.alloc(chunk, Buffer.from([IAC, 241]))]) {
    const took = time(input);
    assert.ok(took < plain * 8 + 50, `${took} ms against ${plain} ms`);
  }
});

test('commands come out the same however they are cut', () => {
  const pass = () => false;
  const input = bytes('a', [IAC, IAC], 'b', [IAC, IAC, IAC, WILL, ECHO, IAC, IAC, IAC, 241],
    [IAC, SB, GMCP, IAC, IAC, 1, IAC, SE], 'c', [IAC, IAC]);
  for (let size = 1; size <= input.length; size++) {
    const rewriter = new Rewriter(8192, { negotiation: pass, subnegotiation: pass });
    const out = [];
    for (let i = 0; i < input.length; i += size) out.push(rewriter.push(input.subarray(i, i + size)));
    assert.deepEqual(Buffer.concat(out), input, `in pieces of ${size}`);
  }
});

test('one address can only have so many games open', { timeout: 10000 }, async t => {
  await run('few', { MIST_MAX_PER_ADDRESS: '2' });
  const from = address => {
    const ws = new WebSocket(`${bases.few.replace('http', 'ws')}/gateway?host=${host}&port=${mudPort}`,
      { origin: bases.few, headers: { 'x-forwarded-for': address } });
    t.after(() => ws.terminate());
    return ws;
  };
  const joined = async address => {
    const arrived = once(mud, 'connection');
    const ws = from(address);
    await arrived;
    return ws;
  };
  const first = await joined('203.0.113.5');
  await joined('198.51.100.1, 203.0.113.5');
  const [code, reason] = await once(from('203.0.113.5'), 'close');
  assert.equal(code, 1008);
  assert.match(String(reason), /Too many games/);
  await joined('203.0.113.6');
  first.close();
  await once(first, 'close');
  await joined('203.0.113.5');
});

test('behind a web server elsewhere each player still counts alone', { timeout: 10000 }, async t => {
  // Not this computer's own address, as in a container.
  const outside = Object.values(os.networkInterfaces()).flat().find(found => found.family === 'IPv4' && !found.internal)?.address;
  if (!outside) return t.skip('this computer has no other address');
  for (const [site, more, refused] of [['direct', {}, true], ['proxied', { MIST_BEHIND_PROXY: 'yes' }, false]]) {
    await run(site, { MIST_HOST: '0.0.0.0', MIST_MAX_PER_ADDRESS: '1', ...more });
    const base = bases[site].replace(host, outside);
    const outcome = async player => {
      const ws = new WebSocket(`${base.replace('http', 'ws')}/gateway?host=${host}&port=${mudPort}`,
        { origin: base, headers: { 'x-forwarded-for': player } });
      t.after(() => ws.terminate());
      return Promise.race([once(ws, 'close').then(() => 'refused'), once(mud, 'connection').then(() => 'playing')]);
    };
    assert.equal(await outcome('203.0.113.5'), 'playing');
    assert.equal(await outcome('203.0.113.6'), refused ? 'refused' : 'playing', site);
  }
});

test('an address is told apart as its owner', () => {
  const of = (remoteAddress, forwarded, proxy) =>
    caller({ socket: { remoteAddress }, headers: { 'x-forwarded-for': forwarded } }, proxy);
  assert.equal(of('203.0.113.5', '198.51.100.1'), '203.0.113.5');
  assert.equal(of('::ffff:203.0.113.5'), '203.0.113.5');
  assert.equal(of('::ffff:127.0.0.1', 'made up, 203.0.113.5'), '203.0.113.5');
  assert.equal(of('::1', '2001:db8:0:1::5'), of('::1', '2001:0db8::1:ffff:0:0:9'));
  assert.notEqual(of('::1', '2001:db8:0:1::5'), of('::1', '2001:db8:0:2::5'));
  assert.equal(of('127.0.0.1', '203.0.113.5:5000'), '203.0.113.5');
  assert.equal(of('127.0.0.1', '[2001:db8:0:1::5]:5000'), of('::1', '2001:db8:0:1::5'));
  assert.equal(of('127.0.0.1'), null);
  assert.equal(of('127.0.0.1', 'nonsense'), null);
  // In a container the web server has another address than this computer.
  assert.equal(of('172.17.0.1', '203.0.113.5'), '172.17.0.1');
  assert.equal(of('172.17.0.1', 'made up, 203.0.113.5', true), '203.0.113.5');
  assert.equal(of('172.17.0.1', undefined, true), null);
  // A CDN and then a web server: the last address is the CDN's.
  assert.equal(of('172.17.0.1', 'made up, 203.0.113.5, 198.51.100.1', 2), '203.0.113.5');
  assert.equal(of('172.17.0.1', '203.0.113.5', 2), '203.0.113.5');
  assert.equal(of('172.17.0.1', undefined, 2), null);
});

// The desktop client's side of a passkey sign-in, up to `pending`. `events` has
// every message, and `next` waits for the one after those already read.
async function desktop(t, { site = 'keyed', begin = {}, headers } = {}) {
  const ws = new WebSocket(`${bases[site].replace('http', 'ws')}/?host=${host}&port=${mudPort}`, { headers });
  t.after(() => ws.terminate());
  const verifier = crypto.randomBytes(32).toString('base64url');
  const client = { ws, verifier, events: [], state: crypto.randomBytes(32).toString('base64url') };
  let read = 0;
  ws.on('message', (data, binary) => {
    assert.ok(!binary);
    client.events.push(JSON.parse(data));
  });
  client.closed = once(ws, 'close');
  client.send = message => ws.send(JSON.stringify(message));
  client.next = async () => {
    for (let tries = 0; client.events.length <= read; tries++) {
      assert.ok(tries < 200, 'the gateway said nothing');
      await new Promise(done => setTimeout(done, 10));
    }
    return client.events[read++];
  };
  client.redeem = code => client.send({ type: 'desktop.redeem', code, verifier });
  await once(ws, 'open');
  if (!begin) return client;
  const challenge = crypto.createHash('sha256').update(verifier).digest('base64url');
  client.send({ type: 'desktop.begin', port: 4567, state: client.state, challenge, ...begin });
  if (Object.keys(begin).length) return client;
  const { id, ...pending } = await client.next();
  assert.deepEqual(pending, { type: 'desktop.pending', echo: true, gmcp: true });
  assert.match(id, /^[0-9a-f]{64}$/);
  return Object.assign(client, { id });
}

// The page's side: the status, and the answer if there is one.
async function post(name, body, { site = 'keyed', ...headers } = {}) {
  const reply = await fetch(`${bases[site]}/desktop/${name}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', origin: bases[site], ...headers },
    body: typeof body === 'string' ? body : JSON.stringify(body),
  });
  assert.equal(reply.headers.get('cache-control'), 'no-store');
  assert.equal(reply.headers.get('access-control-allow-origin'), null);
  return [reply.status, await reply.json()];
}
const tickets = { ticket, account: 'Mabel', character: 'Seahorse' };
const finish = async ({ id }, options) => (await post('finish', { id, ...tickets }, options))[1].code;

// A client that has sent its code, and the game that it now reaches.
async function redeeming(t, options) {
  const client = await desktop(t, options);
  const code = await finish(client, options);
  const arrived = once(mud, 'connection');
  client.redeem(code);
  const [socket] = await arrived;
  t.after(() => socket.destroy());
  socket.on('error', () => {});
  Object.assign(client, { code, socket });
  client.got = Buffer.alloc(0);
  socket.on('data', data => { client.got = Buffer.concat([client.got, data]); });
  client.until = async text => {
    for (let tries = 0; !client.got.includes(text); tries++) {
      assert.ok(tries < 200, `the game never received ${text}: ${client.got.toString('latin1')}`);
      await new Promise(done => setTimeout(done, 10));
    }
  };
  return client;
}

const accepted = bytes([IAC, SB, ENVIRON], '0 0 8 1 passkey', [IAC, SE]);

// One that is in the game. `before` arrives ahead of the prompt.
async function signedIn(t, before = '') {
  const client = await redeeming(t);
  client.socket.write(bytes(before, 'Name: '));
  await client.until('\r\n');
  client.sent = client.got;
  client.got = Buffer.alloc(0);
  client.socket.write(accepted);
  assert.deepEqual(await client.next(), { type: 'desktop.accepted' });
  return client;
}

test('a desktop client signs in with the ticket from the browser', async t => {
  let reached = 0;
  const count = () => { reached++; };
  mud.on('connection', count);
  t.after(() => mud.off('connection', count));
  const client = await desktop(t);
  assert.deepEqual(await post('attempt', { id: client.id }), [200, { name: 'Ours', api: passkey.api }]);
  const [status, { code, ...rest }] = await post('finish', { id: client.id, ...tickets });
  assert.deepEqual([status, rest], [200, { port: 4567, state: client.state }]);
  assert.match(code, /^[0-9a-f]{64}$/);
  // Used once.
  for (const name of ['attempt', 'finish']) assert.deepEqual(await post(name, { id: client.id, ...tickets }), [410, {}]);
  assert.equal(reached, 0, 'the game is not called before the code');
  const arrived = once(mud, 'connection');
  client.redeem(code);
  const [socket] = await arrived;
  let got = Buffer.alloc(0);
  socket.on('data', data => { got = Buffer.concat([got, data]); });
  socket.write(bytes([IAC, DO, ENVIRON], 'Welcome\r\nNa'));
  await once(socket, 'data');
  assert.deepEqual(got, Buffer.from([IAC, WILL, ENVIRON]));
  socket.write('me: ');
  while (!got.includes('\r\n')) await once(socket, 'data');
  assert.deepEqual(got.subarray(3), redeemed);
  socket.write(bytes('Not for the player', accepted, 'Hello'));
  assert.deepEqual(await client.next(), { type: 'desktop.accepted' });
  assert.deepEqual(await client.next(), { type: 'text', data: 'Hello' });
  assert.equal(client.events.length, 3);
  assert.ok(!JSON.stringify(client.events).includes(ticket));
  socket.end('Bye');
  assert.deepEqual(await client.next(), { type: 'text', data: 'Bye' });
  assert.equal((await client.closed)[0], 1000);
});

test('a game that does not take the desktop ticket ends the sign-in', async t => {
  for (const refusal of [bytes('Password: ', [IAC, WILL, ECHO]), Buffer.from('No.\r\nName: '), null]) {
    const client = await redeeming(t);
    client.socket.write('Name: ');
    await client.until('\r\n');
    const left = once(client.socket, 'close');
    if (refusal) client.socket.write(refusal);
    else client.socket.end();
    assert.deepEqual(await client.next(), { type: 'desktop.refused' });
    await client.closed;
    await left;
    assert.equal(client.events.length, 2, 'nothing that the game said');
  }
});

test('a sign-in needs the code and the verifier of its own connection', { timeout: 10000 }, async t => {
  let reached = 0;
  const count = () => { reached++; };
  mud.on('connection', count);
  t.after(() => mud.off('connection', count));
  const fails = async (client, message) => {
    client.send({ type: 'desktop.redeem', ...message });
    assert.deepEqual(await client.next(), { type: 'desktop.refused' });
    await client.closed;
    assert.equal((await post('attempt', { id: client.id }))[0], 410);
  };
  for (const change of [{ verifier: 'x'.repeat(43) }, { verifier: undefined }, { code: '0'.repeat(64) }, { code: '' }, { code: undefined }]) {
    const client = await desktop(t);
    await fails(client, { code: await finish(client), verifier: client.verifier, ...change });
  }
  // The code of another attempt.
  const [one, other] = [await desktop(t), await desktop(t)];
  assert.notEqual(one.id, other.id);
  const codes = [await finish(one), await finish(other)];
  await fails(one, { code: codes[1], verifier: one.verifier });
  await fails(other, { code: codes[0], verifier: other.verifier });
  // Before the browser has finished.
  const early = await desktop(t);
  await fails(early, { code: '0'.repeat(64), verifier: early.verifier });
  assert.equal(reached, 0);
});

test('a code works once', async t => {
  const client = await signedIn(t);
  client.redeem(client.code);
  const [status, why] = await client.closed;
  assert.equal(status, 1008);
  assert.equal(String(why), 'Unexpected data');
});

test('each step of a desktop sign-in has a time limit', { timeout: 10000 }, async t => {
  const site = 'quick';
  const silent = await desktop(t, { site, begin: null });
  const late = async client => assert.match(String((await client.closed)[1]), /took too long/);
  await late(silent);
  const client = await desktop(t, { site });
  await late(client);
  assert.equal((await post('attempt', { id: client.id }, { site }))[0], 410);
  // Also with the browser's part done.
  const waiting = await desktop(t, { site });
  await finish(waiting, { site });
  await late(waiting);
  // The game never asks for a name.
  const stuck = await redeeming(t, { site });
  stuck.socket.write('Welcome');
  assert.deepEqual(await stuck.next(), { type: 'desktop.refused' });
  await stuck.closed;
});

test('the time limits end when the player is in the game', async t => {
  const client = await redeeming(t, { site: 'quick' });
  client.socket.write('Name: ');
  await client.until('\r\n');
  client.socket.write(accepted);
  await client.next();
  await new Promise(done => setTimeout(done, 500));
  client.socket.write('Still here');
  assert.deepEqual(await client.next(), { type: 'text', data: 'Still here' });
});

test('only so many desktop sign-ins wait at once', async t => {
  const site = 'two';
  const clients = [await desktop(t, { site }), await desktop(t, { site })];
  const third = await desktop(t, { site, begin: { port: 4568 } });
  assert.equal((await third.closed)[0], 1013);
  clients[0].ws.close();
  await clients[0].closed;
  // One that has reached the game makes room too.
  await redeeming(t, { site });
  await desktop(t, { site });
});

test('one network cannot take every waiting desktop sign-in', { timeout: 5000 }, async t => {
  const from = (address, begin) => desktop(t, { site: 'near', begin, headers: { 'x-forwarded-for': address } });
  const first = await from('2001:db8:1:1::1');
  await from('2001:db8:1:2::1');
  const third = await from('2001:db8:1:3::1', { port: 4568 });
  assert.equal((await third.closed)[0], 1013);
  for (const address of ['2001:db8:2::1', '192.0.2.1', '192.0.2.2', '192.0.2.1']) await from(address);
  const fourth = await from('192.0.2.1', { port: 4568 });
  assert.equal((await fourth.closed)[0], 1013);
  first.ws.close();
  await first.closed;
  await from('2001:db8:1:3::1');
});

test('waiting sign-ins have a limit too when games have none', { timeout: 5000 }, async t => {
  await run('unlimited', { MIST_MAX_PER_ADDRESS: '0' }, { limits: { near: 2 }, games: [{ name: 'Ours', host, port: mudPort, passkey }] });
  const from = begin => desktop(t, { site: 'unlimited', begin, headers: { 'x-forwarded-for': '203.0.113.6' } });
  await from();
  await from();
  const third = await from({ port: 4568 });
  assert.equal((await third.closed)[0], 1013);
});

test('open desktop sign-ins count for the address', { timeout: 5000 }, async t => {
  await run('fewer', { MIST_MAX_PER_ADDRESS: '1' }, { games: [{ name: 'Ours', host, port: mudPort, passkey }] });
  const headers = { 'x-forwarded-for': '203.0.113.5' };
  const first = await desktop(t, { site: 'fewer', headers });
  const second = await desktop(t, { site: 'fewer', headers, begin: null });
  assert.match(String((await second.closed)[1]), /Too many games/);
  first.ws.close();
  await first.closed;
  await desktop(t, { site: 'fewer', headers });
});

test('a desktop sign-in starts only from the client and for a game with passkeys', { timeout: 5000 }, async t => {
  const why = async options => String((await (await desktop(t, { begin: null, ...options })).closed)[1]);
  // Also from the gateway's own page.
  for (const origin of [bases.keyed, 'https://elsewhere.example', 'null', '']) {
    assert.equal(await why({ headers: { origin } }), 'Wrong origin', origin);
  }
  assert.match(await why({ site: 'open' }), /no passkey login/);
  const other = new WebSocket(`${bases.keyed.replace('http', 'ws')}/?host=other.example&port=1`);
  assert.match(String((await once(other, 'close'))[1]), /no passkey login/);
  const elsewhere = new WebSocket(`${bases.keyed.replace('http', 'ws')}/desktop?host=${host}&port=${mudPort}`);
  assert.match((await once(elsewhere, 'error'))[0].message, /400/);
});

test('anything unexpected from a desktop client ends the connection', { timeout: 10000 }, async t => {
  const ends = async (client, what) => assert.equal((await client.closed)[0], 1008, what);
  for (const begin of [{ port: 1023 }, { port: 65536 }, { port: '4567' }, { port: 4567.5 }, { state: 'x' }, { state: ['x'.repeat(43)] },
    { state: '='.repeat(43) }, { challenge: 'x'.repeat(44) }, { type: 'input', data: 'hi' }, { type: 'desktop.redeem' }, { more: 'x'.repeat(1024) }]) {
    const client = await desktop(t, { begin });
    await ends(client, JSON.stringify(begin));
    assert.deepEqual(client.events, []);
  }
  for (const frame of ['{', 'null', '7', Buffer.from('{}')]) {
    const client = await desktop(t, { begin: null });
    client.ws.send(frame);
    await ends(client, String(frame));
  }
  const binary = await desktop(t, { begin: null });
  binary.ws.send(Buffer.from(JSON.stringify({ type: 'desktop.begin', port: 4567, state: 'x'.repeat(43), challenge: 'x'.repeat(43) })));
  await ends(binary, 'a binary frame');
  const twice = await desktop(t);
  twice.send({ type: 'desktop.begin', port: 4567, state: twice.state, challenge: twice.state });
  await ends(twice, 'a second start');
  for (const message of [{ type: 'other' }, { type: 'input' }, { type: 'input', data: ['x'] }, { type: 'gmcp', raw: {} }]) {
    const client = await signedIn(t);
    const left = once(client.socket, 'close');
    client.send(message);
    await ends(client, JSON.stringify(message));
    await left;
    assert.equal(client.got.length, 0);
  }
});

test('the desktop page alone may post, and only what fits', { timeout: 5000 }, async t => {
  const client = await desktop(t);
  const { id } = client;
  for (const name of ['attempt', 'finish']) {
    const status = async (body, headers) => (await post(name, body, headers))[0];
    const good = { id, ...tickets };
    assert.equal(await status(good, { origin: 'https://elsewhere.example' }), 403);
    assert.equal(await status(good, { origin: 'null' }), 403);
    assert.equal(await status(good, { 'content-type': 'text/plain' }), 415);
    assert.equal(await status({ ...good, more: 'x'.repeat(5000) }), 413);
    for (const bad of ['{', 'null', {}, { ...good, id: [id] }, { ...good, id: id.slice(1) }]) assert.equal(await status(bad), 400);
    assert.equal(await status({ ...good, id: '0'.repeat(64) }), 410);
    assert.equal((await fetch(`${bases.keyed}/desktop/${name}`)).status, 405);
  }
  // Browsers name the origin of every post.
  const [bare] = await once(require('node:http').request(`${bases.keyed}/desktop/attempt`,
    { method: 'POST', headers: { 'content-type': 'application/json' } }).end(JSON.stringify({ id })), 'response');
  bare.resume();
  assert.equal(bare.statusCode, 403);
  for (const bad of [{ ticket: 'x' }, { account: 'mabel\r\nshout' }, { character: 'a b' }]) {
    assert.equal((await post('finish', { id, ...tickets, ...bad }))[0], 400);
  }
  assert.equal((await post('other', { id }))[0], 404);
  // None of that used the attempt up.
  assert.match(await finish(client), /^[0-9a-f]{64}$/);
});

test('the desktop page has the policy of the others', async () => {
  fs.writeFileSync(path.join(folder, 'desktop.html'), 'Sign in');
  const page = await fetch(`${bases.keyed}/desktop`);
  assert.equal(await page.text(), 'Sign in');
  assert.match(page.headers.get('content-type'), /^text\/html/);
  assert.match(page.headers.get('content-security-policy'), /connect-src 'self' https:\/\/website\.example;.*frame-ancestors 'self'/);
  assert.equal(page.headers.get('referrer-policy'), 'no-referrer');
});

test('a desktop client that leaves takes its attempt and its game along', async t => {
  const client = await desktop(t);
  client.ws.terminate();
  await client.closed;
  let status;
  for (let tries = 0; status !== 410 && tries < 100; tries++) [status] = await post('attempt', { id: client.id });
  assert.equal(status, 410);
  const halfway = await redeeming(t);
  const left = once(halfway.socket, 'close');
  halfway.ws.terminate();
  await left;
  const inside = await signedIn(t);
  const ended = once(inside.socket, 'close');
  inside.ws.close();
  await ended;
});

test('the desktop client gets text, echo and GMCP in their order', async t => {
  const client = await signedIn(t);
  const gmcp = text => bytes([IAC, SB, GMCP], text, [IAC, SE]);
  const { socket } = client;
  // Not agreed yet, so it is not for the client.
  socket.write(gmcp('Early {}'));
  socket.write(bytes('One ', [IAC, WILL, GMCP], gmcp('Char.Vitals {"name":"ü"}'), 'two', [IAC, 249], [IAC, WILL, ECHO], [IAC, WILL, ECHO],
    ' three', [IAC, WONT, ECHO], [IAC, WILL, 86], [IAC, WILL, 24], [IAC, DO, 31], [IAC, WONT, 24], 'end'));
  for (const expected of [{ type: 'text', data: 'One ' }, { type: 'gmcp', raw: 'Char.Vitals {"name":"ü"}' }, { type: 'text', data: 'two' },
    { type: 'desktop.echo', hidden: true }, { type: 'text', data: ' three' }, { type: 'desktop.echo', hidden: false }, { type: 'text', data: 'end' }]) {
    assert.deepEqual(await client.next(), expected);
  }
  await client.until(Buffer.from([WONT, 31]));
  assert.deepEqual(client.got, Buffer.from([IAC, DO, GMCP, IAC, DO, ECHO, IAC, DONT, ECHO, IAC, DONT, 86, IAC, DONT, 24, IAC, WONT, 31]));
  // Letters in pieces, with a command in the middle of one.
  for (const byte of bytes('ä€', [0xf0, 0x9f, IAC, 249, 0x90, 0x9f], '!')) {
    socket.write(Buffer.from([byte]));
    await new Promise(done => setTimeout(done, 5));
  }
  let text = '';
  while (!text.endsWith('!')) text += (await client.next()).data;
  assert.equal(text, 'ä€🐟!');
  // The client would close the connection at so long a message.
  socket.write(bytes(gmcp(`Long "${'\\'.repeat(1024 * 1024 - 10)}"`), 'a', [IAC, IAC], 'b'));
  assert.deepEqual(await client.next(), { type: 'text', data: 'ab' });
});

test('a game that keeps switching ECHO does not flood the desktop client', { timeout: 10000 }, async t => {
  const client = await signedIn(t);
  client.socket.write(bytes(Buffer.alloc(6e6, Buffer.from([IAC, WILL, ECHO, IAC, WONT, ECHO])), 'end'));
  while (!client.events.some(({ data }) => data === 'end')) await once(client.ws, 'message');
  // One for each chunk at most.
  assert.ok(client.events.length < 2000, `${client.events.length} messages`);
  assert.equal(client.events.filter(({ type }) => type === 'desktop.echo').at(-1)?.hidden ?? false, false);
});

test('a game that asks and never reads the answers has to wait', { timeout: 30000 }, async t => {
  const browser = await play(t, 'keyed');
  const { socket } = await signedIn(t);
  for (const game of [browser.socket, socket]) {
    game.removeAllListeners('data');
    game.pause();
    // More than the system's own buffers hold.
    const questions = Buffer.alloc(3 * 16384, Buffer.from([IAC, DO, ENVIRON])), most = 120e6;
    let sent = 0, before = -1;
    const ask = () => {
      while (sent < most) {
        sent += questions.length;
        if (!game.write(questions)) return game.once('drain', ask);
      }
    };
    ask();
    while (sent !== before) {
      before = sent;
      await new Promise(done => setTimeout(done, 1000));
    }
    assert.ok(sent < most, 'the gateway took it all');
    game.destroy();
  }
});

test('what a game agreed on before the ticket still counts after it', async t => {
  const client = await redeeming(t);
  const { socket } = client;
  socket.write(bytes([IAC, WILL, ECHO, IAC, WILL, GMCP, IAC, SB, GMCP], 'Early {}', [IAC, SE], 'Name: '));
  await client.until('\r\n');
  socket.write(bytes(accepted, [IAC, SB, GMCP], 'Room {}', [IAC, SE]));
  for (const expected of [{ type: 'desktop.accepted' }, { type: 'desktop.echo', hidden: true }, { type: 'gmcp', raw: 'Room {}' }]) {
    assert.deepEqual(await client.next(), expected);
  }
});

test('a desktop client sends lines and GMCP, and no Telnet of its own', async t => {
  const client = await signedIn(t);
  // GMCP waits until the game knows it.
  client.send({ type: 'gmcp', raw: 'Core.Hello {}' });
  client.send({ type: 'gmcp', raw: 'x'.repeat(8193) });
  client.send({ type: 'input', data: 'say ÿú$ü\r\n' });
  await client.until('\r\n');
  assert.deepEqual(client.got, Buffer.from('say ÿú$ü\r\n'));
  client.got = Buffer.alloc(0);
  client.socket.write(bytes([IAC, DO, GMCP]));
  await client.until(Buffer.from([IAC, SE]));
  client.send({ type: 'gmcp', raw: 'Map.Sync {}' });
  await client.until('Map.Sync');
  assert.deepEqual(client.got, bytes([IAC, WILL, GMCP], [IAC, SB, GMCP], 'Core.Hello {}', [IAC, SE], [IAC, SB, GMCP], 'Map.Sync {}', [IAC, SE]));
  // Only a few wait for a game that never knows it.
  const other = await signedIn(t);
  for (let i = 0; i < 100; i++) other.send({ type: 'gmcp', raw: 'Hi' });
  other.send({ type: 'input', data: 'end\r\n' });
  await other.until('end\r\n');
  other.socket.write(bytes([IAC, WILL, GMCP]));
  other.send({ type: 'input', data: 'then\r\n' });
  await other.until('then\r\n');
  await other.until('Hi');
  assert.equal(other.got.toString('latin1').split('Hi').length - 1, 20);
});

test('a slow desktop client or game holds the other side up', { timeout: 20000 }, async t => {
  const client = await signedIn(t);
  const { ws, socket } = client;
  // More than the system's own buffers hold, here and below.
  const size = 48 * 1024 * 1024;
  ws.pause();
  socket.write(Buffer.alloc(size, 'abcdefg\n'));
  await new Promise(done => setTimeout(done, 300));
  assert.ok(socket.writableLength > 0, 'the game waits for the client');
  ws.resume();
  const texts = () => client.events.reduce((sum, { data }) => sum + (data?.length || 0), 0);
  while (texts() < size) await once(ws, 'message');
  assert.equal(texts(), size);
  socket.removeAllListeners('data');
  socket.pause();
  const line = 'x'.repeat(1024 * 1023), lines = 64;
  for (let i = 0; i < lines; i++) client.send({ type: 'input', data: line });
  await new Promise(done => setTimeout(done, 1000));
  assert.ok(ws.bufferedAmount > 0, 'the client waits for the game');
  let got = 0;
  socket.on('data', data => { got += data.length; });
  socket.resume();
  while (got < lines * line.length) await once(socket, 'data');
  assert.equal(got, lines * line.length);
});
