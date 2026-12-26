# Working with threads

Use a separate thread for each task. Choose **New worktree** when a task needs its own Git branch and working directory; threads sharing a checkout share its branch, so T3 Code blocks branch switches while one is running.

## Filter the thread list

On web and desktop, open **Projects** beside Search. If you have multiple environments, expand **All environments** and uncheck the ones you want to hide. This also hides their drafts and search results. Check **All environments** to show everything again.

The app remembers your choices on this device. New environments appear by default. If you hide the last environment that contains your selected project, the filter switches to **All projects**. If you uncheck every environment, the app remembers the project and restores it when you select an environment that contains it.

## Start a thread

- **Web and desktop**: **New thread** opens the project picker when you have multiple open projects (unless the sidebar is filtered to one project). `Shift`-click to start in the current project. To reuse an existing worktree, choose **New thread in this worktree** from the branch toolbar.
- **Mobile**: **New thread** uses the current, filtered, or last-opened project. Disable **Settings → General → Use last project** to pick every time.
- **Defaults**: New threads inherit your last model and mode unless the project sets its own model default.

### Start without a project

Threads don't require a project. Pick **No project** (or press `mod+alt+n` on web/desktop) to start a scratch thread in `~/.t3/scratch/<date>-<slug>-<id>`.

- Deleting a scratch thread leaves its folder on disk.
- Git branch, worktree, and diff controls are hidden (and scratch threads are unavailable if your T3 data directory itself is inside a Git repo).
- Choose **Turn into project** from the thread menu to make the folder a project in place. To start a repository, choose **Initialize Git** in [Git actions](./source-control.md#show-git-actions).

### Start in the background and multi-model runs

- **Background start** (web/desktop): Press `Cmd+Enter` (macOS) or `Ctrl+Enter` (Windows/Linux) in a new thread to submit it and immediately open another draft with the same workspace mode and base branch.
- **Send and go to next** (web/desktop): Press the same shortcut in an existing idle thread to send and open the next thread in the list. After the last thread, it opens a new thread. If your send shortcut already requires `Cmd/Ctrl+Enter`, add `Shift`.
- **Same prompt, multiple models** (web/desktop, Git projects): `Shift`-click models in a new thread's model picker to select several. Sending starts a separate thread and worktree for each model.

## Move a thread on the same machine

Choose **Move to project…** from an idle thread's menu or the command palette. The thread keeps its conversation and link. The next message runs in the destination project folder. Files stay in the folder where you left them.

If a turn fails because its workspace folder is missing, T3 pauses sending and shows recovery options at the end of the conversation. If you restore the folder yourself, use **Check again** to re-enable sending.

- **Change project folder** opens the folder picker on the thread's machine. Threads that use the project folder pick up the new path. For a thread in a missing worktree, **Choose folder** changes that thread's workspace.
- **Continue without project** moves only this thread to an empty folder managed by T3 Code. Use **Move to project…** when you want to attach it to a project again.

## Sidebar layout and organization

- **Resize or hide** (web/desktop): Drag the sidebar's right edge past its minimum width to hide it; hover the left window edge and click or drag the handle to bring it back.
- **Drop files onto a thread** (web/desktop): Drag files from your computer onto any thread row to open it and attach them to its composer.
- **Pin and reorder**: Pin a thread from its menu or drag threads between **Pinned**, **Active**, and **Settled** (or drag out of **Snoozed** to wake). On mobile, use **Arrange threads** or **Move up / Move down** in the thread menu. Custom order syncs across devices (requires an up-to-date server).
- **Undo** (web/desktop): Unpinning, settling, snoozing, archiving, or discarding a draft shows a 5-second **Undo** toast (`mod+z`).
- **Titles**: Choose **Regenerate title** from a thread's menu, or customize title style in **Settings → Threads → Text generation → Thread title instructions** (global or per-project).

### Working section (beta)

Enabled by default (**Settings → General → Working section**, per device). Unpinned threads that are actively running—or waiting on subagents, watched PRs, or monitors—collapse into a **Working** section below Active, and return to the top of Active when they finish, fail, or need input. Threads in a group (beta) stay with their group in Active or Pinned.

On web and desktop, drag a thread in **Active** to change its position. When a thread returns from **Working**, it goes to the top of **Active**. The other threads keep their order.

### Thread groups (beta)

Enable **Settings → Labs → Thread groups** for each machine. The setting belongs to the machine, so web, desktop, and mobile all follow it. A group keeps threads with a shared goal together in the sidebar. Its threads can be in different projects and on different machines.

**Add to group** and **Move to group** hide a group once all its threads are settled. Reopen a thread to list the group again. Typing a listed group's name joins it. Typing a settled group's name creates a separate group.

- **Add threads** (web/desktop): Open a thread's sidebar menu and choose **Add to group…**. When the menu has more organize actions, it is under **Organize**. In the dialog, pick a group, or type a name and click **Create group**. **Remove from group** takes a thread out.
- **Add threads** (mobile): Long press a thread and open **More** (iOS) or **More → Organize** (Android). **Add to group** lists the groups to join and **New group…**, which asks for a name. When there is no group to join, **Add to group…** asks for a name right away. For a thread already in a group, **More → Group** (iOS) lists the other groups, **New group…**, and **Remove from group**; on Android, **Move to group** and **Remove from group** show.
- **Add several threads** (web/desktop): Select the threads and right-click one of them. Choose **Add to group**, then pick a group or **New group…**. When there is no group to join, **Add to group…** opens the same dialog. In both menus, **Add** becomes **Move** when the thread, or any selected thread, is already in a group.
- **Start a thread in a group**: Choose **New thread in group** in the group's **⋯** menu. It opens a draft that joins the group when you send it. When the group's threads are in more than one project or on more than one machine, pick where the thread starts. The draft is separate from the project's normal new-thread draft.
- **Drag** (web/desktop): In **Pinned** and **Active**, drop a thread on a group's heading or between its threads to add it. Drag a thread out of the group to remove it. Drag the heading to move the whole group. In **Active**, groups list above ungrouped threads.
- **Threads an agent starts**: When a thread starts another thread, the new thread joins its group. If the first thread has no group, both join a new group named after it. This also applies to a thread started on a linked machine when both machines have the setting on. A fork joins the group of the thread you forked, and a thread with no group joins a new group with its first fork. Subagents, side chats, delegated tasks, and workflow steps do not join groups, and a thread one of them starts gets no new group. A thread you take out of a group stays out. If you take the first thread out, the next thread it starts joins a new group with it.
- **Ask an agent**: Agents can read each thread's group and add or remove threads, on this machine and on linked machines. Ask one to organize your threads, or schedule a task that keeps them organized. Agents can also choose an icon for a group.
- **What each row shows**: On web and desktop, grouped rows follow your sidebar row settings and show the provider icon without the model name. On mobile, rows show only the details that differ between the group's threads.
- **Collapse a group**: Click or tap its heading. Groups in **Snoozed** and **Settled** start collapsed. On web and desktop, a collapsed group shows its most urgent thread status in place of the count. Mobile shows a status dot. Working and waiting threads take priority over unread results. The thread you have open stays visible. Each device remembers which groups you opened or closed.
- **Act on the group**: Right-click the group's heading or open its **⋯** menu (web/desktop), or long press the heading or tap its **⋯** (mobile). It ungroups the group's threads, or opens **Edit group** to change its name and icon. Pin, settle, reopen, snooze, and wake act on the threads under that heading. **Unpin group** in **Pinned** unpins every pinned thread in the group, also threads in other projects and snoozed threads. Snoozed threads stay snoozed. A group with threads in more than one section has a heading in each. Each thread still has its own menu and hover controls. **Settled** lists a large group one page at a time: a count such as **10+** means more of the group's settled threads are below **Show more**.
- **Order**: A group stays in place while its threads run, ask for input, or finish, also with the **Working** section on. The first thread in the group lists first, and new threads join below the others. Snoozed and settled threads stay in their sections.
- **Snoozed groups**: A thread you add to a group whose open threads on that machine are all snoozed is snoozed with them, until the latest wake time set when it joins. Settled and archived threads do not count, and a thread that waits on you stays awake.

While the setting is off for a machine, its threads list as normal threads on every device, and its agents cannot see or change groups. The threads keep their groups, which show again when you turn the setting on. A group with threads on several machines shows only the threads from machines that have it on.

Mobile cannot drag threads or add several selected threads to a group; use web or desktop for those. Threads on a machine with an older server cannot join a group until you update it. Rename and ungroup do not reach archived threads, or older settled threads this device has not loaded.

### Bots (beta)

Enable **Settings → Labs → Bots** for each machine. A bot is a long-lived agent with one job: one ongoing thread, a pet avatar, a memory of short notes, and a folder for the files it makes. Bots show in the **Bots** section of the sidebar on web and desktop, with a count of new messages since you last opened them.

- **Make one**: Click **+** in the Bots section. **Create with chat** starts a thread that asks a few questions and then makes the bot on that machine. **Create manually** asks what it does, with examples to start from, and gives it a pet and a name you can change. How it talks, what it must not do, its machine, and its model are under **More**.
- **Routines**: A bot can act on its own on a schedule or a webhook. Ask it in its chat, or click **Add a routine** in its details card, which continues its thread. Its replies show in the thread; the routine's prompt does not. When a run has nothing worth saying, the bot can stay quiet, and that run adds no message and no count.
- **Details card**: In a bot's thread, the thread details button shows what the bot is doing now, its cards waiting for your OK and sessions waiting on you, its newest sessions, and its routines with their next run. **Activity**, **Files**, **Memory** (add, edit, delete notes), **Skills**, and **Show all** sessions open as tabs in the right panel; **Secrets** opens in place. Right-click the card to choose what it shows, including whether those long lists open in the card instead. The settings button changes its name, pet, instructions, reasoning limit, a cheaper model for routines, and a daily limit on runs nobody watches.
- **Pets**: Pick a built-in pet, or click **Add your own pet** in the pet picker to draw one from a photo. **Teach a motion** (in a bot's settings or its header) draws a new motion for its pet, and the bot can play its pet's motions now and then. Drawing needs Codex with image generation turned on. A motion takes a few minutes; a new pet draws each of its ten motions in turn, so it can take half an hour or more. Pick which connected machine draws a new pet: the pet is kept there, for that machine's bots. A pet that a bot still uses cannot be deleted. A pet cheers when the bot's work goes well (a goal met, a pull request merged, checks turning green) and looks sad when it fails. Its mood follows its days: tired after a night of work, cheerful when you thank the bot, playful after a run of wins, bored after days with nothing to do.
- **Skills**: Ask a bot to build a skill for something it will do again and again, such as logging your meals or keeping notes. It writes the skill's instructions and scripts in its own folder and keeps the skill's data in a separate folder, so it can answer later questions from that data ("how many calories did I eat each day this week?"). Ask it to change a skill (how it works, what it records, or a wrong entry in its data) and it edits the skill in place. Ask it to install a skill from [skills.sh](https://skills.sh) and it does the same. Only that bot knows its skills. **Skills** in its details card lists them with how many times each was used; click one to read it, or delete it there (its saved data stays).
- **Reasoning**: A bot's chat runs at its model's default reasoning. When a request needs careful thought, the bot raises it: a new turn at the higher level carries on with your request, then the chat goes back to the default. For quick chat it can lower it, which lasts until it changes it again. **How hard it thinks** in its settings caps how high it may go, up to **Extra High**; the model's own default always stays available.
- **Long chats**: When you come back to a long chat after eight hours or more, the bot starts from its notes and the latest messages instead of reading all of it again. The chat keeps every message, and the bot looks up older ones when it needs them. To have it read everything each time, turn on **Keeps the whole chat in mind** in its settings.
- **Working together**: A bot can ask another bot to do something. The other bot does it in its own thread, and its answer comes back to the bot that asked. When it hands part of the job to subagents or a session, its answer waits for their results, for up to two hours. Bots can send files from their folder, or files you sent them, to each other and to the sessions they start on this machine; a bot keeps a file you sent by copying it into its artifacts folder. A bot can also ask a bot on another machine linked to this one (**Settings → Labs → Linked environments**, linked with full access); that machine's own settings decide whether its bot runs, and the bot's activity names the machine. So bots never message each other without end, a bot cannot reply to an answer, a chain of bots asking bots stops at three, two bots can ask each other at most six times an hour, and each message counts toward the daily limit on runs nobody watches. A message these limits stop shows as skipped in the bot's activity.
- **Subagents**: A bot can hand parts of a job to subagents, including ones on another model. They show in its chat like in any thread and in its full **Sessions** list (**Show all** in its details card), where you can open or stop them.
- **Sessions**: Ask a bot to start a session in one of your projects (with a model, a machine, and a new worktree or the current checkout). It is a normal thread in that project. The bot is told when the session finishes, fails, or needs you, and the **Sessions** list in its details card shows what it started; **Show all** lists every one, with a stop button for one that is running. A session a bot started shows the bot's avatar in the sidebar and **Started by** with its name in the thread header. The bot can bring a session's files into its artifacts folder and watch a pull request the session opens. Approvals and questions in a session stay yours: the bot tells you when one is waiting. Every session a bot starts, messages or stops is in its activity log. A bot can start a session on another machine only when that machine is linked to this one (**Settings → Labs → Linked environments**); the bot is not told when such a session finishes, and it does not show in the list.
- **Patterns**: A bot you ask to watch every session on its machine also points out patterns across them: the same test or check failing in three or more sessions in a day, a pull request whose checks pass but that has sat unmerged for two days, and three or more sessions opened the same day about what looks like the same problem. It tells you once and offers to help, such as starting a session to fix it, and does not act on its own. Sessions on other machines are not included.
- **Secrets**: The **Secrets** row of a bot's details card holds values such as API keys under names like `GITHUB_TOKEN`. You can add, replace, and delete them, but never read one back. The bot's commands get them as environment variables, and when it needs one it lacks, it asks with a private card and keeps your answer. Deleting a bot deletes its secrets.
- **Asking for your OK**: Before a risky step you did not ask for, such as merging, deploying, or sending a message, a bot can put a card in its chat with **Do it** and **Not now**. **Do it** has the bot carry it out. **Not now** keeps it from asking for the same thing again that day. When you keep asking a bot for the same thing, it can offer to make it a routine with the same card, and **Do it** adds the routine. Each card can be answered once and then shows your answer; **Undo** takes back a **Not now**. While a card waits, the bot's pet shows it needs you, and a card from a run you did not start notifies you.
- **Full access**: A bot's thread starts in **Full access**, so its routines never stop to wait for an approval. Pause a bot to stop its routines and webhooks until you resume it.
- **Files**: A bot's folder is `bots/<bot id>` in the T3 Code home on its machine. Deleting a bot archives its thread and removes its routines; you choose whether its files go too.
- **Notifications**: When a bot replies on its own, web and desktop notify you with its name and the start of its message, following your notification settings. A run where it stays quiet never notifies, and one that fails says why. **Mute** in a bot's header or settings silences them, and **Quiet hours** in its settings does so between two times each day; a question or approval it needs still notifies. While T3 Code is in front, that notice stays until you answer it, with its buttons on it.

#### Bots on your phone

In the mobile app, your bots sit in a strip at the top of the thread list, and their threads leave the list. **New** at the end of the strip makes one. Tap a pet to open its chat, or long-press it for a quick look with **Pause**, **Mute**, and **Open**. Tap the pet in a bot's chat for its profile: its memory, files, activity, sessions and subagents, routines, secrets, and settings. A thread a bot started shows the bot's pet before its title.

To reply to a message in a bot's chat, yours or the bot's, swipe it right or long-press it and choose **Reply**. Tap the quote above a reply to jump back to the message it answers.

Phone notifications for a bot use its name and the start of its message. A run it made on its own notifies when it replies or fails. Muting a bot silences these too, and a bot that needs you notifies as any thread does.

On Android:

- **Notifications** arrive on their own **Bots** channel as a conversation with the bot's pet, so you can give them their own sound in the system settings.
- **Reply** on a notification answers the bot without opening the app. If its machine cannot be reached, the notification says **Not sent yet** and the reply goes out the next time T3 Code connects. If the reply is refused, the notification says **Couldn't send** and your text waits in the bot's chat.
- **Buttons** on a notification answer what a bot asks: **Do it** and **Not now** for a card, **Approve** and **Deny** for a command a session waits on, and the choices of a question. Approve and Deny show only next to the whole command. A failed run has **Run again**. A locked phone asks you to unlock it first.
- **Share** text, links, images, or files to T3 Code and your bots are listed above your projects. Pick one to open its chat with what you shared ready to send.
- **The Bots widget** on your home screen shows your bots and their new messages as of the last time T3 Code was open. Tap a pet to open its chat.

### Group threads by project (beta)

Enable **Settings → Labs → Boring sidebar (group by project)** on web, desktop, or mobile (per device) to group active threads into collapsible project folders. Pinned threads stay above; Snoozed and Settled stay below. In this mode, the Working section and active thread reordering are disabled (dragging a thread onto the composer on web/desktop still works). On web and desktop, drop a thread on another project's folder to open **Move to project…** with that project first.

On web and desktop, set **Settings → General → Project order** to **Manual**, then drag a project heading onto another heading to move the folder and its threads. Pinned projects stay above unpinned projects.

## Settle, snooze, and archive

| Action      | When to use          | Effect                                                                                                                                         |
| ----------- | -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| **Settle**  | Task is done for now | Moves to **Settled**; stays searchable; any new message reactivates it. Closes idle terminals (and stops actions with `stopOnSettle: true`).   |
| **Snooze**  | Defer until later    | Hides until wake time (thread keeps working in the background). Wakes early on approvals, questions, errors, or new messages.                  |
| **Archive** | Out of the way       | Leaves sidebar and search; lives in **Settings → Archive**. Refuses new messages (including from agents and scheduled tasks) until unarchived. |

> Tip: If a scheduled task targets a thread, settle it instead of archiving—archiving causes scheduled runs to fail.

### Settlement rules and hooks

- **Automatic settlement** runs even while your apps are closed. By default, the server settles a thread after 7 days of inactivity or when [its PR](#link-a-pull-request) merges or closes. Active work, pending questions or approvals, and background work the agent is waiting for block automatic settlement. Configure rules in **Settings → Threads** (per environment or **All environments**), including **Keep threads with a PR**. When an agent merges a PR or is woken by its merge or close, it can keep the thread open if work or a question for you is left.
- **Per-thread override**: Click the thread's title above the chat → **Auto-settle behavior → Never** to exempt a single thread.
- **Drag-to-settle** (web/desktop): Press and drag down/up from a thread's **Settle**, **Un-settle**, or **Wake** button to act on a contiguous range (`Esc` cancels).
- **Offline settle/snooze**: Queues locally (**Pending** / **Waiting to sync**) and syncs on reconnect; remote changes take precedence if the thread changed in the meantime.
- **Worktree cleanup on settle**: Enable **Run in the thread's worktree when the thread settles** on a project action (or `"runOnSettle": true` in `t3.json`), e.g. `cargo clean`, to reclaim disk space automatically in worktree threads.

![Dragging down from one thread's Settle button selects the threads below it; releasing settles all of them and the Settled count goes up](./images/drag-to-settle.webp)

### Snooze options

Customize presets in **Settings → Threads → Snooze options** (durations like `3 hours` or times like `9:00 PM tomorrow`), or pick **Snooze → Custom…** for an exact date/time or duration. **Snooze → Indefinitely** keeps a thread snoozed until you wake it (it still wakes early on approvals, questions, errors, or new messages). Choose **Wake thread** to bring a thread back early.

## Link a pull request

The server automatically links open PRs matching an unsettled thread's branch. On web/desktop, right-click any PR link in a thread and choose **Link to thread** or **Unlink from thread** to override it.

Merging or closing a PR can settle the thread if you opened it there, checked it out there, or linked it yourself. This also applies to other PRs in the same stack. While any linked PR is open, merging or closing another PR cannot settle the thread.

An agent can also designate a PR for review when it launches a dedicated thread. That PR can settle the review thread even in a separate worktree. A fork keeps the PR link but loses the review designation. Asking for a review in an existing thread or having the agent link a PR for context doesn’t give it that designation.

## Find and reference work

- **Command palette** (`Cmd/Ctrl+K`): Searches threads across connected environments by title, branch, PR, project, and message contents (use `"exact phrase"` for exact matches). On mobile, use the thread list search (or `Cmd+K` on iPad with a keyboard).
- **Copy reference**: Copies the linked PR URL if one exists, otherwise a thread link that pastes into any composer as a thread chip. Use **Copy link** in the thread menu (or **Copy thread** on mobile) to force a thread link, or **Copy other → Thread ID** for scripts and the `t3` CLI.

## Usage limits, subagents, and thread details

- **Usage limits**: When a provider hits a rate/usage limit (**Limited**), press **Resume** in an empty composer after reset (or send a message). If the provider reports a reset time, choose **Resume at reset** or **Snooze until reset**—or enable defaults in **Settings → Threads** (**Resume after usage limits** / **Snooze until limits reset**). If the provider refuses a scheduled resume without giving a new reset time, T3 Code retries after 2, 5, and 15 minutes. Choose **Cancel auto-resume** or stop the thread to cancel the next retry.
- **Subagents**: Follow delegated work in the conversation or tap the agent count beside the collapsed work duration on mobile. On web and desktop, you can also use **Lineage** or the right panel's **Subagents** tab. With proactive panels enabled, the tab opens automatically when a new subagent starts. After you dismiss it, it stays closed until another subagent starts or you reopen it. Stopping a parent thread also stops its delegated subagents. Subagents started internally by the provider are read-only. Message the parent thread instead.
- **Running dev servers** (web/desktop): The thread details card lists local servers started by the thread's terminals or Claude agent with their ports. Click one to open it in the browser panel, or **Stop** to end it (macOS/Linux only).
- **Customize thread details**: Right-click the thread details card or open **Settings → Appearance → Thread details** to show or hide rows. [Git actions](./source-control.md#show-git-actions) is hidden by default on web and desktop.

## Open a thread beside the one you are in

On web and desktop, subagents, side chats, and [threads on linked machines](./remote-access.md#read-a-linked-machines-threads) open as a tab in the right panel by default so your main thread stays visible.

![The right panel, highlighted, open beside a thread. Its + button opens a new tab: Browser, Terminal, Files, Diff, Pull request, Linked items, Device, or Side chat](./images/right-panel.webp)

- Hold `Cmd`/`Ctrl` while clicking (or middle-click) to open in the main view instead.
- Change the default in **Settings → Chat → Open subagents and side chats in**.
- From a right-panel tab, choose **Open in main view** to promote it.
- On mobile, they open in the inspector where available, or full screen otherwise.

## Pop a thread out into its own window (beta)

In the desktop app, enable **Settings → Labs → Thread pop-out windows**. Then choose **Pop out into window** from the thread's title menu, its right-click menu in the sidebar, or the command palette. You can also bind a key to `thread.popout`. The thread opens in its own window, so you can keep it on another screen while you work in the main window.

- A pop-out shows one thread with its thread details, terminal, and right panel. Files, diffs, pull requests, and commands you open or run there stay in that window. It has no thread list.
- To bring a thread back, choose **Return to main window** from the pop-out's title menu, or **Bring back here** in the main window. Closing the pop-out also returns the thread, and leaves the main window where it is. A running turn and open terminals continue.
- When you follow a link to another thread from a pop-out, its own window comes forward if it has one. Otherwise, the thread opens in the main window. A quote takes you to the quoted text in the window that shows it.
- New threads, Settings, and the command palette open in the main window. The pop-out stays open.
- A browser tab that the desktop app hosts stays in the main window. Its tab in the pop-out offers **Return to main window to view browser**. Side chats and other threads opened as right-panel tabs show again when the thread returns.
- Pop-outs close with the main window.

## Side chats

Ask a quick side question about a thread without polluting its history. A side chat starts with the parent thread's context, folder, model, and permissions while the parent keeps working.

- **Start** (web/desktop): Send `/side <question>` or `/btw <question>`, or choose **Side chat** from the right panel's **+** menu.
- **Ask about a passage** (web/desktop): Select text in an assistant message or an HTML preview in the chat and click **Ask in side chat**. A new side chat opens with the selection quoted in its composer. Nothing is sent until you send it, and the parent thread's draft stays as it is. The action shows once the thread's worktree is set up, and needs a server that supports side chats.
- Side chats stay in their original project. To continue in another project, choose **Fork from this response** under a reply, then move the new thread. On web and desktop, **Context from** links back to the thread that supplied the side chat's context.
- **Find later**: Listed under **Side chats** in thread details (web/desktop) or above the composer (mobile); hidden from the main sidebar.
- **Bring results back**: Click **Add to chat** in the side chat, or `@`-mention its title in the parent composer (not readable by external OpenCode servers).
- **Lifecycle**: Closing an unused side chat deletes it. Deleting or archiving the parent thread deletes or archives its side chats.
