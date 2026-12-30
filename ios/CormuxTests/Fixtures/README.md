These are real responses from a running Cormux runner (a dev build, `pnpm tauri dev`), saved
with `curl`. Don't edit them by hand: capture them again when the Mac's shapes change.

| File | From |
| --- | --- |
| `snapshot.json` | `GET /v1/snapshot` |
| `health.json` | `GET /v1/health` |
| `engines.json` | `GET /v1/engines` |
| `models-claude.json` | `GET /v1/engines/models?engine=claude` |
| `thread-events.json`, `thread-events-tools.json` | `GET /v1/threads/{id}/events?limit=400` |
| `approval-already-decided.json` | The body of the 500 from `POST /v1/approvals/{id}` for an approval already answered |
| `ws-frames.jsonl` | Frames from `GET /v1/ws` during one turn, one per line |

Two values are swapped out because this repo is public: the Mac's Tailscale address is
`100.64.0.10` and its name is `Example-Mac`. Do the same when you capture them again.
