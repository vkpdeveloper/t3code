# Browser Use and Computer Use

Any agent in T3 Code can work in your own signed-in browser (**Browser Use**) or in the apps on your Mac (**Computer Use**). Both work the same way with every provider and model.

## Turn them on

Both are off until you turn them on in **Settings → Browser**. Turning one on opens its setup, which lists what it needs and shows when it is ready. Open it again later with **Set up**.

Then type `@` in the composer and pick **Browser Use** or **Computer Use**, or just say what you want ("check my Gmail", "export this from Figma"). Agents pick:

- **Browser Use** when you mention it, ask for your browser or accounts, or a site needs your sign-in.
- **Computer Use** when you mention it or the task needs an app outside the browser.
- The built-in [T3 browser](./browser.md) for everything else, such as your dev server.

## Browser Use

Browser Use runs your installed Chrome, Edge, Brave, Chromium, Vivaldi, or Helium with your profile, so sites see you signed in. It works on macOS, Windows, and Linux. It never opens a window or touches the browser you are using: the agent works in a background copy of the profile, which T3 Code refreshes from your real profile each time Browser Use starts. Saved passwords, card details, history, extensions, and your open tabs are not copied.

- Setup picks the profile (by default, the one you used last) and starts the browser once to check how many sites' sign-ins came through.
- Watch the agent in the thread's browser panel, which shows a **Browser Use** badge. Click **Take control** to step in.
- Browser Use runs on the machine that runs T3 Code. On a remote server, it uses a browser installed there.
- Linux: run T3 Code in your desktop session, so the browser can unlock your saved sign-ins from the system keyring. If setup says no sign-ins came through, this is the usual cause.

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
