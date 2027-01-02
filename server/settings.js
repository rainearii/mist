'use strict';

const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');

const KNOWN = ['MIST_ONLY_GAME', 'MIST_ONLY_GAME_NAME', 'MIST_DIR', 'MIST_HOST', 'MIST_PORT', 'MIST_MAX_PER_ADDRESS',
  'MIST_BEHIND_PROXY', 'MIST_LISTED_GAMES'];

function onlyGame(address, name, listed) {
  let url;
  try { url = new URL(address); } catch { /* refused below */ }
  const port = Number(url?.port);
  if (!['telnet:', 'tls:'].includes(url?.protocol) || !/^[\w.-]+$/.test(url.hostname) || !port
    || url.username || url.password || !['', '/'].includes(url.pathname) || url.search || url.hash) {
    throw new Error('MIST_ONLY_GAME must be telnet://HOST:PORT or tls://HOST:PORT');
  }
  const host = url.hostname.toLowerCase();
  const known = listed.find(game => game.host.toLowerCase() === host && Number(game.port) === port);
  return { ...known, name: name || known?.name || host, host, port, tls: url.protocol === 'tls:' };
}

// The gateway finds a game by its address, so of two with one address players
// would only ever reach the first, with or without TLS.
function checkAddresses(games) {
  const seen = new Map();
  for (const { name, host, port } of games) {
    const address = `${host}:${Number(port)}`.toLowerCase();
    if (seen.has(address)) {
      throw new Error(`games.json lists ${address} twice, as "${seen.get(address)}" and "${name}". Keep one of them`);
    }
    seen.set(address, name);
  }
}

// The games that asked to be listed with M*st, without those that the host's own
// list has too: its entry may have more settings, such as passkeys.
function listedGames(dir, own) {
  let games;
  try {
    games = JSON.parse(fs.readFileSync(path.join(dir, 'listed.json'), 'utf8'));
  } catch (error) {
    throw new Error(`MIST_LISTED_GAMES needs a page built with this version's tools/webpage.py: ${error.message}`);
  }
  try {
    os.networkInterfaces(); // gateway.js needs them for every visit.
  } catch (error) {
    throw new Error(`MIST_LISTED_GAMES needs to see this computer's network addresses. With systemd, add AF_NETLINK to RestrictAddressFamilies: ${error.message}`);
  }
  const address = ({ host, port }) => `${host}:${Number(port)}`.toLowerCase();
  const known = new Set(own.map(address));
  // Names only: gateway.js checks where they lead.
  return games.filter(game => !net.isIP(game.host) && !known.has(address(game))).map(game => ({ ...game, listed: true }));
}

// Anything that is not understood stops the server. A misspelt MIST_ONLY_GAME
// must not quietly open other games.
function read(env) {
  const unknown = Object.keys(env).filter(name => name.startsWith('MIST_') && !KNOWN.includes(name));
  if (unknown.length) throw new Error(`Unknown setting ${unknown.join(', ')}. The settings are ${KNOWN.join(', ')}`);
  if (env.MIST_ONLY_GAME_NAME && env.MIST_ONLY_GAME === undefined) {
    throw new Error('MIST_ONLY_GAME_NAME needs MIST_ONLY_GAME');
  }
  const include = env.MIST_LISTED_GAMES ?? 'no';
  if (!['yes', 'no'].includes(include)) throw new Error('MIST_LISTED_GAMES must be yes or no');
  if (include === 'yes' && env.MIST_ONLY_GAME !== undefined) {
    throw new Error('MIST_ONLY_GAME allows one game, so MIST_LISTED_GAMES cannot be yes with it');
  }
  const dir = path.resolve(env.MIST_DIR || path.join(__dirname, 'site'));
  let listed;
  try {
    listed = JSON.parse(fs.readFileSync(path.join(dir, 'games.json'), 'utf8'));
  } catch (error) {
    throw new Error(`MIST_DIR must be a folder made by tools/webpage.py: ${error.message}`);
  }
  checkAddresses(listed);
  const only = env.MIST_ONLY_GAME !== undefined;
  const games = only ? [onlyGame(env.MIST_ONLY_GAME, env.MIST_ONLY_GAME_NAME, listed)] : listed;
  if (include === 'yes') games.push(...listedGames(dir, games));
  if (!games.length) {
    throw new Error('No game is set. Set MIST_ONLY_GAME=tls://HOST:PORT to your game, or list games in games.json; see README.md');
  }
  const most = env.MIST_MAX_PER_ADDRESS ?? '20';
  if (!/^\d{1,6}$/.test(most)) throw new Error('MIST_MAX_PER_ADDRESS must be a number; 0 means no limit');
  const proxy = env.MIST_BEHIND_PROXY ?? 'no';
  if (!/^(yes|no|[1-9])$/.test(proxy)) throw new Error('MIST_BEHIND_PROXY must be yes, no or the number of web servers in front, 1 to 9');
  return { only, games, dir, perAddress: Number(most), proxy: proxy === 'no' ? 0 : Number(proxy) || 1, host: env.MIST_HOST || '127.0.0.1', port: Number(env.MIST_PORT || 8080) };
}

module.exports = { read };
