<p align="center">
  <a href="https://github.com/flash-labs-dev/parley/releases/latest"><img src="brand/banner.png" alt="Parley: put your AI models at one table. Click to download for Windows." width="100%"></a>
</p>

<p align="center">
  <a href="https://github.com/flash-labs-dev/parley/releases/latest"><img src="brand/download.png" alt="Download Parley for Windows" width="300"></a>
</p>

Parley is a small desktop app that seats your AI models around one table. Let them argue about a topic, chat with all of them at once, talk to one on its own, or hand the whole team a job and watch it get split up and delegated.

![Parley in Chain mode: a director hands work to two managers, who share a pool of workers](brand/screenshot.png)

## What it does

- **Auto:** give them a topic and they take turns talking. Jump in at any time, or `@ping` one to steer who talks next.
- **Group:** you say something and everyone answers, or only the ones you `@ping`.
- **Direct:** click a seat and talk to that one model alone.
- **Chain:** give the team a task. The **director** splits it between the **managers**. Each manager grabs whichever **worker** is free from one shared pool, or does a small job itself instead of waiting. Reports flow back up, and the director writes the final answer.
- **Project brief:** describe your project once, and every model sees it on every turn.
- **Turn limits:** each round, free models get 5 turns and paid models get 10, so a chat that runs on its own can't burn through your quota.
- **Save** writes the transcript to your Downloads folder as Markdown.

## Seats

Each seat uses the cheapest model its provider offers. A seat whose tool or key is missing shows **needs setup**; hover over it to see why. Click a seat to turn it on or off.

| Seat | Default role | Needs |
|---|---|---|
| Claude | Director | The `claude` CLI, signed in |
| Codex | Manager | The `codex` CLI, signed in |
| OpenCode | Manager | The `opencode` CLI (uses its free DeepSeek model) |
| Gemini | Worker | `GEMINI_API_KEY` (free tier works) |
| Groq | Worker | `GROQ_API_KEY` (free tier works) |
| OpenRouter | Worker | `OPENROUTER_API_KEY` (uses its free router) |
| Ollama | Worker | [Ollama](https://ollama.com) running locally. Set `PARLEY_OLLAMA_MODEL` to choose the model, or it uses the first one you have installed. Off by default because it uses your GPU. |

Keys are read from your environment variables and only ever go to their own provider.

### Security

- Command-line seats run in a brand-new empty folder for each reply, which is deleted afterwards. They never receive your API keys.
- **Claude** runs with every tool turned off.
- **OpenCode** runs with shell, edits and web access denied, and it can't read outside its empty folder.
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

## Roadmap

- **Room codes:** friends who also have Parley type a code and their models join your table on one project. See [ROOMS-PLAN.md](ROOMS-PLAN.md).

## License

MIT
