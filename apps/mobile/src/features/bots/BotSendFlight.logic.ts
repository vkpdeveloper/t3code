import type { ScrollViewInstance, View } from "react-native";
import type { AnimatedRef, SharedValue } from "react-native-reanimated";

import type { NativeMarkdownTextStyle } from "../../native/SelectableMarkdownText.types";

/** The sent text where it sat in the composer, in window points. */
export interface SendFlightOrigin {
  readonly text: string;
  readonly x: number;
  readonly centerY: number;
  readonly width: number;
  readonly at: number;
}

/** The radii of the sent bubble's corners on its side, which tighten in a run of messages. */
export interface SendFlightCorners {
  readonly topRight: number;
  readonly bottomRight: number;
}

/** Where the bubble's text sits inside the bubble. */
export interface SendFlightTextBox {
  readonly x: number;
  readonly y: number;
  readonly width: number;
}

/**
 * The list a bubble scrolls in, on Android. Measuring reads the scroll position React last
 * committed, which trails the native scroll while the JS thread is busy with the send; `offset`
 * is the native one, kept on the UI thread.
 */
export interface SendFlightList {
  readonly scroll: AnimatedRef<ScrollViewInstance>;
  readonly content: AnimatedRef<View>;
  readonly offset: SharedValue<number>;
}

/** What a bot chat's feed gives its flights: the bubble's text style and the composer's color. */
export interface SendFlightFeed {
  readonly textStyle: NativeMarkdownTextStyle;
  readonly composerTextColor: string;
  readonly list: SendFlightList | null;
}

/** The bubble the text flies into: its row stays hidden until `landed` turns 1. */
export interface SendFlightTarget {
  readonly ref: AnimatedRef<View>;
  readonly width: number;
  readonly height: number;
  readonly text: SendFlightTextBox;
  readonly feed: SendFlightFeed;
  readonly corners: SendFlightCorners;
  readonly progress: SharedValue<number>;
  readonly landed: SharedValue<number>;
}

export interface SendFlight {
  readonly origin: SendFlightOrigin;
  readonly target: SendFlightTarget | null;
}

// The next sent row claims a capture in about a frame; one nobody claims was a send that made no
// row, and a row that came later rises as before.
export const SEND_FLIGHT_CLAIM_MS = 600;

let flight: SendFlight | null = null;
let claimed = false;
let lapse: ReturnType<typeof setTimeout> | null = null;
const listeners = new Set<() => void>();

function set(next: SendFlight | null) {
  flight = next;
  for (const listener of listeners) listener();
}

/** Holds the text at its place in the composer until its row claims it. Null forgets a capture. */
export function captureSendFlight(origin: SendFlightOrigin | null): void {
  if (lapse !== null) clearTimeout(lapse);
  lapse = null;
  claimed = false;
  set(origin === null ? null : { origin, target: null });
  if (origin === null) return;
  lapse = setTimeout(() => {
    lapse = null;
    if (!claimed && flight?.origin === origin) set(null);
  }, SEND_FLIGHT_CLAIM_MS);
}

/** The capture a just-sent row flies in from, once and only while fresh. */
export function claimSendFlight(now: number): SendFlightOrigin | null {
  if (flight === null || claimed || now - flight.origin.at >= SEND_FLIGHT_CLAIM_MS) return null;
  claimed = true;
  return flight.origin;
}

/** A send that made no row lets go of its capture, unless a row already took it. */
export function dropUnclaimedSendFlight(): void {
  if (!claimed && flight !== null) captureSendFlight(null);
}

export function aimSendFlight(origin: SendFlightOrigin, target: SendFlightTarget): void {
  if (flight?.origin === origin) set({ origin, target });
}

export function endSendFlight(origin: SendFlightOrigin): void {
  if (flight?.origin === origin) set(null);
}

export function currentSendFlight(): SendFlight | null {
  return flight;
}

export function subscribeSendFlight(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Longer messages rise into place as before. */
export const SEND_FLIGHT_MAX_LINES = 6;

/** Roughly how many lines the text wraps to at this width. */
export function sendFlightLineCount(text: string, width: number, fontSize: number): number {
  const perLine = Math.max(1, Math.floor(width / (fontSize * 0.5)));
  return text
    .split("\n")
    .reduce((lines, paragraph) => lines + Math.max(1, Math.ceil(paragraph.length / perLine)), 0);
}
