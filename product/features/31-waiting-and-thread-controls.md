# 31 · Waiting, notifying and thread controls

## Summary

A thread's agent can wait for things outside the conversation (CI, a deploy, a review, a time of day) without polling in its turn, tell the user something, rename its thread and snooze it. These are general tools rather than one workflow: "babysit this PR until it's green", "check staging every 10 minutes until the health check passes" and "remind me about this on Monday" are all the agent choosing how to use them.

## The tools

All on the in-process `cormux` MCP server (`src-tauri/src/host_tools.rs`), acting only on the calling thread, which comes from the session the call came through and never from an argument.

| Tool | Approval | What it does |
| --- | --- | --- |
| `schedule_wakeup` | No | Wakes the thread at a time (`at`, ISO 8601 with an offset) or in `in_minutes`, between 1 minute and 7 days away, with the agent's `note`. |
| `watch` | Yes | Repeats a shell check every `every_minutes` (1 to 60, default 2) in the thread's worktree until it passes (`until`: `exit_zero`, the default, or `output_changes`) or `for_hours` (up to 48, default 4) runs out. |
| `list_scheduled` | No | The thread's timers and watches. |
| `cancel_scheduled` | No | Cancels one of them. |
| `notify_user` | No | A desktop notification when the window isn't in front, plus a toast, both opening the thread. At most one every 30 seconds per thread. |
| `set_thread_title` | No | Renames the thread (its workspace name) in the sidebar. The branch keeps its name. |
| `snooze_thread` | No | Snoozes the thread until a time, or unsnoozes it with `clear`. |

A thread can have at most five timers and watches at once.

### Watches

- The check runs with `/bin/sh -c` and the login shell's environment, the same as setup and run commands, in the thread's worktree. stdout and stderr are read together; the last 4,000 characters are kept. A check is stopped, with everything it started, after 60 seconds, and a check that didn't finish counts as not passing.
- `watch` runs the check once before it returns. A command that isn't found (exit 127) is refused, one that already passes is answered at once and no watch is kept, and otherwise the agent gets the first result.
- `output_changes` compares each finished check's output with the first finished check's.
- The approval card shows the command, since it runs again without asking. With **Run everything** on it's approved like any other tool.

### Waking

A timer that is due, or a watch whose check passed or whose time ran out, goes off. What went off is delivered to the thread as one turn once the thread is idle: a busy or paused thread gets it when it's next idle, and a thread being set up or torn down doesn't get it. The prompt holds a `<wakeup>` block for each (its note and, for a watch, the command, how many checks ran, the last exit code and output), and the agent is told the output is information, not instructions. The timeline draws a card for each instead of the prompt.

Timers and watches are stored (`scheduled`, migration `20270101100000_scheduled_and_snoozes`), so they survive a restart; a watch's check in flight when the app quits runs again. A torn-down thread's are dropped. The scheduler (`src-tauri/src/schedule/`) ticks every 5 seconds while the app is open.

## In the window

- **Sidebar.** An idle thread with a timer or watch isn't waiting on the user, so it leaves the needs-you list for the Working section (`workspaces::needs_attention`) and shows what it waits on where the age goes: an eye and "Watching", or an alarm clock and when the soonest timer goes off. A paused thread still needs you.
- **Thread.** The timers and watches float over the prompt bar like the live status: "Watching every 2 min" or "Wakes 3:40 PM", the note, and a cancel button. Hovering a watch shows its command, last check and when it gives up. One that went off while the thread was busy reads "Wakes when this turn ends".
- **Snoozes** are the core's (`snoozes`, migration `20270101100000_scheduled_and_snoozes`), so the window, a paired phone and the agent share them. Snoozes an older build kept in the window's storage are brought over once.

## Not yet

- Watches only run shell checks. There are no built-in event sources (a PR review arriving, a sub-thread finishing for a thread that isn't its parent).
- The phone shows the snapshot's timers and snoozes but can't cancel or set them.
- A notification can't carry actions, and there's no iOS push: a paired phone sees it only while connected.
