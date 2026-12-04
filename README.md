# Obsession

**A harness for AI that will not look away.**

![A bust of clay, built from everything people ever wrote, beside a house of sticks](docs/clay.jpg)

A model knows the name of everything, and has touched nothing. Obsession is not a model: it is what runs beside one — the conscience, the tools and the method that turn any model into a master of a trade. Point it at real work and it freezes the contract before the work, cuts the task into pieces, hands each piece to an expert with the whole brief, reopens every source it cites and checks the quote on the page in code, then lets a verifier from another model family judge the result without knowing who asked.

Obsession is a mixture of experts at the level of work: inside an MoE model a router sends each token to the experts that fit; here the kernel is the router, and the experts are oficios with real tools.

## What runs beside the model

**The kernel** ([`crates/core`](crates/core)) never learns a domain. It freezes and hashes the contract, writes a JSONL event log you can replay, enforces a token budget that closes the run with the last draft instead of drifting silently, and refuses to ship what was not checked — the write guard is code, not a prompt.

**Oficios** do the work. [`oficios/investigar`](oficios/investigar) is the first: an MCP server in Node (Node >= 24) exposing `search` and `open`, prompts that demand the difference between what was checked and what was assumed, and a pipeline where the core reopens each cited source and verifies the quote is on the page. Sources whose quote is not found are rejected and never reach the answer.

**The verifier** is a model from another family, blind to who asked. It judges the draft against the contract; gaps send it back.

**The console** ([`gui/`](gui)) shows the laws the kernel enforces straight from their doc comments, with `file:line`, and animates a run from the CLI's own JSONL events.

![The Obsession console replaying a saved run](docs/console.png)

## The bench

Same cheap model, with and without the harness: 15 paired tasks each, blind judge, three repetitions. Results live in [`bench/hermes_cli_vs_obsession`](bench/hermes_cli_vs_obsession).

| model | against Hermes | against opencode |
|---|---|---|
| deepseek-v4.1-flash | **13 / 15** | **13 / 15** |
| hy4flash | 6 / 15 — a score tie (95% CI of the score gap [−0.60, 0.53] crosses zero) | 11 / 15 |

The harness is the difference, not the model. We show the tie too.

## Run it

```bash
cargo build --release

# CLI
cargo run -p obsession -- oficio list
cargo run -p obsession -- oficio run investigar "Is Tokio faster than async-std for HTTP servers?"
cargo run -p obsession -- bench --oficio investigar

# Console — replays a saved run without spending a token
node gui/server.mjs   # http://localhost:7777
```

Research runs use SearXNG at `http://127.0.0.1:8888` (or `SEARXNG_URL`); `SEARCH_PROVIDER=tavily` with `TAVILY_API_KEY` also works. Without a search backend, a run reports the block instead of inventing.

### Bring your own model (BYOK)

Plain model names (`hy4flash`, `deepseek-v4.1-flash`, …) go to a local OpenAI-compatible gateway at `OBSESSION_GATEWAY_URL` (default `http://127.0.0.1:3425/v1`); a `models.json` in the data dir (`%LOCALAPPDATA%\Obsession`) maps those names to the gateway's own ids.

To use a provider directly, register it once and store its key:

```bash
obsession provider add deepseek https://api.deepseek.com/v1
obsession key set deepseek          # sealed with DPAPI; only this Windows user can read it
obsession run --model byok:deepseek/deepseek-chat "…"
```

`byok:<provider>/<model>` routes to that provider; the key never goes in the URL or the repo. Oficio roles are set in `oficios/<id>/obsession-package.json` and accept the same syntax. On systems without DPAPI, set `OBSESSION_KEY_<PROVIDER>` (for example `OBSESSION_KEY_DEEPSEEK`) instead. Provider URLs must be https, plain http only to localhost.

## Written first, in Kiro

The philosophy, vision and roadmap were written before any code, and Kiro turned them into two specs — [`.kiro/specs/harness`](.kiro/specs/harness) and [`.kiro/specs/oficio-investigar`](.kiro/specs/oficio-investigar), each requirements → design → tasks, with the tasks checked off as the code landed (commit `95f64c0`). Steering files carry the story's rules into the specs, and `.kiro/settings/mcp.json` wires context7 in for current library docs. [`docs/kiro.md`](docs/kiro.md) is the write-up.

## Read the story

The philosophy and the relato are the source of the design: [`docs/filosofia.md`](docs/filosofia.md), [`docs/relato.md`](docs/relato.md), [`docs/vision.md`](docs/vision.md), [`docs/roadmap.md`](docs/roadmap.md) (in Spanish), and the research that shaped the kernel in [`docs/research/`](docs/research).

## License

MIT — see [LICENSE](LICENSE).
