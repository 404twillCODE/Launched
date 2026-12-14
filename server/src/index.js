// "Play together" rooms: one Durable Object per group. It relays each player's ticked
// games and holds the shared seed; the players' apps work out the matches and the pick.
import { DurableObject } from 'cloudflare:workers';

const ALPHABET = '23456789ABCDEFGHJKLMNPQRSTUVWXYZ'; // 32 symbols, so a byte maps evenly
const CODE_LEN = 8;
const LIFETIME_MS = 4 * 60 * 60 * 1000;
const MAX_PLAYERS = 8;
const MAX_FRAME = 160_000;
const MAX_GAMES = 300;
const RATE_WINDOW_MS = 10_000;
const RATE_MAX = 40;

const newCode = () =>
  [...crypto.getRandomValues(new Uint8Array(CODE_LEN))].map((b) => ALPHABET[b % 32]).join('');

export default {
  async fetch(request, env) {
    const path = new URL(request.url).pathname;
    const match = path.match(/^\/ws\/(new|[2-9A-HJ-NP-Z]{8})$/);
    if (!match) return new Response('Not found', { status: 404 });
    if (request.headers.get('Upgrade') !== 'websocket') return new Response('Expected websocket', { status: 426 });
    const ip = request.headers.get('CF-Connecting-IP') ?? 'local';
    if (env.CONNECTS && !(await env.CONNECTS.limit({ key: ip })).success) {
      return new Response('Too many requests', { status: 429 });
    }
    const create = match[1] === 'new';
    const code = create ? newCode() : match[1];
    const forward = new Request(`https://room/${create ? 'new' : 'join'}/${code}`, request);
    return env.ROOMS.get(env.ROOMS.idFromName(code)).fetch(forward);
  },
};

const text = (value, max) =>
  typeof value === 'string' ? value.replace(/[\u0000-\u001f\u007f]/g, '').trim().slice(0, max) : '';

function cleanLook(look) {
  if (!look || typeof look !== 'object' || Array.isArray(look)) return {};
  return JSON.stringify(look).length <= 2000 ? look : {};
}

// null when anything is off: a bad list is refused whole
function cleanGames(games) {
  if (!Array.isArray(games) || games.length > MAX_GAMES) return null;
  const out = [];
  for (const g of games) {
    const title = text(g?.title, 100);
    if (!title || !Array.isArray(g.keys) || g.keys.length > 3) return null;
    if (!g.keys.every((k) => typeof k === 'string' && k.length <= 64 && /^[a-z]+:[^\\/]+$/.test(k))) return null;
    if (!Number.isSafeInteger(g.secs) || g.secs < 0 || g.secs > 1e9) return null;
    out.push({ keys: g.keys, title, secs: g.secs });
  }
  return out;
}

export class Room extends DurableObject {
  // Nothing is kept in memory: hibernation can drop this object between any two messages.
  async fetch(request) {
    const [, mode, code] = new URL(request.url).pathname.split('/');
    let room = await this.ctx.storage.get('room');
    const create = mode === 'new';
    if (create && room) return new Response('Taken', { status: 409 });
    // joining writes nothing, so guessed codes leave no trace
    if (!create && !room) return new Response('No such group', { status: 404 });
    if (this.live().length >= MAX_PLAYERS) return new Response('Full', { status: 409 });
    if (create) {
      room = { code, phase: 'lobby', host: 0, round: 0, seed: 0, n: 0, in: [], next: 1 };
      await this.ctx.storage.put('room', room);
      await this.ctx.storage.setAlarm(Date.now() + LIFETIME_MS);
    }
    const [client, server] = Object.values(new WebSocketPair());
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment({ id: 0, creator: create, since: Date.now(), count: 0 });
    return new Response(null, { status: 101, webSocket: client });
  }

  live() {
    return this.ctx.getWebSockets().filter((s) => !s.deserializeAttachment().gone);
  }

