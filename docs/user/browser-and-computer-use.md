# Browser Use and Computer Use

Any agent in T3 Code can work in your own signed-in browser (**Browser Use**) or in the apps on your Mac (**Computer Use**). Both work the same way with every provider and model, except that Pi and Muse Code don't support Computer Use yet.

## Turn them on

Both are off until you turn them on in **Settings → Browser**. Turning one on opens its setup, which lists what it needs and shows when it is ready. Open it again later with **Set up**.

Then type `@` in the composer and pick **Browser Use** or **Computer Use**, or just say what you want ("check my Gmail", "export this from Figma"). Agents pick:

- **Browser Use** when you mention it, ask for your browser or accounts, or a site needs your sign-in.
- **Computer Use** when you mention it or the task needs an app outside the browser.
- The built-in [T3 browser](./browser.md) for everything else, such as your dev server.

When you name one, the agent uses only that one. If it is off, the agent tells you which switch in **Settings → Browser** to turn on instead of trying something else.

## Browser Use

Browser Use lets agents work in the Chrome, Edge, Brave, Vivaldi, Ardia, or Chromium you already have open, so sites see you signed in. It works on macOS, Windows, and Linux through the T3 Code extension, with no copy of your profile. It does not need **Agent browser access**, which is only for the built-in T3 browser.

The agent opens its own tabs in the background of your browser, in a tab group for its thread that it names after the task, such as **College search**. Each thread gets its own group, so you can collapse a group or drag it to another window, and the agent keeps working in it. Your tab stays in front and keeps focus, and the agent never reads or changes the tabs you opened. A link the agent clicks opens in the same tab. A page that opens a new tab by itself, such as some sign-in popups, comes to the front as it always does in your browser, until the agent closes it. A browser without tab groups still works, with the tabs left ungrouped.

Setup checks each step and updates as you go:

1. **Open your browser** on the machine that runs T3 Code. On a remote server, Browser Use uses a browser open there.
2. **Install the T3 Code extension**: open `chrome://extensions` (`edge://`, `brave://`, `vivaldi://` or `ardia://` in those browsers), turn on **Developer mode**, click **Load unpacked**, and choose the folder setup shows. **Copy** copies the folder's path and **Open** opens the extensions page in your browser. You do this once: the extension updates itself when T3 Code updates. Keep **Developer mode** on, since your browser turns off extensions you loaded yourself when it is off.
3. **Check it works**: T3 Code opens a tab in the background, reads it, and closes it.

Browser Use never asks you to allow anything. While an agent works, your browser shows that **T3 Code** started debugging it. T3 Code lets go of the agent's tabs a couple of minutes after its last step, and the bar goes away. Clicking **Cancel** on the bar stops Browser Use: the agent asks you before it continues. If you have more than one of these browsers, setup lets you pick one; **Automatic** uses the first one with the extension connected. To remove Browser Use, turn it off in **Settings → Browser** and remove the extension from your browser.

## Computer Use

Computer Use lets agents see and use the apps on your Mac, such as Slack, Notion, Figma, or WhatsApp. It runs on [Cua Driver](https://github.com/trycua/cua/tree/main/libs/cua-driver), a free, open source app from Cua that needs no Cua account. Agents work in the background: they don't move your mouse or bring windows to the front, and they reach windows on other Spaces too. Cua Driver shows its own pointer where the agent is working.

Setup checks each step and updates as you go:

1. **Install Cua Driver**: **Install** runs Cua's installer on the Mac that runs T3 Code. It needs no administrator password, puts **Cua Driver** in Applications, and leaves the settings of Claude Code, Codex, and Cursor alone. To install it yourself, **Copy** the command and run it in Terminal on that Mac.
2. **Allow Accessibility and Screen Recording**: **Allow** opens Cua Driver's guide, which walks you through both switches in System Settings. macOS gives these permissions to Cua Driver, not to T3 Code or Terminal.
3. **Check it works**: Cua Driver reads the screen and types in a test TextEdit window in the background, then closes it without saving.

Agents can use any app, with no question per app; your thread's [permission mode](./permission-modes.md) still applies to each step. To stop an agent, stop its turn in the thread. T3 Code turns off Cua Driver's telemetry when it installs or uses it.

Computer Use works with every agent that gets your MCP servers from T3 Code (see [Tools](./tools.md)).

To ask for something out loud from anywhere on your Mac, use [Drift](./drift.md).

## Providers' own browser and computer tools

T3 Code turns off Codex's built-in Computer Use and Browser Use in its threads, and no longer turns on Claude in Chrome for you, so every agent uses the same tools. Claude in Chrome still works if you turn it on yourself with `--chrome` in the instance's **Launch arguments**.
