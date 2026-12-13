import type { Notification, NotificationBehavior } from "expo-notifications";

import { agentNotificationThreadLinks } from "./notificationPayload";

const SHOW: NotificationBehavior = {
  shouldShowBanner: true,
  shouldShowList: true,
  shouldPlaySound: true,
  shouldSetBadge: false,
};

const SUPPRESS: NotificationBehavior = {
  shouldShowBanner: false,
  shouldShowList: false,
  shouldPlaySound: false,
  shouldSetBadge: false,
};

export function foregroundNotificationBehavior(
  notification: Notification,
  deepLinkOnScreen: string | null,
  /** Threads that show their own card in the app instead. */
  shownInApp: ReadonlySet<string>,
): NotificationBehavior {
  const about = agentNotificationThreadLinks({ notification });
  return about.some((link) => link === deepLinkOnScreen || shownInApp.has(link)) ? SUPPRESS : SHOW;
}
