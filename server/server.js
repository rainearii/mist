'use strict';

const http = require('node:http');
const net = require('node:net');
const { WebSocketServer } = require('ws');
const { signIn } = require('./desktop');
const { connect, serve } = require('./gateway');
const { read } = require('./settings');

const HEARTBEAT = 30000;

// Whose connection this is, or null when that cannot be told. A web server on
// this computer, or any with MIST_BEHIND_PROXY, adds the address it was called
// from to the end of X-Forwarded-For. An IPv6 customer has a whole /64, so that counts as one.
function caller(req, proxy) {
  // Some web servers add the port as well: 192.0.2.1:5000 or [2001:db8::1]:5000.
  const plain = address => address.trim().replace(/^\[(.*)\](:\d+)?$/, '$1').replace(/^([\d.]+):\d+$/, '$1')
    .replace(/^::ffff:(?=\d+\.)/i, '');
  let address = plain(req.socket.remoteAddress || '');
  // `proxy` is how many web servers add an address. Anything further left the player can make up.
  if (proxy || address === '::1' || address.startsWith('127.')) {
    const passed = (req.headers['x-forwarded-for'] || '').split(',');
    address = plain(passed[Math.max(0, passed.length - (proxy || 1))]);
  }
  if (net.isIPv4(address)) return address;
  if (!net.isIPv6(address)) return null;
  const [head, tail] = address.split('%')[0].split('::').map(part => part.split(':').filter(Boolean));
  const zeros = tail ? Array(Math.max(0, 8 - head.length - tail.length)).fill('0') : [];
  return [...head, ...zeros, ...(tail || [])].slice(0, 4).map(part => parseInt(part, 16).toString(16)).join(':');
}

function start(settings) {
  const { dir, games } = settings;
  const desktop = signIn(games, settings.limits);
  const pathOf = req => req.url.split('?')[0].slice(1);
  const server = http.createServer((req, res) => {
    const name = pathOf(req);
    if (name.startsWith('desktop/')) return desktop.post(req, res, name.slice('desktop/'.length));
    serve(req, res, name === 'desktop' ? 'desktop.html' : name, dir, games);
  });
  const sockets = new WebSocketServer({ server, maxPayload: 1024 * 1024 });
  // The browser version connects to `gateway`, the desktop client to the site itself.
  sockets.shouldHandle = req => ['gateway', ''].includes(pathOf(req));
  const playing = new Map();
  sockets.on('connection', (ws, req) => {
    const from = caller(req, settings.proxy);
    if (from && settings.perAddress) {
      const open = playing.get(from) || 0;
      if (open >= settings.perAddress) {
        ws.on('error', () => {});
        setTimeout(() => ws.terminate(), 1000).unref();
        return ws.close(1008, 'Too many games are open from your address');
      }
      playing.set(from, open + 1);
      ws.on('close', () => {
        const left = playing.get(from) - 1;
        if (left) playing.set(from, left);
        else playing.delete(from);
      });
    }
    ws.answered = true;
    ws.on('pong', () => { ws.answered = true; });
    if (pathOf(req)) connect(ws, req, games);
    else desktop.connect(ws, req, from);
  });
  // Keeps quiet games open through proxies, and ends those whose player is gone.
  const beat = setInterval(() => {
    for (const ws of sockets.clients) {
      if (!ws.answered) ws.terminate();
      ws.answered = false;
      ws.ping();
    }
  }, HEARTBEAT);
  server.on('close', () => clearInterval(beat));
  return server.listen(settings.port, settings.host);
}

if (require.main === module) {
  let settings;
  try {
    settings = read(process.env);
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
  // The first program in a container does not end by itself when Docker asks it to.
  for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => process.exit());
  start(settings).on('listening', () => {
    const [{ name, host, port, tls }] = settings.games;
    const extra = settings.games.filter(game => game.listed).length;
    console.log(settings.only
      ? `Players can only connect to ${name} (${tls ? 'tls' : 'telnet'}://${host}:${port}).`
      : `Players can choose from ${settings.games.length} games${extra ? `, ${extra} of them listed with M*st` : ''}. To allow only yours, set MIST_ONLY_GAME; see README.md.`);
    console.log(`Listening on http://${settings.host}:${settings.port}/`);
  });
}

module.exports = { caller, start };
