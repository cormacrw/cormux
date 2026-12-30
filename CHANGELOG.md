# Changelog

Each GitHub release shows the bullets under its version's heading, such as `## 0.1.10`, newest first. Add a section when you bump the version; the release workflow fails before building if the section is missing or empty.

## 0.1.33

- The Mac app is now signed with an Apple Developer ID and notarized by Apple, so it opens straight after you drag it to Applications. You no longer need to run `xattr` in Terminal.

## 0.1.32

- iPhone app: a conversation no longer goes blank on iOS 26 when you open a thread, tap the message field or type onto a second line.
- iPhone app: the message field reliably empties after you send, including when the keyboard was mid-correction or dictation was still finishing.

## 0.1.31

- The remote runner can now delete a thread for a paired phone, after telling it what would be lost, and can tell it which model a thread is on.
- The iPhone app's source is in the repository (`ios/`), to build with Xcode. It lists threads most recent first with Unread and Snoozed sections, and swiping a thread snoozes or deletes it.

## 0.1.30

- New: a remote runner, for supervising agents from a phone. Settings → Remote turns on a small server inside Cormux that is reachable only over your Tailscale network. It is off by default, and the phone app that uses it isn't out yet.
- Phones pair by scanning a QR code in Settings. Each paired phone is listed there and can be removed, which disconnects it at once.
- While the runner is on, Cormux keeps the Mac from going to sleep on its own, on mains power or above a battery level you set. Closing the lid still puts it to sleep.
- While the runner is on, closing the window leaves Cormux running, with an item in the menu bar to open it again or quit. Agents keep working.
- Cormux has a new app icon, and a matching one in the menu bar.

## 0.1.29

- Cormux can run threads on OpenAI's Codex and Google's Antigravity as well as Claude Code. Each needs its own CLI installed and signed in (`codex`, `agy`); Settings → Agents shows which are on your Mac and lets you pick the default.
- The new-thread page has an Agent picker, so one thread can run on a different agent from your default. A thread keeps the agent it starts on.
- Codex threads run in Codex's own sandbox: they edit freely inside their worktree and ask before writing anywhere else, using the network or committing.
- The model picker always names a model and its version, such as Fable 5.2, instead of "Default". A new thread starts on the model you last picked for that agent, and only the newest version of each model is listed.
- Threads an agent starts are now independent, sitting in the sidebar like ones you started, unless the agent asks for a sub-thread that reports back.
- A sub-thread's report shows as a card in its parent thread, instead of as a message signed "You".

## 0.1.28

- Threads with new activity since you last opened them show as unread, in bold, until you open them.
- ⌘↵ in a thread's prompt sends the message and takes you to the next thread that needs you. Choose newest unread or oldest waiting in Settings → General; snoozed threads are always skipped.
- Switching a thread's branch no longer shows a toast.
- Toasts about a thread only show while you're on it, instead of popping up for threads in the background.
- The sidebar's PR icons stay up to date on their own, checking every couple of minutes and when you come back to the app, instead of only after you open the thread.

## 0.1.27

- Approved pull requests get their own icon in the sidebar: the PR icon with a check, so you can see which branches are ready to merge.
- Snoozed threads come back on time even if your laptop was asleep when the snooze ended, instead of staying hidden for hours afterwards.

## 0.1.26

- Threads stay in Working while their agent waits on any background task (a test run, build, monitor, workflow or subagent), instead of jumping to the needs-you list as soon as a turn ends.
- Deleting a thread stops everything its agent started, including dev servers and background shells that used to keep running.
- Find a thread from the command palette by its PR number: `482`, `#482` and `pr 482` all work, and the PR shows next to the thread.
- The palette also searches each thread's references (the PRs, tickets and docs its agent pinned), so a ticket id finds the thread that worked on it.
- The palette no longer lists Review PR commands.
- Sending a message to a snoozed thread brings it back to the list.

## 0.1.25

