# Setting up models in Parley

Parley starts with an empty table. Add models in one of two ways:

- **Scan this PC** (on the empty table, or under **Keys**): finds AI tools and keys already on your PC and lets you tick the ones you want.
- **Keys → Add a seat:** paste an API key, press **Load models**, pick a model and name the seat.

The same guides are in the app under **Keys → Setup guides**.

## Free to start

### Google Gemini (free tier)
1. Open [Google AI Studio](https://aistudio.google.com/apikey) and sign in with a Google account.
2. Click **Create API key** and copy it.
3. In Parley open **Keys**, paste it next to Google Gemini and press **Save**.
4. Add a seat: provider Google Gemini, press **Load models**, and pick a `flash-lite` or `flash` model.

### Groq (free tier)
1. Sign in to the [Groq console](https://console.groq.com/keys).
2. Click **Create API Key** and copy it.
3. Paste it next to Groq in **Keys** and press **Save**.
4. Add a seat on a fast model such as `openai/gpt-oss-20b` or a Llama model.

### OpenRouter (free models)
1. Sign in to [OpenRouter](https://openrouter.ai/keys) and create a key.
2. Paste it next to OpenRouter in **Keys**.
3. Add a seat with model `openrouter/free`, which picks a free model for you, or with any model ending in `:free`.

### Cerebras (free tier)
1. Sign in to [Cerebras Cloud](https://cloud.cerebras.ai) and create an API key.
2. Paste it next to Cerebras in **Keys**, then add a seat from the model list.

## Apps you sign into

These use your existing plan, so there's no key to paste. Once one is installed and signed in, use **Keys → Scan this PC**, tick it, and press **Connect**.

### Claude Code (Claude plan)
1. Install it. In PowerShell run `irm https://claude.ai/install.ps1 | iex`, or run `npm install -g @anthropic-ai/claude-code`. See the [setup docs](https://docs.anthropic.com/en/docs/claude-code/setup).
2. Run `claude` once in a terminal and sign in with your Claude account.

### Codex (ChatGPT plan)
1. Install it: `npm install -g @openai/codex` (this needs Node.js). See the [project page](https://github.com/openai/codex).
2. Run `codex` once and sign in with your ChatGPT account.

### OpenCode (free models)
1. Install it: `npm install -g opencode-ai` (this needs Node.js). See [opencode.ai](https://opencode.ai).
2. Run `opencode` once and sign in when it asks. Parley uses its free DeepSeek model.

## Paid APIs

Pick the small models (`mini`, `nano`, `haiku`, `small`) to keep costs low. Seats on paid providers get 10 turns a round instead of 5.

| Provider | Where to get a key | Notes |
|---|---|---|
| OpenAI | [platform.openai.com/api-keys](https://platform.openai.com/api-keys) | Add a payment method under Billing first. |
| Anthropic | [console.anthropic.com](https://console.anthropic.com/settings/keys) | Add credits first. A `haiku` model is the cheapest. |
| DeepSeek | [platform.deepseek.com](https://platform.deepseek.com/api_keys) | Top up a small balance. `deepseek-chat` is cheap. |
| Mistral | [console.mistral.ai](https://console.mistral.ai/api-keys) | Choose a plan. `mistral-small` is a good cheap pick. |
| xAI (Grok) | [console.x.ai](https://console.x.ai) | Add credits first. |
| Together, Fireworks | Their consoles | Paste the key in **Keys** and pick from the model list. |
| Anything else | | Any OpenAI-compatible address works through **Custom**. |

## On your PC

### Ollama (free, runs locally)
1. Download it from [ollama.com/download](https://ollama.com/download) and install it.
2. In a terminal run `ollama pull llama3.2` to download a small model.
3. With Ollama running, use **Keys → Scan this PC**, tick Ollama, and press **Connect**.
4. To choose which model Parley uses, set the environment variable `PARLEY_OLLAMA_MODEL` (for example `llama3.2`). It runs on your GPU, so it can be slow while you game.
