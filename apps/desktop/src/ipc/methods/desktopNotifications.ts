import { type DesktopNotificationAction, DesktopNotificationSchema } from "@t3tools/contracts/ipc";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Electron from "electron";
import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";

import * as DesktopIpc from "../DesktopIpc.ts";
import {
  CLOSE_DESKTOP_NOTIFICATION_CHANNEL,
  DESKTOP_NOTIFICATION_ACTION_CHANNEL,
  SHOW_DESKTOP_NOTIFICATION_CHANNEL,
} from "../channels.ts";

/**
 * Notifications the renderer cannot show itself: macOS inline Reply and an Open button. Each
 * action goes back only to the window that showed it, so two windows never both act on it.
 */
export const installDesktopNotifications = Effect.fn("desktop.ipc.installDesktopNotifications")(
  function* () {
    const ipc = yield* DesktopIpc.DesktopIpc;
    const platform = yield* HostProcess.Platform;
    // Held until closed: Electron drops the clicks of a notification it has collected.
    const shown = new Map<string, Electron.Notification>();
    const close = (id: string) => {
      shown.get(id)?.close();
      shown.delete(id);
    };

    yield* ipc.handle(
      DesktopIpc.makeIpcMethod({
        channel: SHOW_DESKTOP_NOTIFICATION_CHANNEL,
        payload: DesktopNotificationSchema,
        result: Schema.Void,
        handler: (input, event) =>
          Effect.sync(() => {
            const senderId = event?.sender.id;
            if (senderId === undefined || !Electron.Notification.isSupported()) return;
            close(input.id);
            const mac = platform === "darwin";
            const icon =
              input.icon === null ? null : Electron.nativeImage.createFromDataURL(input.icon);
            const notification = new Electron.Notification({
              title: input.title,
              body: input.body,
              silent: true,
              ...(icon === null || icon.isEmpty() ? {} : { icon }),
              ...(mac && input.replyLabel !== null
                ? { hasReply: true, replyPlaceholder: input.replyLabel }
                : {}),
              ...(mac ? { actions: [{ type: "button" as const, text: input.openLabel }] } : {}),
            });
            const act = (action: DesktopNotificationAction) => {
              if (shown.get(input.id) === notification) shown.delete(input.id);
              const sender = Electron.webContents.fromId(senderId);
              if (sender !== undefined && !sender.isDestroyed()) {
                sender.send(DESKTOP_NOTIFICATION_ACTION_CHANNEL, action);
              }
            };
            notification.on("click", () => act({ id: input.id, kind: "open" }));
            notification.on("action", () => act({ id: input.id, kind: "open" }));
            notification.on("reply", (details) =>
              act({ id: input.id, kind: "reply", text: details.reply }),
            );
            notification.on("close", () => {
              if (shown.get(input.id) === notification) shown.delete(input.id);
            });
            shown.set(input.id, notification);
            notification.show();
          }),
      }),
    );
    yield* ipc.handle(
      DesktopIpc.makeIpcMethod({
        channel: CLOSE_DESKTOP_NOTIFICATION_CHANNEL,
        payload: Schema.String,
        result: Schema.Void,
        handler: (id) => Effect.sync(() => close(id)),
      }),
    );
    yield* Effect.addFinalizer(() =>
      Effect.sync(() => {
        for (const id of shown.keys()) close(id);
      }),
    );
  },
);
