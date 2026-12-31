# Cormux

<p align="center"><img src="product/logos/full_cormux.png" alt="Cormux" width="491"></p>

A macOS app for running many coding agents in parallel, each in its own git worktree. Product context lives in [`product/PRODUCT.md`](product/PRODUCT.md) and the technical design in [`product/ARCHITECTURE.md`](product/ARCHITECTURE.md).

## Install

Download the `.dmg` from the [latest release](https://github.com/cormacrw/cormux/releases/latest), open it, and drag Cormux to Applications. It needs macOS 13 or later and runs on Apple Silicon and Intel Macs.

The app isn't signed with an Apple Developer ID yet, so macOS will say it's damaged or can't be opened. Clear the quarantine flag once after installing:

```sh
xattr -dr com.apple.quarantine /Applications/Cormux.app
```

## Agents

Cormux drives the agent CLIs you already have installed and signed in to: [Claude Code](https://claude.com/claude-code) (`claude`), OpenAI's Codex (`codex`) and Google's Antigravity (`agy`). Settings › Agents shows which it found and sets the default; the new thread page picks one per thread when more than one is installed. A thread stays on the engine it started on. Whichever it is, it asks before running commands or changing files unless **Run everything** is on.

## Stack

Tauri 2 (Rust) shell and core in `src-tauri/`, with a Svelte 5 + Vite + TypeScript single page app in `src/`.

## Development

Requirements: macOS, Node 22+, pnpm 8+, and rustup (the toolchain in `rust-toolchain.toml` installs automatically).

```sh
pnpm install
pnpm tauri dev     # run the app with hot reload
pnpm tauri build   # build Cormux.app and a .dmg
pnpm build:dmg     # build just the .dmg, for this Mac's architecture
pnpm clean         # delete build output, including src-tauri/target (next build starts from scratch)
pnpm lint          # ESLint + Prettier
pnpm check         # svelte-check + tsc
pnpm test          # Vitest (pure TS helpers)
pnpm test:e2e      # Playwright against Vite + mocked IPC (Chromium)
cargo test --manifest-path src-tauri/Cargo.toml
```

`pnpm test:e2e` is how UI changes get verified without the native window. It stubs Tauri invoke (see `src/lib/dev/browser-harness.ts`, with one handler per command in `src/lib/dev/harness/`; specs pick a starting state with `setScenario` from `e2e/harness.ts`), clicks through the Svelte shell, and writes `e2e/output/*.png`. The harness holds the core's decisions as data (run and review blocks, branch locks and holds, refusals, saved bang names), seeded by the fixtures and set per scenario, and never re-implements the rules behind them: those are the Rust tests'. e2e checks the UI against what the core sends. Overlay traffic lights still need `pnpm tauri dev`.

## Optional skill: task draft cards

When an agent scopes work in a conversation, Cormux can show it as a hierarchy instead of leaving it in the prose: the epic and its scope first, then the tasks under it, then their subtasks. This is opt-in: install the [`cormux-task-cards` skill](skills/cormux-task-cards/SKILL.md), which asks any task-drafting workflow to scope epics before breaking them down, and to also present the result in a structured block that Cormux renders.

```sh
mkdir -p ~/.claude/skills
cp -R skills/cormux-task-cards ~/.claude/skills/
```

(Or symlink it instead of copying, so repo updates flow through: `ln -s "$PWD/skills/cormux-task-cards" ~/.claude/skills/cormux-task-cards`.)

The skill pairs with whatever skill or workflow you already use to draft and create tasks — it only controls presentation, and creating the tasks still happens with the agent in chat. Nothing is installed automatically, and without the skill conversations render exactly as before; a reply that contains no block, or a malformed one, is shown as plain prose.

## Live HTML in the thread

For quick iteration on a small component or layout, an agent can put HTML, CSS and JavaScript in a fenced `html-preview` block, and the thread runs it in place: a fragment or a whole document, sized to its content, with a **Code** button to read the source. Ask for a change and the next reply carries a new preview. An ordinary `html` fence is still shown as code.

The preview runs in a sandboxed frame with no origin, served by the core on a scheme of its own, so it can't reach the app, its files or other previews. It can load resources over https (a CDN stylesheet, fonts, images) but nothing over plain http, including `localhost`. Agents are told about the block when their session starts.

## Screenshots and recordings in the thread

Agents can show their work visually: a local image or recording referenced in a reply's markdown (`![caption](/path/to/shot.png)`, `[caption](/path/to/flow.webm)`) renders inline in the thread, which is how a screenshot from a browser tool becomes something you can actually look at. Cormux copies the file into its own media folder first, so it survives worktree teardown, and only that folder is served to the webview. No skill or setup is needed: the agent is told once, when its session starts, that the thread renders media this way, so agents embed captures instead of only naming the path in prose.

## Releasing

Every push to `main` runs `.github/workflows/release.yml`, but it only publishes a release when the version is new: if `v<version>` is already released, the run passes in seconds and builds nothing. So bump the version before merging `develop` into `main`, in all four places:

- `src-tauri/tauri.conf.json` (the version the workflow reads)
- `src-tauri/Cargo.toml`
- `src-tauri/Cargo.lock` (the `cormux` package entry)
- `package.json`
