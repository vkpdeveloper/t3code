# Browser Use and Computer Use

Any agent in T3 Code can work in your own signed-in browser (**Browser Use**) or in the apps on your computer (**Computer Use**). Both work the same way with every provider and model.

## Ask for it

Type `@` in the composer and pick **Browser Use** or **Computer Use**, or just say what you want ("check my Gmail", "export this from Figma"). Agents pick:

- **Browser Use** when you mention it, ask for your browser or accounts, or a site needs your sign-in.
- **Computer Use** when you mention it or the task needs an app outside the browser.
- The built-in [T3 browser](./browser.md) for everything else, such as your dev server.

## Browser Use

Browser Use runs your installed Chrome, Edge, Brave, Chromium, Vivaldi, or Helium with your profile, so sites see you signed in. It never opens a window or touches the browser you are using: the agent works in a background copy of the profile, which T3 Code refreshes from your real profile each time Browser Use starts. Saved passwords, card details, history, extensions, and your open tabs are not copied.

- Watch the agent in the thread's browser panel, which shows a **Browser Use** badge. Click **Take control** to step in.
- Choose the profile in **Settings → Browser → Browser Use profile**. By default it is the profile you used last.
- Browser Use runs on the machine that runs T3 Code. On a remote server, it uses a browser installed there.
- Linux: run T3 Code in your desktop session, so the browser can unlock your saved sign-ins from the system keyring.

## Computer Use

Computer Use lets agents see an app's window (its controls and a screenshot) and click, type, scroll, and drag in it. When it can, the agent presses buttons and fills fields through the system's accessibility features, without moving your mouse or bringing the window to the front. Typing without a target, keyboard shortcuts, dragging, and clicks on a screenshot position do use the real mouse and keyboard.

- Turn it off in **Settings → Browser → Computer Use**. Changes apply when the agent session next starts.
- **macOS**: allow T3 Code in **System Settings → Privacy & Security → Accessibility** and **Screen & System Audio Recording**, then reopen T3 Code.
- **Linux**: needs a desktop session with accessibility on. Mouse and keyboard input needs X11. On Wayland, agents can only press buttons and fill fields.
- **Windows**: works in your signed-in session.

## Providers' own browser and computer tools

T3 Code turns off Codex's built-in Computer Use and Browser Use in its threads, and no longer turns on Claude in Chrome for you, so every agent uses the same tools. Claude in Chrome still works if you turn it on yourself with `--chrome` in the instance's **Launch arguments**.
