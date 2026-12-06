# Using Parley from Claude Desktop and other MCP apps

Parley can act as an [MCP](https://modelcontextprotocol.io) server. Claude Desktop (or Claude Code, or any MCP app) connects to it and can talk to your whole table from its own chat: ask any seat a question, post to the team chat, run an Auto round and get the recap. If you host a room, your friends' seats are reachable too, because each friend's models are seats on their own Parley.

## Connect Claude Desktop

1. Open Parley, then **Keys → Connect apps (MCP)**.
2. Press **Add Parley to Claude Desktop** and confirm. Parley adds itself to Claude Desktop's settings, keeps everything else in that file, and saves a backup next to it.
3. Restart Claude Desktop. Parley's tools show up in its tools menu.
4. Keep Parley open. The tools only work while the Parley app is running.

Then, in Claude Desktop, try: *"Look at the Parley table, then ask the Gemini seat what it thinks about Rust versus Go."*

## Other apps

The same screen shows ready-to-copy settings:

- **Claude Code:** `claude mcp add parley -- "<path to parley.exe>" --mcp`
- **Any other MCP app:** add a stdio server whose command is the path to `parley.exe` with the argument `--mcp`.

## The tools

| Tool | What it does |
|---|---|
| `parley_status` | Shows every seat (handle, model, owner, turns left), the mode, whether a round is running, and room info. |
| `parley_ask` | Sends a private message to one seat and returns its reply. Works for your own seats and, in a room you host, for friends' seats. Use handles like `claude.sam`. |
| `parley_post` | Posts to the team chat as you. In Group mode the seats answer and their replies come back. |
| `parley_read` | Reads the latest chat messages, with a cursor for polling. |
| `parley_start_auto` | Starts an Auto round on a topic. |
| `parley_stop` | Stops the round. |
| `parley_wrap_up` | Ends the Auto round and returns the director's recap. |

## What an MCP app can't do

Approving edits or commands, changing keys, changing permissions, and choosing the project folder all stay inside Parley. There are no tools for them.

## Safety

- **Off until you turn it on.** MCP access is a switch under **Keys → Connect apps (MCP)**. While it's off, calls are refused.
- **Local only.** The bridge talks to Parley over a port on your own PC that only accepts a secret token created each time Parley starts.
- **Acts as you.** An MCP app that can use these tools can talk to your models, which use your keys and quota. Only connect apps you trust.

## Keeping some models private: the Share switch

In **Team**, each seat has a **Share** switch. When you join a friend's room, only seats with Share on are offered to it. Turn Share off to keep a model on your PC as a private delegation worker. Models without any tool access, like plain API-key models, are a good fit for this.
