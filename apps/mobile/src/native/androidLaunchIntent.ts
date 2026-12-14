import { requireOptionalNativeModule } from "expo";
import { Platform } from "react-native";

interface AndroidLaunchIntentControls {
  consumeLaunchIntent?(kind: "url" | "shortcut" | "notification"): Promise<boolean> | boolean;
  consumeLaunchResume?(): Promise<boolean>;
  markResumeAfterReload?(): void;
}

const native =
  Platform.OS === "android"
    ? requireOptionalNativeModule<AndroidLaunchIntentControls>("T3NativeControls")
    : null;

/**
 * Consumes the current Android activity's cold-start navigation intent once so an
 * in-process JS reload cannot replay it. Returns true on iOS and on older Android
 * binaries that do not expose `consumeLaunchIntent` yet.
 */
export async function consumeAndroidLaunchIntent(
  kind: "url" | "shortcut" | "notification",
): Promise<boolean> {
  if (Platform.OS !== "android") return true;
  if (typeof native?.consumeLaunchIntent !== "function") return true;
  return await native.consumeLaunchIntent(kind);
}

/**
 * Whether this launch brings back where the user was: Android recreating a task it stopped, or
 * an update restarting the app after `markAndroidResumeAfterReload`. False on a fresh start, on
 * iOS and on older binaries.
 */
export async function consumeAndroidLaunchResume(): Promise<boolean> {
  if (typeof native?.consumeLaunchResume !== "function") return false;
  return await native.consumeLaunchResume();
}

export function markAndroidResumeAfterReload(): void {
  native?.markResumeAfterReload?.();
}
