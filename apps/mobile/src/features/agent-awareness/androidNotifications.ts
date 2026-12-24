import Constants from "expo-constants";
import { requireOptionalNativeModule } from "expo";
import { getMessages } from "gt-react-native";
import { Linking, Platform } from "react-native";

import { agentActivityCopy } from "./androidAgentActivityCopy";

interface AndroidAgentNotifications {
  configure(deviceId: string, userId: string, scheme: string, ongoingEnabled: boolean): void;
  publishActivityCopy?(json: string): void;
  clear(): void;
  setThreadOnScreen?(path: string | null): void;
  openLiveUpdateSettings?(): boolean;
  showShowcaseActivity?(scheme: string, data: Record<string, string>): void;
  configureLocal?(scheme: string, ongoingEnabled: boolean): void;
  presentLocalActivity?(data: Record<string, string>): void;
  startBackgroundConnection?(title: string, channelName: string): boolean;
  stopBackgroundConnection?(): void;
  isBackgroundConnectionRunning?(): boolean;
  isIgnoringBatteryOptimizations?(): boolean;
  requestIgnoreBatteryOptimizations?(): boolean;
  publishBots?(json: string): Promise<void>;
  hasBotPetStill?(key: string): boolean;
  cacheBotPetStill?(key: string, sheetUri: string, column: number, row: number): Promise<boolean>;
  pendingBotReplies?(): string;
  botReplyQueued?(id: string): void;
  botReplyStatus?(path: string, status: AndroidBotReplyStatus): void;
  pendingBotMutes?(): string;
  botMuteDone?(id: string): void;
  pendingBotAnswers?(): string;
  botAnswerDone?(id: string, sent: boolean): void;
}

export type AndroidBotReplyStatus = "sent" | "queued" | "failed";

const native =
  Platform.OS === "android"
    ? requireOptionalNativeModule<AndroidAgentNotifications>("T3AgentNotifications")
    : null;

export function supportsAndroidAgentNotifications(): boolean {
  return typeof native?.configure === "function" && typeof native?.clear === "function";
}

function appScheme(): string {
  const scheme = Constants.expoConfig?.scheme;
  return (Array.isArray(scheme) ? scheme[0] : scheme) ?? "t3code";
}

let publishedActivityCopy: string | null = null;

/** Hands native code the words agent notifications show, in the language on screen. */
export async function publishAndroidAgentActivityCopy(): Promise<void> {
  if (!native?.publishActivityCopy) return;
  const json = JSON.stringify(agentActivityCopy(await getMessages()));
  if (json === publishedActivityCopy) return;
  native.publishActivityCopy(json);
  publishedActivityCopy = json;
}

export function configureAndroidAgentNotifications(
  deviceId: string,
  userId: string,
  ongoingEnabled: boolean,
): void {
  void publishAndroidAgentActivityCopy();
  native?.configure?.(deviceId, userId, appScheme(), ongoingEnabled);
}

export function showAndroidShowcaseAgentActivity(data: Record<string, string>): boolean {
  if (!native?.showShowcaseActivity) return false;
  native.showShowcaseActivity(appScheme(), data);
  return true;
}

export function clearAndroidAgentNotifications(): void {
  native?.clear?.();
}

export function setAndroidThreadOnScreen(path: string | null): void {
  native?.setThreadOnScreen?.(path);
}

export function supportsAndroidLiveUpdateSettings(): boolean {
  return Platform.OS === "android" && Number(Platform.Version) >= 36;
}

export async function openAndroidLiveUpdateSettings(): Promise<void> {
  if (!native?.openLiveUpdateSettings?.()) {
    await Linking.openSettings();
  }
}

/** Builds that predate the background connection lack its native methods. */
export function supportsAndroidBackgroundConnection(): boolean {
  return (
    typeof native?.startBackgroundConnection === "function" &&
    typeof native?.presentLocalActivity === "function"
  );
}

export function configureAndroidLocalAgentNotifications(ongoingEnabled: boolean): void {
  void publishAndroidAgentActivityCopy();
  native?.configureLocal?.(appScheme(), ongoingEnabled);
}

/** Renders a relay-shaped agent activity payload exactly as a push would, without a recipient check. */
export function presentAndroidLocalAgentActivity(data: Record<string, string>): void {
  native?.presentLocalActivity?.(data);
}

/** Returns false when Android refuses the start, as it does from the background on Android 12+. */
export function startAndroidBackgroundConnection(copy: {
  readonly title: string;
  readonly channelName: string;
}): boolean {
  return native?.startBackgroundConnection?.(copy.title, copy.channelName) ?? false;
}

export function stopAndroidBackgroundConnection(): void {
  native?.stopBackgroundConnection?.();
}

export function isAndroidBackgroundConnectionRunning(): boolean {
  return native?.isBackgroundConnectionRunning?.() ?? false;
}

export function isAndroidIgnoringBatteryOptimizations(): boolean {
  return native?.isIgnoringBatteryOptimizations?.() ?? false;
}

/** Opens Android's prompt to exempt the app from battery optimization, or the list where it can be. */
export function requestAndroidIgnoreBatteryOptimizations(): boolean {
  return native?.requestIgnoreBatteryOptimizations?.() ?? false;
}

/** Builds that predate bot notifications lack these native methods. */
export function supportsAndroidBots(): boolean {
  return typeof native?.publishBots === "function";
}

/** Hands the bot list to native code, which reads it for pushes, replies and the Bots widget. */
export function publishAndroidBots(published: {
  readonly bots: ReadonlyArray<unknown>;
  readonly copy: Readonly<Record<string, string>>;
}): Promise<void> {
  return (
    native?.publishBots?.(JSON.stringify({ ...published, scheme: appScheme() })) ??
    Promise.resolve()
  );
}

export function hasAndroidBotPetStill(key: string): boolean {
  return native?.hasBotPetStill?.(key) ?? false;
}

/** Crops the sheet cell at `column`, `row` into the still frame saved under `key`. */
export function cacheAndroidBotPetStill(
  key: string,
  sheetUri: string,
  cell: { readonly column: number; readonly row: number },
): Promise<boolean> {
  return native?.cacheBotPetStill?.(key, sheetUri, cell.column, cell.row) ?? Promise.resolve(false);
}

/** Replies typed into bot notifications that JS has not queued yet, as a JSON array. */
export function pendingAndroidBotReplies(): string {
  return native?.pendingBotReplies?.() ?? "[]";
}

export function markAndroidBotReplyQueued(id: string): void {
  native?.botReplyQueued?.(id);
}

export function showAndroidBotReplyStatus(path: string, status: AndroidBotReplyStatus): void {
  native?.botReplyStatus?.(path, status);
}

/** Bots muted from a notification that the server has not heard of yet, as a JSON array. */
export function pendingAndroidBotMutes(): string {
  return native?.pendingBotMutes?.() ?? "[]";
}

export function markAndroidBotMuteDone(id: string): void {
  native?.botMuteDone?.(id);
}

/** Buttons tapped on bot notifications whose server has not heard of them yet, as a JSON array. */
export function pendingAndroidBotAnswers(): string {
  return native?.pendingBotAnswers?.() ?? "[]";
}

export function markAndroidBotAnswerDone(id: string, sent: boolean): void {
  native?.botAnswerDone?.(id, sent);
}