- Right-click a thread in the sidebar to snooze it for 1 hour, 3 hours, until tomorrow morning or until next Monday. Snoozed threads wait in a collapsible Snoozed section and come back on their own, or straight away with Unsnooze.
- The same menu can delete a thread, after the usual confirmation.
- Sidebar rows drop the status dot. A PR icon in the corner shows when the branch has a pull request (open, draft, merged or queued), and long branch names truncate to make room for it.
- The PR button is gone from the workspace header; ⌘P still opens the PR, or Create PR when there isn't one.
- New Open in Editor button in the workspace header (⌘⇧O), opening the worktree in Zed by default. Pick another editor in Settings › General.

## 0.1.24

- Opening a new thread no longer shows a "couldn't run git rev-parse" error while its worktree is still being set up. The stack and Changes panels stay empty until the worktree is ready.

## 0.1.23

- Threads can always be deleted now, even if their worktree was deleted or broken outside Cormux, their repo was moved, or git won't delete their branch. A branch git refuses to delete is kept, and a toast says why.
- A worktree deleted outside Cormux no longer blocks starting a new thread on the same branch.
- A failed delete hands the thread straight back to retry, instead of hiding it until the app restarts.
- Errors about a missing file or folder now name it, instead of a bare "No such file or directory".
- A new thread's setup no longer fails when the Changes panel can't watch its folder.

## 0.1.22

- Messages sent to a running thread go to the agent straight away, and the thread stays running while the agent has one queued.
- Threads recover better from a quit or crash: an agent that exits mid-turn ends its turn on reload, and reviews and findings left half-done are put back.
- Reviews: checking out a reviewed PR uses a branch of Cormux's own, a retargeted review's Changes panel follows the new base, and the PR draft shows as soon as it's ready.
- Diff comments go to the workspace's live thread, and revealing a file in Changes scrolls only the diff.
- Git checks that can't get an answer now say so instead of reading as "no", and Settings › Agents tells checking apart from a failed check.
- Command palette: retired threads are offered again, and Findings appears only where the Findings tab exists. New session is offered only when a thread has one.
- The menu bar's New Thread, Settings and palette items follow the same rules as their shortcuts, Esc closes slide-outs consistently, and every external link opens in your browser.
- Sub-threads are no longer offered the tool to create threads, and approvals survive internal errors instead of getting stuck.
- Lots of internal restructuring for steadier behaviour across the core and the UI.

## 0.1.21

- New effort picker in the composer: effort is saved per thread, passed to Claude, and can be switched on a running session. ⌘⇧R, ⌘⇧M and ⌘⇧E open the repo, model and effort pickers from the keyboard.
- The new thread screen takes attachments: attach, paste or drop files and images into your first message.
- Images in a thread open over the workspace instead of behind the header, with pinch or ctrl-scroll zoom, drag to pan, and +, - and 0 shortcuts.
- Deleting a workspace no longer holds up new threads while its files are removed.
- Safer git handling: discarding a file can no longer delete a similarly named one, branch names are validated before reaching git, and two branches can no longer share a worktree folder.
- Agent threads are sturdier: pausing no longer leaves a thread stuck running, racing prompts can't start two agents, abandoned approvals are denied instead of left pending, and the agent CLI is fully shut down when it exits or the app quits.
- GitHub fixes: review comments GitHub rejects are moved into the review body, PR sync survives a missing repo folder, and the real `gh` auth error is shown.

## 0.1.20

- Cormux stays quicker as your history grows: snapshots read about six times faster on large stores, and state updates cause far fewer refetches and less work per keystroke and per sort.
- The window appears once fonts are ready, and the app ships about 167 kB less in fonts.
- Agent threads are sturdier: a stray line of output no longer ends a thread's event stream, an approval left unanswered when a turn ends no longer leaves the dock badge stuck, and the agent CLI is always shut down fully.
- Terminal and run-app output keeps multi-byte characters whole, and the run monitor does much less work once the app is running.
- GitHub requests time out after 30 seconds instead of hanging, and PRs show real timestamps. Repos refresh in parallel.
- UI fixes: toasts no longer stack on top of each other, the wordmark centres on the sidebar, command palette rows line up with or without an icon, the sprint, settings and repo headers drag the window, and composer hint chips hide when a pinned pane narrows the bar.
- The credentials file is now created readable only by you.

