# 12 · Composer

## Summary

The composer is the message box pinned to the bottom of every thread. The user types instructions to the selected thread's agent; Enter sends. It shows which engine and thread you're talking to and holds the thread's Pause/Resume control.

## Why it exists

Steering is the user's main job while agents work: clarifying scope, redirecting, answering questions. The composer is always in the same place, always addressed to the thread in front of you, and makes it obvious who will receive the message.

## Where it lives

- `<form class="composer" id="composer" data-od-id="composer">` inside `.composer-wrap` at the bottom of the thread panel.
- Hooks: `composer`, `composer-send`, `composer-pause`.

## Anatomy

1. **Textarea** (`#composer-input`), one row tall to start, placeholder `Message <role>…` (for example `Message Lead…`). Visually labelled only by its placeholder; has a screen-reader label `Message the agent`.
2. **Footer row:**
   - **Meta** (left): the engine mark, `<Engine> · <role>` (for example `Claude Code · Lead`), the **model picker**, and, when the thread is running, a ghost **Pause** button (pause icon) or **Resume** button (play icon).
   - **Model picker** (`composer-model`): a ghost button showing the thread's model that opens a menu of the engine's models. A model is always a named one with its version, never "Default": a thread that was never picked one starts on the model last picked for its engine, or the engine's newest, and keeps it. Only the newest version of each model family is offered, except that Claude keeps Opus 5.5 beside Opus 5.6 while the two are trialled. Claude lists Fable 5.2, Opus 5.6, Opus 5.5, Sonnet 5.5 and Haiku 5.5 (passed as full `--model` ids); Codex and Antigravity list what their CLIs say they offer. The pick is saved per thread, used on every later spawn, and applied to a live engine before its next turn (Claude's `set_model` control request, the next `turn/start` for Codex, a session option for Antigravity). The **effort picker** beside it works the same way, but keeps a `Default` entry for the engine's own level; for Antigravity it sets the model's thinking level.
   - **Usage meter** (`composer-usage`): once the engine reports usage, a small mono line such as `22.3k · 11% · $1.23`: tokens in the latest turn's context (cached ones included), how full the context window is, and what the thread has cost so far. Parts the engine doesn't report are left out, and the tooltip says so (`cost not reported`) instead of showing zero. The thread tab's tooltip has the same sentence, or `Usage not reported`.
   - **Attach** (`composer-attach`, paperclip): opens the file picker for images and files. Pasting (`⌘V`) or dropping files on the composer attaches them too. Disabled while a plan waits for review, since a reply then is plan feedback.
- **Attachments** (`composer-attachments`), above the input once there are any. An image is a 64px thumbnail with no caption, its name in the tooltip (a pasted screenshot is named `pasted-<date-time>.png`) and a round x on its corner to remove it; images picked or dropped from Finder get their thumbnail from the core. Any other file is a chip with a file icon, its name and an x. Each pasted or browser-dropped file is limited to 20 MB.
- **Repo aliases:** typing `@` at the start of a word opens a **Repositories** picker of the repos set up in Cormux, each as `@<name>` (spaces become dashes) with its folder. Arrows move, `↵` or `⇥` picks, `Esc` closes. Picking inserts `@cormux ` in the draft. When the message is sent, each `@alias` of a configured repo is replaced by that repo's absolute path, so the agent can read or change another repo; emails (`me@example.com`), scoped packages (`@tauri-apps/api`) and unknown names stay as typed. Works for every engine, and the hint line shows `@ repos` once a repo is set up.
- **Task aliases:** with ClickUp set up, typing `#` at the start of a word opens a **Sprint tasks** picker of your tasks on the sprint board (the ones the Sprint page shows): each as `#<ref>` (the task's custom ID when the workspace has them, else ClickUp's own ID), its name and status, matched on either. Picking inserts `#ENG-123 `. When the message is sent, each `#ref` of a sprint task becomes `ENG-123 “<name>” (<link>)`, and the mentioned tasks' descriptions (up to 2,000 characters each) are added under `ClickUp tasks:` so the agent has the context; a description that takes over 3 seconds to load is left out. A heading (`# Notes`), a PR number (`#482`) or any `#` word that isn't a task stays as typed. The hint line shows `# tasks` when there are tasks.
- Sending passes every attachment to the agent by path: picked and dropped files keep theirs, pasted ones are saved under the app's data folder (never the worktree). Images up to 5 MB also go to the model directly. A message can be attachments alone. The conversation shows the message with `Attached: <names>` under it.
   - **Hint** (right of meta): `↵ send  ⇧↵ new line`.
   - **Send** button: a square primary button with an up-arrow icon, accessible name `Send to agent`.