  async webSocketMessage(ws, raw) {
    const at = ws.deserializeAttachment();
    if (at.gone) return;
    if (Date.now() - at.since > RATE_WINDOW_MS) {
      at.since = Date.now();
      at.count = 0;
    }
    at.count += 1;
    ws.serializeAttachment(at);
    if (at.count > RATE_MAX) return this.drop(ws, 'Too many messages.');
    if (typeof raw !== 'string' || raw.length > MAX_FRAME) return this.drop(ws, 'Message refused.');
    let msg;
    try {
      msg = JSON.parse(raw);
    } catch {
      return this.drop(ws, 'Message refused.');
    }
    const room = await this.ctx.storage.get('room');
    if (!room || !msg || typeof msg !== 'object') return this.drop(ws, 'Message refused.');

    if (msg.t === 'hello') {
      if (at.id || msg.v !== 1) return this.drop(ws, 'Update Launched to join this group.');
      at.id = room.next++;
      if (at.creator || !room.host) room.host = at.id;
      ws.serializeAttachment(at);
      const player = { id: at.id, name: text(msg.name, 24) || 'Player', look: cleanLook(msg.look), ready: false, here: true, games: [] };
      await this.ctx.storage.put({ room, [`p:${at.id}`]: player });
      send(ws, { t: 'welcome', you: at.id, code: room.code });
      return this.broadcast(room);
    }
    if (!at.id) return this.drop(ws, 'Say hello first.');

    if (msg.t === 'games') {
      // the round's lists are frozen once a game is picked
      if (room.phase !== 'lobby') return this.broadcast(room);
      const games = cleanGames(msg.games);
      if (!games) return send(ws, { t: 'error', msg: 'That list of games was refused.' });
      const player = await this.ctx.storage.get(`p:${at.id}`);
      player.games = games;
      player.ready = msg.ready === true && games.length > 0;
      await this.ctx.storage.put(`p:${at.id}`, player);
      return this.broadcast(room);
    }

    if (msg.t === 'look') {
      const player = await this.ctx.storage.get(`p:${at.id}`);
      player.look = cleanLook(msg.look);
      await this.ctx.storage.put(`p:${at.id}`, player);
      return this.broadcast(room);
    }

    if (room.host !== at.id) return send(ws, { t: 'error', msg: 'Only the host can do that.' });
    if (msg.t === 'start' && room.phase === 'lobby') {
      const ready = (await this.players()).filter((p) => p.here && p.ready);
      if (!ready.length) return;
      room.phase = 'picked';
      room.round += 1;
      room.n = 0;
      room.seed = crypto.getRandomValues(new Uint32Array(1))[0];
      room.in = ready.map((p) => p.id);
    } else if (msg.t === 'reroll' && room.phase === 'picked') {
      room.n += 1;
    } else if (msg.t === 'lock' && room.phase === 'picked') {
      room.phase = 'locked';
    } else if (msg.t === 'back' && room.phase !== 'lobby') {
      room.phase = 'lobby';
      room.in = [];
      const gone = (await this.players()).filter((p) => !p.here);
      if (gone.length) await this.ctx.storage.delete(gone.map((p) => `p:${p.id}`));
    } else if (msg.t === 'close') {
      return this.end('host');
    } else {
      return;
    }
    await this.ctx.storage.put('room', room);
    return this.broadcast(room);
  }

  async webSocketClose(ws) {
    await this.left(ws);
  }

  async webSocketError(ws) {
    await this.left(ws);
  }

  async alarm() {
    await this.end('expired');
  }

  async players() {
    return [...(await this.ctx.storage.list({ prefix: 'p:' })).values()].sort((a, b) => a.id - b.id);
  }

  async drop(ws, why) {
    send(ws, { t: 'error', msg: why });
    await this.left(ws, 1008);
  }

  async left(ws, status = 1000) {
    const at = ws.deserializeAttachment();
    const first = !at.gone;
    if (first) ws.serializeAttachment({ ...at, gone: true });
    try {
      ws.close(status);
    } catch {}
    const room = await this.ctx.storage.get('room');
    if (!room || !first) return;
    const rest = this.live();
    if (!rest.length) return this.end('empty');
    if (!at.id) return;
    const player = await this.ctx.storage.get(`p:${at.id}`);
    if (player && room.in.includes(at.id)) {
      // kept, so the pick does not move under those who stay
      player.here = false;
      await this.ctx.storage.put(`p:${at.id}`, player);
    } else {
      await this.ctx.storage.delete(`p:${at.id}`);
    }
    if (room.host === at.id) {
      room.host = rest.map((s) => s.deserializeAttachment().id).filter(Boolean).sort((a, b) => a - b)[0] ?? 0;
      await this.ctx.storage.put('room', room);
    }
    await this.broadcast(room);
  }

  async end(why) {
    for (const ws of this.live()) {
      ws.serializeAttachment({ ...ws.deserializeAttachment(), gone: true });
      send(ws, { t: 'closed', why });
      try {
        ws.close(1000, why);
      } catch {}
    }
    await this.ctx.storage.deleteAlarm();
    await this.ctx.storage.deleteAll();
  }

  async broadcast(room) {
    const { next, ...shown } = room;
    const data = { t: 'room', room: { ...shown, players: await this.players() } };
    for (const ws of this.live()) {
      if (ws.deserializeAttachment().id) send(ws, data);
    }
  }
}

function send(ws, msg) {
  try {
    ws.send(JSON.stringify(msg));
  } catch {}
}
