import { mFallback, msg, type M } from "gt-i18n";

import type { BotNotification } from "./botNotifications.ts";

/** A notification's text in the app's language; null when what the bot said is the text. */
export function botNotificationText(
  notification: BotNotification,
  resolve: M = mFallback,
): string | null {
  switch (notification.kind) {
    case "spoke":
      return null;
    case "needs_you": {
      const title = notification.title;
      return notification.request === "approval"
        ? resolve(msg`Needs you: "${{ title }}" is waiting for approval`)
        : notification.request === "question"
          ? resolve(msg`Needs you: "${{ title }}" has a question`)
          : resolve(msg`Needs you: "${{ title }}" is waiting for you`);
    }
    case "goal_met": {
      const title = notification.title;
      return resolve(msg`Goal met in "${{ title }}"`);
    }
    case "stopped": {
      if (notification.reason === "daily_limit")
        return resolve(msg("Stopped: daily limit reached"));
      if (notification.reason === "failed") return resolve(msg("Stopped: the run failed"));
      const title = notification.title ?? "";
      return resolve(msg`Stopped: follow-up limit reached on "${{ title }}"`);
    }
  }
}

/** The bot's own thread waits on the user: a request in its own chat. */
export function botWaitingText(request: "approval" | "question", resolve: M = mFallback): string {
  return request === "approval"
    ? resolve(msg("Needs you: waiting for approval"))
    : resolve(msg("Needs you: has a question"));
}