## States

| State | Appearance |
| --- | --- |
| Empty | Send disabled. |
| Has text | Send enabled. |
| Thread running | Pause shown. |
| Thread paused | Resume shown. |
| Thread idle or provisioning | No Pause/Resume. |

## Behaviour

### Growing
The textarea grows with its content up to **200px**, then scrolls internally. It shrinks back after sending.

### Sending
- `↵` sends (unless an IME composition is in progress). `⇧↵` inserts a new line. Clicking Send also sends.
- Whitespace-only messages are ignored.
- On send:
  1. The input clears and shrinks; Send disables.
  2. The message is appended to the selected thread as a user bubble with time `now`, and the thread scrolls to the end.
  3. After 900ms the agent acknowledges:
     - Running: `Noted. I’ll factor that in before the next edit and flag anything it changes.`
     - Paused: `Noted. I’ll apply that as soon as you resume me.`

Messages go to the *selected thread only*, never to the whole workspace.

### Steering a working agent
- Each message is its own bubble, however fast they're sent: user messages never run together the way the agent's streamed chunks do.
- A message sent while a Claude agent is working is a **steer**: the CLI takes it in at its next tool call, or starts its next turn on it if the turn ends first. Until then the bubble sits at the end of the thread, dimmed with a dashed border and `Queued · the agent reads it at its next step` under it. Once the agent reads it, it moves to where it did so, after whatever the agent did before, and looks like any other message.
- A queued message that the agent will never read (the turn is stopped, paused or interrupted, or the engine exits) lands where that happened instead of waiting forever.
- Codex steers its turn at once and Antigravity folds the message in without saying when, so their messages show where they were sent, as before.
- `⌥↵` **interrupts and sends**: the current turn is cancelled, the step `You interrupted the agent` goes in, and the message starts the next turn right away. For an agent that isn't working, `⌥↵` sends as `↵` does.

### Pause and Resume (interrupt and hold)
- **Pause** is not a true freeze mid-request. It **cancels the current turn** (Claude interrupt), then holds the thread: status `paused`, step `You paused the agent` (pause icon), live row `Paused by you` / `Resume to let the agent continue.`, amber tab and sidebar dots, and the workspace stops counting the thread as working.
- Messages typed while paused are **queued** (not sent to the engine until resume).
- **Resume** sets the thread back to `running`, adds `You resumed the agent` (play icon), and sends the queued messages as the next turn (or `continue` if the queue is empty).
- Pausing unlocks the branch picker when no other thread is still running.
- A paused Reviewer delays finishing its review until resumed.

## Keyboard and accessibility

- The textarea has a proper (visually hidden) label.
- The hint is `aria-hidden` since the behaviour follows platform conventions.
- Send is a real submit button with an accessible name, disabled (not just inert) when empty.

## Data model

- Writes to the selected thread (`curAgent()`): `timeline`, `paused`.
- Reads `engine`, `role`, `status`, `paused`.

## Simulated in the prototype

- The agent's reply is a canned acknowledgement. A real build writes the message to the engine process's input (or its API) and streams the response back as conversation items.
- Pause is a flag. A real build must actually suspend the engine (signal the process or use the engine's interrupt), and define what happens to an in-flight tool call.

## Known gaps and open questions

- No attachments: files, images, screenshots, or links to lines in the diff.
- No `@` mentions for files, other threads or Skills.
- No slash commands (for example `/plan`, `/test`, `/review`).
- ~~No way to interrupt and replace the agent's current step (as opposed to pausing).~~ **Fixed:** `⌥↵` interrupts and sends.
- No message history (`↑` to recall).
- ~~Drafts aren't kept per thread~~ **Fixed:** each thread has its own composer draft when switching tabs.
- No "Stop" (end the task) distinct from Pause.
- Should the composer be available in idle threads that have finished? It is today, and that's probably right, but the reply copy assumes active work.

## Focus

The composer is where focus lives in a conversation, so typing always has somewhere to go.

- Opening a workspace on a thread, switching threads, opening a scratch, coming back from another tab (Plan, Git) or with `Ctrl+Tab`, and returning to the app with nothing focused all put focus in the input.
- Clicking a footer control (Plan, attach, New session, pause), picking a model, stopping the agent, and answering an approval card all leave focus in the input.
- Typing a character while focus has drifted somewhere that isn't a field (after clicking in the conversation, say) moves focus to the input and types it there.
- It never takes focus from another field, an open dialog, menu or list, or from tabs the user is moving through with the arrow keys.