## 0.1.19

- Cormux starts much faster: the code loaded at launch is down from about 2 MB to under 400 kB, with the diff viewer and secondary views loading when you first need them.
- Threads load when you open them instead of all at launch, so startup no longer slows down as your history grows. Long threads show their newest events first, with a Show earlier messages button. Find searches what's loaded.
- Long threads and fast replies stay smooth: updates land once per frame, only the part of a reply still being written re-renders, and collapsed sections render when opened.
- Much less background work: diffs run only for the workspace you're viewing, and memory sampling, branch polling and focus syncing are far lighter. Finished threads no longer animate in the sidebar, and Claude sessions idle for 30 minutes shut down and resume on your next prompt, which also ends any background shells they started.
- Large diffs are easier on the app: lockfiles, generated files and files over 1,500 lines start collapsed, and very large patches are truncated with a notice. Rarer languages such as Dockerfile are no longer highlighted in diffs.
- Fixed thread events being lost or shown twice around reconnects, the Thinking status not showing, the running tool group collapsing early, and behind counts going stale after a restart.

## 0.1.18

- When an agent asks you something, the question appears in a card with options to pick from and a box for your own answer.
- Threads keep running while background subagents work, and Stop ends those subagents too.
- Deleting a workspace only asks for confirmation when the worktree has uncommitted changes, and a branch holding commits that exist nowhere else is kept by default.
- The composer's base branch picker is gone. Threads start from the repo's default branch, and the agent moves to another branch if your first message asks for it.
- New branches get a descriptive name from Haiku before the worktree is created.
- Claude threads can list closed threads and read their transcripts to pick up earlier work.
- Agents screenshot visible changes without being asked.
- A child thread finishing after its parent was killed no longer brings the parent back.
- Agent names and clay faces are gone; threads show their role instead. The context growth sparkline is gone from the prompt bar, and the teardown toast no longer appears.
- Codex and Gemini are removed. Existing threads from either carry on as Claude threads, starting a fresh session.

## 0.1.17

- Claude threads can hand work to other threads. An agent can start a new thread on its own branch and worktree, check on threads in the same repo, and send follow-ups to the ones it started. Those threads report back on their own when they finish a turn, get blocked or fail setup.
- Threads started by an agent sit under their parent in the sidebar, and the parent's header cost includes them. Starting a thread or messaging one asks for your approval as usual, and only you can answer a child thread's approvals.
- Every thread now gets its own worktree, with a flat thread sidebar and an empty thread as the first page. Working threads move into a collapsible Working section once you leave them.
- Finished replies render diagrams, charts, math, diffs and JSON as rich blocks, test runs are summed up, and the prompt bar shows context growth.

## 0.1.16

- Screenshots and recordings an agent references in a reply now show inline in the thread, and they survive the worktree being torn down. Every engine is told at startup that the thread renders them, so agents embed captures instead of just naming the path.
- Scoped work can show as a hierarchy in the conversation: the epic with its scope and done-when list, then its tasks and subtasks, with a total of points. It's opt-in through the `cormux-task-cards` skill in the repo (see the README to install it).
- The sidebar now sits flush to the window edges, and the traffic lights move in to match.

## 0.1.15

