# 30 · Remote runner

## Summary

The runner lets a phone supervise the agents on this Mac. It is a small HTTP and WebSocket server inside the Cormux app, reachable only over the user's Tailscale network, that reads and drives the same core the window does. While it is on, Cormux keeps the Mac from idle-sleeping (above a battery level the user sets) and stays running when its window is closed.

It is off by default. The phone app itself is a separate piece of work; this document is its contract.

## Settings › Remote

| Setting | Stored as | Default | Notes |
| --- | --- | --- | --- |
| Remote runner | `remoteEnabled` | off | Starts and stops the listeners at once. |
| Port | `remotePort` | 47600 | 1024 and up. A taken port is reported, never swapped for another. |
| Keep this Mac awake | `remoteKeepAwake` | on | Only has an effect while the runner is on. |
| Battery floor | `remoteBatteryFloor` | 30 | Percent, kept between 5 and 95. |

Below them: the runner's status, **Pair a phone**, and each paired phone with **Remove**.

The status is one of:

- **Listening**: a phone reaches the Mac at the address and port shown.
- **Waiting for Tailscale**: the runner is on, but the Mac has no Tailscale address. It starts listening within a few seconds of Tailscale connecting.
- **Can't listen**: the reason is shown, usually that the port is in use. It keeps trying.

## Where it listens

On `127.0.0.1` and on the Mac's Tailscale address, never on every interface, so Wi-Fi and a company VPN can't reach it. The Tailscale address is read from the network interfaces (a `utun*` interface with an address in `100.64.0.0/10`); the Tailscale CLI isn't needed. A supervisor (`remote::supervise`) checks every five seconds, and at once when a setting changes, and rebinds when the address or port moves.

Traffic is plain HTTP and `ws://`. Tailscale encrypts it between the two devices.

## Pairing

1. **Pair a phone** asks the core for a one-time code (`remote_begin_pairing`) and shows it as a QR code holding `cormux://pair?host=<address>&port=<port>&code=<code>&name=<Mac name>`.
2. The phone posts the code to `/v1/pair` with a name for itself and is handed a device id and a token.
3. The phone sends that token with every later request.

A code pairs one phone, once, within ten minutes; showing a new one replaces it. Each phone has its own token, so removing one disconnects it at once (its WebSocket is closed and its token refused) and leaves the others paired. Tokens are kept in `remote-devices.json` in the app's data folder, readable only by the user; the window and the snapshot only ever see a device's id, name and when it paired and last connected.

## Staying awake

