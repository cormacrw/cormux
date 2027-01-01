# Cormux for iPhone

A remote control for Cormux on your Mac: see which threads need you, answer approvals and
questions, read replies, send messages, and start and delete threads. It talks to the remote runner
(`product/features/30-remote-runner.md`) over Tailscale and holds no state of its own.

## Build and run

Open `Cormux.xcodeproj` in Xcode (26 or later; the app runs on iOS 17 and up), pick your
iPhone and run. Signing is automatic under the team set in the project. The one package,
MarkdownUI, is fetched by Xcode on first build.

On the Mac: Settings › Remote, turn the runner on, choose **Pair a phone**, and scan the code
with the app or the Camera app. Both devices need Tailscale on.

From the command line:

    xcodebuild -project Cormux.xcodeproj -scheme Cormux \
      -destination 'platform=iOS Simulator,name=iPhone 17' build

## Layout

| Folder | What is in it |
| --- | --- |
| `Cormux/Models` | The runner's JSON as `Codable` types. They decode leniently: unknown fields, enum cases and event types are kept out of the way, never an error. |
| `Cormux/Networking` | `RunnerAPI` (HTTP), `RunnerSocket` (WebSocket), the pairing link, the Keychain. |
| `Cormux/Sync` | `RunnerClient`, the one object the views read, and the pure rules it runs on: `SnapshotSync` (when to refetch), `Backoff`, `LinkDiagnosis` (unreachable or unpaired). |
| `Cormux/Threads` | The thread list's ordering, unread and snooze rules, the timeline fold and the reply parser, ported from `src/lib/thread`, and the per-thread store. |
| `Cormux/Views` | SwiftUI only. No networking here. `Views/Blocks` draws a reply's charts, diagrams, math, diffs, test runs, JSON and task drafts, and runs its HTML previews, each in a live web view kept only while it is near the screen. |
| `Cormux/WebBlocks` | The page that draws mermaid diagrams and math, which the app keeps as pictures. `Vendor` is mermaid and KaTeX, copied from `node_modules` by `node scripts/vendor-ios-web-blocks.mjs`; run it again after bumping either. |

Push notifications aren't built. `RunnerClient.present(_:)` is where a `notification` from the
socket becomes a banner, and where an APNs payload would be handed in later.

## Transport security

The runner speaks plain HTTP on a Tailscale address (100.x.y.z), and the tunnel does the
encrypting. `Cormux-Info.plist` sets `NSAllowsArbitraryLoads`. The narrower
`NSAllowsLocalNetworking` was tried first and iOS blocks 100.x addresses under it (error
-1022). An exception domain would have to hard-code one Mac's address, and the address comes
from the pairing code.

## Tests

    xcodebuild -project Cormux.xcodeproj -scheme Cormux \
      -destination 'platform=iOS Simulator,name=iPhone 17' test

The unit tests cover decoding, the sync and reconnect rules, list ordering and the timeline.
Their fixtures in `CormuxTests/Fixtures` are captures from a real runner; see the README there
for how to take them again.

### Walkthrough

The `CormuxWalkthrough` scheme drives the real app against a real runner and saves
screenshots. It starts real agent turns, so point it at a dev copy of Cormux
(`pnpm tauri dev`, runner on; the simulator reaches it at 127.0.0.1).

    TEST_RUNNER_CORMUX_PAIR=127.0.0.1:47600:<device token>:<Mac name> \
    TEST_RUNNER_SHOTS=/tmp/shots \
    xcodebuild -project Cormux.xcodeproj -scheme CormuxWalkthrough \
      -destination 'platform=iOS Simulator,name=iPhone 17' test \
      -only-testing:CormuxUITests/Walkthrough/testScreens

`TEST_RUNNER_DARK=1` takes them in dark, `TEST_RUNNER_ACCENT=violet` in an accent. Each test's
comment says what it needs waiting on the Mac.

### Debug hooks

Debug builds only, read from the launch environment:

- `CORMUX_DEBUG_PAIR=host:port:token[:name]` pairs without a code, since the simulator can't
  scan. `none` unpairs.
- `CORMUX_DEBUG_SCHEME=dark|light` fixes the appearance.
- `CORMUX_DEBUG_GALLERY=all` opens every reply block instead of the app, with no Mac needed;
  a sample's name (`chart`, `mermaid`, `mermaid-more`, `math`, `diff`, `json`, `run`, `tasks`)
  opens just that one.
- `CORMUX_DEBUG_STATES=list-loading|list-error|thread-loading|thread-error` shows that loading
  skeleton or error screen, with no Mac needed.
