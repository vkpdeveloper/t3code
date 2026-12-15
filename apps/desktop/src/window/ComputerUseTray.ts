import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Electron from "electron";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Stream from "effect/Stream";
import { msg } from "gt-i18n";

import { m, onLocaleChange } from "../i18n/messages.ts";
import * as DesktopBrowserHost from "../preview/DesktopBrowserHost.ts";
import * as DesktopWindow from "./DesktopWindow.ts";

const MENU_TITLE_MAX = 60;

const clip = (text: string) =>
  text.length > MENU_TITLE_MAX ? `${text.slice(0, MENU_TITLE_MAX - 1)}…` : text;

/**
 * A macOS menu-bar item while this app's own server uses Computer Use, so the person sees an
 * agent driving their Mac and can stop it, with or without a window open. Gone when it ends.
 */
const install = Effect.gen(function* () {
  if ((yield* HostProcess.Platform) !== "darwin") return;
  const host = yield* DesktopBrowserHost.DesktopBrowserHost;
  const desktopWindow = yield* DesktopWindow.DesktopWindow;
  const runFork = Effect.runForkWith(yield* Effect.context<never>());
  let entries: ReadonlyArray<DesktopBrowserHost.ComputerUseEntry> = [];
  let tray: Electron.Tray | null = null;
  let closed = false;

  const render = () => {
    if (closed || entries.length === 0) {
      tray?.destroy();
      tray = null;
      return;
    }
    tray ??= new Electron.Tray(Electron.nativeImage.createEmpty());
    const apps = [...new Set(entries.map((entry) => entry.app))].join(", ");
    tray.setTitle(
      entries.length === 1 ? m(msg`Agent using ${{ apps }}`) : m(msg`Agents using ${{ apps }}`),
    );
    tray.setToolTip(m(msg`An agent is using ${{ apps }}`));
    tray.setContextMenu(
      Electron.Menu.buildFromTemplate(
        entries.flatMap((entry, index): Electron.MenuItemConstructorOptions[] => [
          ...(index === 0 ? [] : [{ type: "separator" as const }]),
          { label: clip(entry.threadTitle) || m(msg("Untitled thread")), enabled: false },
          {
            label: m(msg({ context: "button, stops an agent's turn" })`Stop`),
            click: () => host.stopComputerUse(entry.threadId),
          },
          {
            label: m(msg("Open thread")),
            click: () =>
              runFork(
                desktopWindow
                  .openThread({ environmentId: entry.environmentId, threadId: entry.threadId })
                  .pipe(Effect.ignore),
              ),
          },
        ]),
      ),
    );
  };

  onLocaleChange(render);
  yield* Effect.addFinalizer(() =>
    Effect.sync(() => {
      closed = true;
      render();
    }),
  );
  yield* host.computerUse.pipe(
    Stream.runForEach((next) =>
      Effect.sync(() => {
        entries = next;
        render();
      }),
    ),
    Effect.forkScoped,
  );
});

// Built with the app, before the backend starts, so no report from it is missed.
export const layer = Layer.effectDiscard(install);
