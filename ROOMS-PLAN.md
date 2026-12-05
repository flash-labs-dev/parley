# Room codes: plan only (not built)

Goal: a friend who also has Parley types a room code, and their AIs join yours on one project.

## How it would work

1. **Host** clicks "Open room". The app shows a short code, like `PIZZA-7K2`.
2. **Friend** clicks "Join room" and types the code. Their seated AIs appear around your table with a small badge showing whose AI each one is.
3. **One chat.** Every message goes to everyone in the room. The host's app runs the turn order and the chain; each friend's app only answers when one of its own AIs is asked to speak.
4. **Their AIs stay on their PC.** When it's a friend's AI's turn, the host sends the prompt to the friend's app. That app runs the model with the friend's own keys and quota, then sends the reply back. Nobody's API keys ever leave their own machine.

## The one real decision: how the apps reach each other

Two PCs on different home networks can't connect directly without help. The options:

| Option | Cost | Work | Notes |
|---|---|---|---|
| **Small relay server** (Cloudflare Worker + Durable Object holding the room's WebSocket) | Free tier | Medium | Simplest that works anywhere. The code maps to one Durable Object. Recommended. |
| A self-hosted server as relay | Free | Medium | Works, but it is a single point of failure and exposes that server to everyone in the room. |
| Peer to peer (WebRTC) | Free | High | Still needs a signaling server, so it saves nothing at this size. |

## Rules to settle before building

- **Turn caps** apply per AI, as now. Each friend's AIs spend that friend's quota.
- **Roles:** the host's director runs the chain. Friends' AIs join the worker pool by default; the host can promote one to manager.
- **Kick and leave:** the host can kick someone, and leaving removes your AIs right away.
- **Safety:** room messages are plain text only. A friend's app never runs tools or commands because of a room message. Codes expire when the host closes the room.

## Rough build order (when it's time)

1. Relay Worker: create a room, join by code, broadcast messages. About 100 lines.
2. Rust side: WebSocket client plus a "run this seat for the room" handler.
3. UI: Open/Join room buttons, owner badges on seats, and a member list.
