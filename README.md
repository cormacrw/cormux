# Cormux

<p align="center"><img src="product/logos/full_cormux.png" alt="Cormux" width="491"></p>

A macOS app for running many coding agents in parallel, each in its own git worktree. Product context lives in [`product/PRODUCT.md`](product/PRODUCT.md) and the technical design in [`product/ARCHITECTURE.md`](product/ARCHITECTURE.md).

## Install

Download the `.dmg` from the [latest release](https://github.com/cormacrw/cormux/releases/latest), open it, and drag Cormux to Applications. It needs macOS 13 or later and runs on Apple Silicon and Intel Macs. Releases are signed with an Apple Developer ID and notarized, so macOS opens them without warnings.

## Agents

Cormux drives the agent CLIs you already have installed and signed in to: [Claude Code](https://claude.com/claude-code) (`claude`), OpenAI's Codex (`codex`) and Google's Antigravity (`agy`). Settings › Agents shows which it found and sets the default; the new thread page picks one per thread when more than one is installed. A thread stays on the engine it started on. Whichever it is, it asks before running commands or changing files unless **Run everything** is on.

## Remote runner

Settings › Remote turns on a small server inside Cormux that a phone can reach over your [Tailscale](https://tailscale.com) network, to supervise agents away from the desk. It listens only on the Mac's Tailscale address, and only phones paired by scanning the QR code in Settings can connect. While it's on, Cormux keeps the Mac from sleeping on its own (above a battery level you set) and stays running in the menu bar when its window is closed. It is off by default. The iPhone app that uses it is in [`ios/`](ios/README.md), to build with Xcode; [`product/features/30-remote-runner.md`](product/features/30-remote-runner.md) describes the runner and its API.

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

## Screenshots and recordings in the thread

Agents can show their work visually: a local image or recording referenced in a reply's markdown (`![caption](/path/to/shot.png)`, `[caption](/path/to/flow.webm)`) renders inline in the thread, which is how a screenshot from a browser tool becomes something you can actually look at. Cormux copies the file into its own media folder first, so it survives worktree teardown, and only that folder is served to the webview. No skill or setup is needed: the agent is told once, when its session starts, that the thread renders media this way, so agents embed captures instead of only naming the path in prose.

## Releasing

`develop` and `main` are protected: changes land through pull requests, and CI's `check` job has to pass before one merges. Open PRs against `develop`.

Releases go out every 8 hours. At 00:17, 08:17 and 16:17 UTC (7:17pm, 3:17am and 11:17am Eastern in winter, an hour later in summer), `.github/workflows/nightly.yml` checks whether `develop` has changed since the last `v*` tag. If it has, it bumps the patch version with `scripts/bump-version.sh`, commits that to `develop` and fast-forwards `main` to it. The push to `main` runs `.github/workflows/release.yml`, which:

- publishes the signed, notarized Mac app as a GitHub Release, with notes GitHub generates from the merged pull requests;
- uploads the iPhone app to TestFlight with the same version, but only if `ios/` changed since the previous release. Its build number counts uploads: `scripts/next-ios-build.mjs` asks App Store Connect for the highest one so far and adds one.

You can also start either workflow by hand from the Actions tab. A manual Release run can upload to TestFlight even when `ios/` hasn't changed.

The version lives in four files, which `scripts/bump-version.sh` keeps in sync: `src-tauri/tauri.conf.json` (the one the workflows read), `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` (the `cormux` package entry) and `package.json`. For a minor or major release, run `scripts/bump-version.sh 0.2.0` and merge that through a PR; the next scheduled run releases that version as it is instead of bumping the patch number.
