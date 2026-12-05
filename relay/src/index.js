// Parley room relay. Each room code maps to one Durable Object that passes JSON messages
// between the people in that room. It never runs models and never sees API keys: every
// app answers for its own AI models.

const MAX_PEOPLE = 5;
const MAX_MESSAGE = 256 * 1024;

export class Room {
  constructor(state) {
    this.state = state;
    this.members = new Map(); // WebSocket -> {id, name, host}
  }

  async fetch(req) {
    if (req.headers.get('Upgrade') !== 'websocket') return new Response('Expected a WebSocket', {status: 426});
    const url = new URL(req.url);
    const name = (url.searchParams.get('name') || '').replace(/[^\w]/g, '').slice(0, 16) || 'guest';
    const wantsHost = url.searchParams.get('host') === '1';
    const people = [...this.members.values()];

    const [client, server] = Object.values(new WebSocketPair());
    server.accept();
    const refuse = (text) => {
      server.send(JSON.stringify({type: 'error', text}));
      server.close(4000, 'refused');
      return new Response(null, {status: 101, webSocket: client});
    };
    const hasHost = people.some((m) => m.host);
    if (wantsHost && hasHost) return refuse('That code is already in use. Try hosting again.');
    if (!wantsHost && !hasHost) return refuse('No open room with that code. Check it with your host.');
    if (people.length >= MAX_PEOPLE) return refuse(`That room is full (${MAX_PEOPLE} people max).`);
    if (people.some((m) => m.name.toLowerCase() === name.toLowerCase())) return refuse('Someone in that room already uses that name.');

    const me = {id: crypto.randomUUID().slice(0, 8), name, host: wantsHost};
    this.members.set(server, me);
    server.send(JSON.stringify({type: 'welcome', id: me.id, max: MAX_PEOPLE}));
    this.sendMembers();

    server.addEventListener('message', (e) => {
      if (typeof e.data !== 'string' || e.data.length > MAX_MESSAGE) return;
      let msg;
      try { msg = JSON.parse(e.data); } catch { return; }
      if (!msg || typeof msg !== 'object') return;
      // The host may send table state and requests; guests may send chat, their seats, answers
      // and button presses (the host's app decides what to apply).
      // Server-only types (welcome, members, error, closed) can never come from a client.
      const allowed = me.host ? ['sync', 'ask'] : ['chat', 'seats', 'answer', 'control'];
      if (!allowed.includes(msg.type)) return;
      if (msg.to !== undefined && typeof msg.to !== 'string') return;
      msg.from = me.id; // senders can't pretend to be someone else
      if (msg.type === 'control') msg.to = [...this.members.values()].find((m) => m.host)?.id;  // button presses go to the host only
      const out = JSON.stringify(msg);
      for (const [ws, other] of this.members) {
        if (ws === server || (msg.to && msg.to !== other.id)) continue;
        try { ws.send(out); } catch {}
      }
    });

    const leave = () => {
      if (!this.members.delete(server)) return;
      if (me.host) {
        // The host runs the room; when they go, the room closes for everyone.
        for (const ws of this.members.keys()) {
          try { ws.send(JSON.stringify({type: 'closed', text: 'The host closed the room.'})); ws.close(4001, 'host left'); } catch {}
        }
        this.members.clear();
      } else {
        this.sendMembers();
      }
    };
    server.addEventListener('close', leave);
    server.addEventListener('error', leave);
    return new Response(null, {status: 101, webSocket: client});
  }

  sendMembers() {
    const list = [...this.members.values()].map(({id, name, host}) => ({id, name, host}));
    const out = JSON.stringify({type: 'members', list, max: MAX_PEOPLE});
    for (const ws of this.members.keys()) {
      try { ws.send(out); } catch {}
    }
  }
}

export default {
  async fetch(req, env) {
    const m = new URL(req.url).pathname.match(/^\/room\/([A-Z0-9]{6})$/);
    if (!m) return new Response('Parley room relay', {status: 200});
    return env.ROOMS.get(env.ROOMS.idFromName(m[1])).fetch(req);
  },
};
