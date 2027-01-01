# 29 · Thread references

## Summary

A **References** panel docked beside the conversation holds what a thread's work is tied to, so it stays one click away instead of scrolling past in the prose:

- **Threads**: the thread that started this one, and the threads this one's agent started. Always on.
- **Links**: the things the agent pinned (a pull request, an issue, a ticket, a doc). Behind the experimental flag below.

## Threads

A thread an agent starts with `create_thread` shows in two places only: the sidebar, as a thread like any other, and this panel, on both threads.

- On the starter, a row per thread it started, oldest first, with an arrow pointing down to it. Its second line says **Sub-thread** (it reports back) or **Started from here** (it is the user's to follow), then what it is doing, with a dot: pulsing while it works, amber while an approval waits, red when its setup failed.
- On the started thread, one row for its starter, with an arrow pointing up to it and **Started this thread**.
- Clicking a row opens that thread. A thread whose workspace is closed or being deleted has no row.
- The conversation draws nothing for any of it: not the agent's `create_thread`, `list_threads`, `get_thread`, `read_thread`, `send_to_thread` or `attach_entity` calls (`showsAsReference` in `src/lib/thread/timeline/fold.ts`), and not a sub-thread's report, which still starts the starter's next turn. The agent says in its own words what it started and what came back.
- The sidebar doesn't nest a started thread under its starter.

The rows come from `threadLinks` (`src/lib/thread/thread-links.ts`), off `startedByThreadId` and `parentThreadId` in the snapshot's threads.

## Experimental flag

For links only. Off by default. **Settings › Experimental › References** turns it on, stored as the `experimentalReferences` setting.

- Off: the panel lists no links, Claude sessions start with `mcp__cormux__attach_entity` in `--disallowedTools` and without the prompt sentence about it, and a call that still arrives is refused. Entities already saved are kept.
- The panel follows the switch at once. The tool and prompt are fixed when a session starts, so an agent already running keeps what it started with until its next session.

## The tool

Claude threads get `attach_entity` on the in-process `cormux` MCP server (`src-tauri/src/host_tools.rs`), next to the orchestration tools, and the system prompt asks them to use it whenever the work involves something with a URL.

- Arguments: `name` (a short label, like "PR #42: Fix login redirect") and `url` (http or https only; anything else is refused).
- It runs without an approval: it only writes to Cormux's own database.
- The entity belongs to the calling thread, taken from the session the call came through, never from an argument.
- Attaching a URL the thread already has renames it instead of adding a second row.

Entities live in `thread_entities` (migration 022), are deleted with their thread, and reach the webview in the snapshot as `persisted.entities`.

## The panel

- Shown only while the open thread has a linked thread or an entity. Threads come first, then entities, oldest first.
- Each row shows an icon and a source line read from the URL (`src/lib/thread/entities.ts`): GitHub pull requests and issues show their repo, trackers (Linear, Jira, ClickUp and others) and docs (Google Docs, Notion, Figma, Confluence) their host. Clicking a row opens it in the browser.
- It docks in the right-hand gutter beside the 760px conversation column, above the prompt bar. When the gutter is too narrow, the conversation and prompt bar move left to make room. Below a 900px thread pane it hides, and the conversation keeps the space.

## Not yet

- No way to remove an entity, from the panel or by the agent.
- No panel on narrow windows, and no toggle to hide it.
