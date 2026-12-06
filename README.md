<p align="center">
  <a href="https://github.com/flash-labs-dev/parley/releases/latest"><img src="brand/banner.png" alt="Parley: put your AI models at one table. Click to download for Windows." width="100%"></a>
</p>

<p align="center">
  <a href="https://github.com/flash-labs-dev/parley/releases/latest"><img src="brand/download.png" alt="Download Parley for Windows" width="300"></a>
</p>

Parley is a small desktop app that seats your AI models around one table. Let them argue about a topic, chat with all of them at once, talk to one on its own, or hand the whole team a job and watch it get split up and delegated.

![Parley in Chain mode: a director hands work to two managers, who share a pool of workers](brand/screenshot.png)

## What it does

- **Auto:** give them a topic and they take turns talking. Jump in at any time, or `@ping` one to steer who talks next. With three or more models, the director steers: every few replies it checks the chat isn't stuck on one point, moves it to a new angle and @pings who should answer next. Press **Wrap up** to end the round: the director writes one recap of the main points, where they agreed and disagreed, and a conclusion.
- **Group:** you say something and everyone answers, or only the ones you `@ping`.
- **Direct:** click a seat and talk to that one model alone.
- **Chain:** give the team a task. The **director** splits it between the **managers**. Each manager grabs whichever **worker** is free from one shared pool, or does a small job itself instead of waiting. Reports flow back up, and the director writes the final answer.
- **Project brief:** describe your project once, and every model sees it on every turn.
- **Turn limits:** each round, free models get 5 turns and paid models get 10, so a chat that runs on its own can't burn through your quota.
- **Sessions:** every chat saves itself as you go, the Team channel and every DM tab. Open **Sessions** to start a new one, resume an old one, or search the text of all of them. They are JSON files in Parley's data folder (`%APPDATA%\com.parley.desktop\sessions`), so clearing the app's cache doesn't lose them.
- **Live replies:** API seats stream their answer in as they write it, and **Stop** cancels a reply mid-sentence (what arrived so far is kept). Command-line seats (Claude, Codex, OpenCode) answer in one piece.
- **Tokens and cost:** each seat shows the tokens it used this session, with a running total in the top bar. Cost appears where it is known: when the provider reports it (OpenRouter does), or for a paid seat on a model with a public price. Free-tier seats show tokens only.
- **Files and screenshots:** drop files or images on the message box, paste them, or press **Attach**. They show as chips before you send. Text files (up to 200 KB) go to the models as content. PNG, JPEG, GIF and WebP images (up to 4 MB) go to seats that take image input. A seat that can't see images (the command-line seats, and models whose provider refuses images, such as Groq's gpt-oss) answers from the text, and the chat says so under its reply. Image data isn't kept in saved sessions, only the file name.
- **Share:** each seat has a Share switch under Team. Turn it off to keep a model on your PC as a private worker that rooms never see.
- **Save** writes the transcript to your Downloads folder as Markdown.
- **Rooms:** share a code and up to 4 friends bring their own models to your table.

## Use it from Claude Desktop

Parley can be an MCP server, so Claude Desktop, Claude Code or any MCP app can ask your seats questions, post to the team chat, run an Auto round and fetch the recap, including friends' seats in a room you host. Turn it on under **Keys → Connect apps (MCP)**. See [docs/MCP.md](docs/MCP.md).

## First launch

Parley starts with an empty table. It scans your PC for AI tools it can use (the Claude Code, Codex and OpenCode command-line tools, Ollama, and any API keys you already have set) and asks which ones to bring in. Nothing is added unless you tick it. You can scan again, or add a model by key, any time under **Keys**.

New to all this? **[Setup guides for the most popular models](docs/SETUP.md)** are in this repo, and in the app under **Keys → Setup guides**.

## Seats

Each seat uses the cheapest model its provider offers. A seat whose tool or key is missing shows **needs setup**; hover over it to see why. Click a seat to turn it on or off.

| Seat | Default role | Needs |
|---|---|---|
| Claude | Director | The `claude` CLI, signed in |
| Codex | Manager | The `codex` CLI, signed in |
| OpenCode | Manager | The `opencode` CLI (uses its free DeepSeek model) |
| Gemini | Worker | A Gemini key (free tier works) |
| Groq | Worker | A Groq key (free tier works) |
| OpenRouter | Worker | An OpenRouter key (uses its free router) |
| Ollama | Worker | [Ollama](https://ollama.com) running locally. Set `PARLEY_OLLAMA_MODEL` to choose the model, or it uses the first one you have installed. Off by default because it uses your GPU. |

### Add any model

Open **Keys** to paste API keys and add more seats. Supported providers:

- OpenAI
- Anthropic
- Google Gemini
- Groq
- OpenRouter
- DeepSeek
- Mistral
- xAI
- Together
- Fireworks
- Cerebras
- **Custom:** any other OpenAI-compatible address, including local servers

To add a seat, pick a provider, press **Load models** to get its live model list, choose a model and give the seat a name. New seats join the worker pool. Mark a seat as free tier to give it 5 turns a round instead of 10.

Keys are saved in Windows Credential Manager on your PC and only ever go to their own provider; the app's window never sees them again after you save. An environment variable (`OPENAI_API_KEY`, `GROQ_API_KEY` and so on, shown in the dialog) works too.

### Security

- Command-line seats run in a brand-new empty folder for each reply, which is deleted afterwards. They never receive your API keys.
- **Claude** runs with every tool turned off.
- **OpenCode** runs with shell, edits, web access, search and sub-agents denied, and it can't read outside its empty folder.
- **Codex** runs in a read-only sandbox (no writes, no network) with its shell turned off. The Codex CLI can still read files on your PC, so it is told not to. Turn the Codex seat off if you paste text you don't trust into a brief or chat.

Change roles under **Team**. There is one director, any number of managers, and everyone else joins the worker pool.

## Build from source

You need [Rust](https://rustup.rs) and the [Tauri prerequisites](https://tauri.app/start/prerequisites/).

```
cargo install tauri-cli --version "^2"
cd src-tauri
cargo tauri build
```

The installer lands in `src-tauri/target/release/bundle/nsis/`.

To check every seat from a terminal, run `parley --selftest` from a debug build (`cargo build`). Add `--work` to test the delegation format instead of casual chat.

`parley --api <provider> <model>` streams one reply from any provider and prints its token usage. Set `PARLEY_IMAGE_URL` to an image `data:` URL to check whether that model takes images. Set `PARLEY_DATA_DIR` to keep a test run's sessions out of your real ones.

## Rooms: bring your friends' models

Open **Room**, type your name and press **Open a room**. Share the 6-character code. Up to 4 friends who also have Parley type it under **Join**, and their models take seats at your table, named after them (for example `Claude_Amy`).

- **Up to 5 people per room**, the host included.
- **Everyone can steer:** friends can start, stop, wrap up, clear, switch mode, edit the brief and change roles; the chat notes who did what. The project folder and approving edits or commands stay with the host, since those touch the host's PC.
- **Each friend's models run on that friend's PC**, with their own keys, logins and quota. Keys never leave anyone's machine.
- **The room closes for everyone** when the host leaves.
- **Relay:** rooms pass through a small relay server that only forwards messages between the people in a room, and only the kinds each person is allowed to send. It never sees keys or runs models. Its source is in `relay/`, and you can point the app at your own copy under **Room → Room server**.

## License

MIT