- The "cormux" wordmark falls away with the greeting when you send a conversation's first prompt, and rises back when you start a new session. It stays hidden while a thread has a conversation going.
- Pinning Git or Output beside the conversation is smooth again, and the tray now slides over the conversation instead of under it.
- Pages appear without the wordmark flashing sharp through their glass cards.
- In full screen the sidebar moves up into the space the traffic lights leave, and the DEV badge sits in the sidebar footer.
- Claude is the only engine for now: Cursor is gone, and existing Cursor threads carry on as Claude threads.
- Opening a workspace without gh-stack installed no longer shows a "Something went wrong" toast, and error toasts show the real message.

## 0.1.14

- A new look: frosted macOS glass over a colour theme. Pick Neutral or a bold colour in Settings › Appearance; it tints the window, the glass and the buttons, with a faint "cormux" behind it all. The window opens already drawn in your theme.
- Starting a new session clears the thread to a greeting just above the prompt bar. From there, resume an earlier conversation (the agent picks its session back up) or pick a task to work on.
- Bangs replace scratch macros: type `!name` in any prompt bar to drop in a saved prompt, or in the command palette to start a scratch with it.
- The Week page plans your TODOs and sprint tasks onto days, with a switch to hide weekends. Homebase shows today's tasks, and the TODOs page is gone.
- Tasks open in one flyout that slides over Homebase, Week and Sprint. TODOs now have IDs like `CMUX-12`; `#CMUX-12` in a prompt points the agent at the task, just like a ClickUp task.
- Git and Output slide out over the conversation, can be pinned beside it, and toggle with ⌘G and ⌘O.
- The workspace header keeps its actions in ⋯, with icon buttons to run, stop and restart the app. The sidebar groups workspaces by repo.
- The New workspace dialog opens instantly, with a searchable base branch picker.

## 0.1.13

