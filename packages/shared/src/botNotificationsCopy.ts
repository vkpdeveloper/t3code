import { mSource, msg, type M } from "gt-i18n";

import type { BotRunFailure } from "@t3tools/contracts/bot";

import type { BotNotification } from "./botNotifications.ts";

/** What only the client knows about a failure; each left out gives the shorter sentence. */
export interface BotFailureWords {
  /** `failure.resetsAt` as the app writes a time. */
  readonly time?: string | undefined;
  /** The provider's name. */
  readonly provider?: string | undefined;
  /** The bot's machine. */
  readonly machine?: string | undefined;
}

/** Why a bot's own run failed, in the app's language. */
export function botRunFailureText(
  failure: BotRunFailure,
  { time, provider, machine }: BotFailureWords = {},
  resolve: M = mSource,
): string {
  switch (failure.reason) {
    case "usage_limit":
      return time === undefined
        ? resolve(msg("Out of usage"))
        : resolve(msg`Out of usage until ${{ time }}`);
    case "sign_in":
      return provider === undefined
        ? resolve(msg("Signed out"))
        : resolve(msg`Signed out of ${{ provider }}`);
    case "stopped":
      return resolve(msg("It was cut off"));
    case "missed": {
      const routine = failure.about;
      if (routine === undefined) return resolve(msg("A routine did not run"));
      return machine === undefined
        ? resolve(msg`${{ routine }} did not run`)
        : resolve(msg`${{ routine }} did not run: ${{ machine }} was off`);
    }
    case "provider":
      return resolve(msg("Something broke"));
  }
}

/** A notification's text in the app's language; null when what the bot said is the text. */
export function botNotificationText(
  notification: BotNotification,
  resolve: M = mSource,
  failureWords?: BotFailureWords,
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
      if (notification.reason === "failed")
        return notification.failure === undefined
          ? resolve(msg("Stopped: the run failed"))
          : botRunFailureText(notification.failure, failureWords, resolve);
      const title = notification.title ?? "";
      return resolve(msg`Stopped: follow-up limit reached on "${{ title }}"`);
    }
    case "waited":
      return resolve(msg("Has news from your quiet hours"));
  }
}

/** The bot's own thread waits on the user: a request in its own chat. */
export function botWaitingText(request: "approval" | "question", resolve: M = mSource): string {
  return request === "approval"
    ? resolve(msg("Needs you: waiting for approval"))
    : resolve(msg("Needs you: has a question"));
}