While the runner and **Keep this Mac awake** are both on, Cormux holds an idle-sleep assertion (macOS's `caffeinate -i`, tied to Cormux's process so it can't outlive it).

- Plugged in, or on a Mac with no battery: always held.
- On battery: held while the level is at or above the floor. Once released, it is taken again only when the level is five points above the floor, or the Mac is plugged in, so a level sitting at the floor doesn't flap.
- The power source is read every 30 seconds, and at once when a setting changes.

This stops the Mac sleeping on its own. Closing the lid still puts it to sleep.

## Staying running

Agents only run while Cormux does, so with the runner on:

- Closing the window hides it and leaves Cormux running.
- A menu-bar item appears, showing the runner's status, with **Open Cormux** and **Quit Cormux**.
- Clicking the dock icon brings the window back.

Quitting (⌘Q or the menu-bar item) still stops every agent, as it always has. With the runner off, closing the window behaves as before.

## API

Every route but `/v1/health` and `/v1/pair` needs `Authorization: Bearer <token>`. A client that can't set a header (a WebSocket or image loader) may send `?token=<token>` instead. Without a valid token the answer is `401`.

Bodies and replies are JSON in the same shapes the window's commands use (`src/lib/ipc/bindings.ts`). An error is `{ "kind": …, "message": … }`: `400` when the request was wrong, `500` otherwise.

| Route | Does |
| --- | --- |
| `GET /v1/health` | `{ app, version, name }`. Open, so a phone can tell "the Mac is asleep" from "I'm not paired any more". |
| `POST /v1/pair` | `{ code, deviceName }` → `{ deviceId, token }`. |
| `GET /v1/snapshot` | The whole `Snapshot`, as the window gets it. Its `remote` field carries the runner's status, including whether the Mac is on battery and being kept awake. |
| `GET /v1/engines` | The agent CLIs installed on the Mac. |
| `GET /v1/engines/models?engine=` | The models a new thread can start on. |
| `POST /v1/threads` | `CreateWorkspaceInput` → `{ workspaceId, threadId }`. |
| `GET /v1/threads/{id}/events?afterSeq=&beforeSeq=&limit=` | A window of the transcript: newest rows by default. |
| `GET /v1/threads/{id}/conversations` | The thread's conversations. |
| `POST /v1/threads/{id}/prompt` | `{ text, attachments }` → the sent message. Attachments are `{ name, dataBase64 }`; a `path` is refused. |
| `POST /v1/threads/{id}/stop` | Stops the turn. |
| `GET /v1/threads/{id}/models` | The model the thread is on (`current`) and the ones its engine offers. |
| `GET /v1/threads/{id}/teardown` | The `TeardownPreview` for the thread's workspace: what deleting it loses, and whether the branch would go too. |
| `POST /v1/threads/{id}/teardown` | `{ deleteBranch }`. Deletes the thread as the window's teardown does: its workspace and worktree, and the branch if asked. |
| `POST /v1/threads/{id}/delete-when-merged` | `{ on }`. Ticks or unticks Delete once merged, as the window's ⋯ menu does; which threads are ticked is the snapshot's `persisted.deleteWhenMerged`. |
| `POST /v1/approvals/{id}` | `{ approved, denyReason }`. |
| `POST /v1/questions/{id}` | `{ answers }`. |
| `POST /v1/media/resolve` | `{ source, workdir }` → `{ kind, name, url, previewUrl }`, or `null`. `source` is the reference as the agent wrote it. |
| `GET /v1/media/{name}` | A file from the media folder, the only folder served. Honours `Range`. |
| `GET /v1/ws` | The live connection, below. |

Deliberately absent: settings, repos, git, pull requests, terminals and diffs. Those stay on the Mac.

### The live connection

The server sends, as JSON text frames with a `type`:

| `type` | Fields | Meaning |
| --- | --- | --- |
| `hello` | `version` | First, once: the snapshot version as the connection opened. |
| `stateChanged` | `version`, `change` | Something the snapshot shows changed: refetch it. Versions are consecutive. |
| `resync` | | The phone fell behind and missed changes: refetch the snapshot. |
| `notification` | `payload` | What the Mac would raise as a desktop notification. |
| `toast` | `payload` | What the window would show as a toast. |
| `threadEvent` | `threadId`, `event` | An event on a thread the phone follows, as the window's stream sends it. A lagged stream says so in the event, and the phone reads what it missed with `afterSeq`. |
| `error` | `message` | A message the server couldn't act on. |

The phone sends `{ "type": "subscribe", "threadId": … }` and `{ "type": "unsubscribe", "threadId": … }`, for up to 32 threads at once. To open a thread without a gap, subscribe first, then load its events.

The server pings every 25 seconds. It closes the connection when the runner is switched off or the phone is removed.

## Rules and edge cases

- A prompt from a phone goes through the same `turn::submit` as one typed in the window, so **Run everything**, pausing and queued prompts behave identically.
- An approval the window answered first is refused for the phone, and the other way round; both then see it settled.
- Media is served by file name only. A name with a path separator, or starting with a dot, is `404`.
- Dev builds keep their own data folder, so a dev build and the installed app have separate paired phones. Both default to the same port, so only one can listen at a time.

## Known gaps and open questions

- **The snapshot is the window's.** A phone refetches the whole thing on every change, which costs data and battery over a phone connection, and it carries things a phone has no use for. It needs a slimmer or incremental form.
- **No push notifications.** `notification` only reaches a phone whose app is open. Reaching a backgrounded app needs APNs.
- **Closing the lid sleeps the Mac.** Preventing that needs root (`pmset disablesleep`).
- **Not launched at login.** After a restart the runner is unreachable until Cormux is opened.
- **A company VPN that also uses `100.64.0.0/10` on a tunnel interface** could be mistaken for Tailscale. Untested.
- **No HTTPS.** Adding `tailscale serve` in front would give it without changing the runner.