- Ctrl+Tab switches between workspaces and the main pages (Homebase, TODOs, Sprint), most recent first. Tap it to jump back to where you were, or hold Ctrl to pick from a list.
- Type `#` in the composer to pick a task from your sprint board. It's sent as the task's ID, name and link, with its description for the agent.
- Agent replies type out quickly instead of falling far behind, one reply at a time, and formatting no longer flickers as it types.
- The composer keeps focus: opening or returning to a conversation, using its controls, or just starting to type puts you back in the prompt.
- New shortcuts: ⇧⌘] and ⇧⌘[ move between a workspace's tabs, ⇧⌘N starts a thread, and ⇧⌘P switches plan mode. Settings now lists every shortcut.
- Attached images show as large thumbnails, including ones picked or dropped from Finder.

## 0.1.12

- Attach images and files in the composer: paste a screenshot, drop files on it, or pick them with the paperclip. The agent gets each file by path, and the model sees images.
- Type `@` in the composer to pick one of your repos; `@cormux` is sent as that repo's folder, so an agent can work across repos.
- Find in a thread or scratch with ⌘F, with highlighted matches you can step through, even in long threads and collapsed steps.
- Each thread shows its tokens, how full its context is and what it has cost, with totals in the workspace header and on Homebase. Claude's usage is now read correctly, cached tokens included.
- Override the run command for one workspace, inline in its Output tab.
- Dismiss review findings you won't act on, and restore them; dismissed ones aren't sent to an agent or posted with the review.
- Fable is in the model picker for Claude threads.
- Menus in New workspace, New scratch, Findings and Plan match the rest of the app instead of using the system's.
- A new workspace's branch name is only checked against workspaces of the same repo.

## 0.1.11

- Plan mode for Claude threads: switch it on in the composer and the agent writes a plan before touching anything. The plan opens in its own tab, where you can highlight any part of it and comment, send the comments back for a revision, or approve it so the agent carries it out. While a plan waits, the agent shows as waiting for you instead of working.
- The skill picker opens for a `/` typed anywhere in the composer, and lists Claude Code plugin skills too.
- Discard uncommitted changes from the Changes panel, one file or all of them.
- Moved or renamed files show once in Changes, as a rename.
- The sidebar can be resized by dragging its edge.
- Deleting an unmerged local branch, such as a stacked one, asks first instead of failing, and only asks when the branch isn't safely pushed.
- A workspace's agents leave the sidebar as soon as it starts deleting.
- Appearance comes first in Settings.
- Sprint points include a half point, and the sprint board no longer lists assignees.

## 0.1.10

- Release notes on GitHub now list what changed in each version.

## 0.1.9

- The sprint board only shows tasks assigned to you.

## 0.1.8

- New interface font (Outfit) and code font (JetBrains Mono).
- Each agent gets a clay face and a stable name from The Office.
- A repo page, opened from the sidebar, lists its workspaces and local branches and can delete branches nothing has checked out.
- Each agent reply ends with a quiet line showing how long the turn took.
- The composer stays focused after you send a message.
- The New workspace dialog hides the engine picker when only one agent is installed.
- The ticket flyout no longer shows a status.

## 0.1.7

- The / skill picker also lists Claude Code's built-in skills.

## 0.1.6

- A Review button reviews a workspace's branch and fills the Findings tab (⌘I).
- A / skill picker in the composer lists the repo's and your Claude skills.
- Web fetches, web searches and skills show up as quiet timeline lines.
- The Git tab opens instantly and loads diffs as you scroll.
- Create PR opens pull requests as drafts.
- Clicking a toast or notification takes you to its thread or Findings tab.
- Chat text can be selected and copied.
- Header buttons fold into a ⋯ menu when the window is narrow, and Restart is gone.
- The ClickUp key is stored in `~/.cormux/credentials.json` instead of the Keychain.
- Ending a scratch is faster, and the restart toast after a branch switch is gone.

## 0.1.5

- ClickUp sprint board with rich task cards, hideable lanes and points-based progress, plus an In progress section on Homebase.
- A per-repo "Run one instance at a time" setting stops the app in other workspaces when you run it.
- The Git tab's line counts animate and clear as soon as changes are committed.
- Keyboard shortcuts have their own Settings section.

## 0.1.4

- Scratches are listed in the sidebar.
- The sidebar shows repo commit counts and marks running apps.
- Stacked PRs are grouped into cards, and stacks made in other worktrees are picked up.
- Choose which terminal app to open, and open https apps over https.
- Test files are collapsed in diffs, and Vue files are syntax-coloured.
- Homebase and Settings scroll properly, with a pinned Homebase header.

## 0.1.3

- Claude's tool calls and thinking appear live, and threads no longer hang on "Working".
- Stack and Changes are combined into one Git tab.
- A Repos section in the sidebar keeps each repo's default branch pulled.
- Per-thread model picker in the composer.
- Code blocks in replies have syntax highlighting and a copy button.
- Keyboard: Esc stops the agent, ↑/↓ cycle past prompts, ⌘↵ focuses the composer and confirms dialogs.
- Diff comments are restyled as cards, can be cleared, and are counted per stack level.
- A PR prompt setting, and a roomier Create PR dialog.
- Dev builds are clearly marked and keep their own data; repo config lives in `.cormux`.
- Deleting workspaces disappear from the sidebar straight away.
- Fixed removing a repo that has torn-down workspaces or synced PRs.

## 0.1.2

- Fixed the app becoming unclickable after closing a dialog or menu.

## 0.1.1

- Branch pickers list remote branches, and a branch's stack is picked up from GitHub.
- Fixed the UI getting stuck when a dialog or popup didn't finish closing.

## 0.1.0

- First release: workspaces on git worktrees, with Claude and Cursor agent threads.
- Homebase with workspace cards and open pull requests synced from GitHub.
- Changes tab with live diffs and line comments, plus branch switching, pull and rebase.
- Create PR and review workflows, with a Findings tab for review results.
- Run your app with logs in an Output tab.
- Scratches: one-off, read-only conversations against a repo.
- Command palette, global shortcuts, toasts and OS notifications.
- Settings for repos, agents, GitHub and appearance, including light mode.
