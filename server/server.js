'use strict';

const http = require('node:http');
const net = require('node:net');
const { WebSocketServer } = require('ws');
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
  if (proxy || address === '::1' || address.startsWith('127.')) {
    address = plain((req.headers['x-forwarded-for'] || '').split(',').pop());
  }
  if (net.isIPv4(address)) return address;
  if (!net.isIPv6(address)) return null;
  const [head, tail] = address.split('%')[0].split('::').map(part => part.split(':').filter(Boolean));
  const zeros = tail ? Array(Math.max(0, 8 - head.length - tail.length)).fill('0') : [];
  return [...head, ...zeros, ...(tail || [])].slice(0, 4).map(part => parseInt(part, 16).toString(16)).join(':');
}

function start(settings) {
  const { dir, games } = settings;
  const server = http.createServer((req, res) => serve(req, res, req.url.split('?')[0].slice(1), dir, games));
  const sockets = new WebSocketServer({ server, path: '/gateway', maxPayload: 1024 * 1024 });
  const playing = new Map();
  sockets.on('connection', (ws, req) => {
    const from = settings.perAddress ? caller(req, settings.proxy) : null;
    if (from) {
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
    connect(ws, req, games);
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
    console.log(settings.only
      ? `Players can only connect to ${name} (${tls ? 'tls' : 'telnet'}://${host}:${port}).`
      : `Players can choose from ${settings.games.length} games. To allow only yours, set MIST_ONLY_GAME; see README.md.`);
    console.log(`Listening on http://${settings.host}:${settings.port}/`);
  });
}

module.exports = { caller, start };
