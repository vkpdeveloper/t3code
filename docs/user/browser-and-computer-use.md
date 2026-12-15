# Browser Use and Computer Use

Any agent in T3 Code can work in your own signed-in browser (**Browser Use**) or in the apps on your Mac (**Computer Use**). Both work the same way with every provider and model.

## Turn them on

Both are off until you turn them on in **Settings → Browser**. Turning one on opens its setup, which lists what it needs and shows when it is ready. Open it again later with **Set up**.

Then type `@` in the composer and pick **Browser Use** or **Computer Use**, or just say what you want ("check my Gmail", "export this from Figma"). Agents pick:

- **Browser Use** when you mention it, ask for your browser or accounts, or a site needs your sign-in.
- **Computer Use** when you mention it or the task needs an app outside the browser.
- The built-in [T3 browser](./browser.md) for everything else, such as your dev server.

When you name one, the agent uses only that one. If it is off, the agent tells you which switch in **Settings → Browser** to turn on instead of trying something else.

## Browser Use

Browser Use lets agents work in the Chrome, Edge, Brave, Vivaldi, or Chromium you already have open, so sites see you signed in. It works on macOS, Windows, and Linux, with nothing to install and no copy of your profile. It does not need **Agent browser access**, which is only for the built-in T3 browser.

The agent opens its own tabs in the background of your browser, in a tab group for its thread that it names after the task, such as **College search**. Each thread gets its own group, so you can collapse a group or drag it to another window, and the agent keeps working in it. Your tab stays in front and keeps focus, and the agent never reads or changes the tabs you opened. A link the agent clicks opens in the same tab. A page that opens a new tab by itself, such as some sign-in popups, comes to the front as it always does in your browser, until the agent closes it.

For the groups, T3 Code loads a small helper named **T3 Code Browser Use** into your browser over the same connection. It only groups the agent's tabs, and your browser removes it when it restarts. A browser without tab groups still works, with the tabs left ungrouped.

Setup checks each step and updates as you go:

1. **Open your browser** on the machine that runs T3 Code. On a remote server, Browser Use uses a browser open there.
2. **Turn on remote debugging**: open `chrome://inspect/#remote-debugging` (`edge://`, `brave://` or `vivaldi://` in those browsers) and turn on **Allow remote debugging for this browser instance**. **Turn on** opens that page in your browser for you. The setting stays on until you turn it off.
3. **Click Allow** when your browser asks to allow remote debugging. It asks each time an agent starts working in it after a break.
4. **Check it works**: T3 Code opens a tab in the background, reads it, and closes it.

While an agent works, your browser shows that it is being controlled by automated software. T3 Code lets go of the browser a couple of minutes after the agent's last step, and the notice goes away. If you have more than one of these browsers, setup lets you pick one; **Automatic** uses the first one with remote debugging on.

## Computer Use

Computer Use lets agents see an app's window (its controls and a screenshot) and click, type, scroll, and drag in it. It works when T3 Code runs on a Mac, including with apps such as Slack, VS Code, Notion, and Discord. When it can, the agent presses buttons, fills fields, types, uses keyboard shortcuts, and scrolls in the background, without moving your mouse or bringing the window to the front. Dragging, hovering, and clicks on a screenshot position use the real mouse. Before using the real mouse, the agent waits for you to pause, and leaves it alone while you keep working.

Setup asks for two Mac permissions and updates as you grant them:

- **Accessibility**: click, type, and read controls in apps.
- **Screen Recording**: see app windows.

In the desktop app, **Allow** opens the right pane of System Settings with T3 Code ready to switch on. For a Mac you reach from another device, **Allow** opens System Settings on that Mac. If you started the T3 Code server from Terminal or another app, macOS gives these permissions to that app, or to the server's own program (such as `t3` or `node`) when it runs as a background service; setup names the one to turn on. If macOS asks, quit and reopen T3 Code after allowing Screen Recording.

While an agent uses an app, the desktop app shows it in the macOS menu bar, such as **Agent using Figma**, even with its window closed. Its menu has **Stop**, which stops that thread's turn, and **Open thread**. The item goes away about 15 seconds after the agent's last step in the app, or when its turn ends. A server that runs without the desktop app shows no menu-bar item; stop the agent from its thread instead.

The first time an agent in a thread wants an app, T3 Code asks you, such as "Let the agent see and use Figma?", even in full access. Your answer counts for that app in that thread until T3 Code restarts. If you decline, the agent asks you what to do instead. An agent whose provider cannot show the question cannot use Computer Use; Claude and Codex threads show it.

Computer Use never works in password managers and secret stores (Keychain Access, Passwords, 1Password, Bitwarden, Dashlane, LastPass, KeePassXC, and Enpass) or in T3 Code itself.

## Providers' own browser and computer tools

T3 Code turns off Codex's built-in Computer Use and Browser Use in its threads, and no longer turns on Claude in Chrome for you, so every agent uses the same tools. Claude in Chrome still works if you turn it on yourself with `--chrome` in the instance's **Launch arguments**.
