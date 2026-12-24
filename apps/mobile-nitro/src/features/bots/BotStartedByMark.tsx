import { threadKey } from "@t3tools/client-runtime/state/entities";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as Atom from "effect/reactivity/Atom";
import { type ReactNode, useSyncExternalStore } from "react";
import { View } from "nitro-ui-renderer";

import { environmentBots } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { BotGuestAvatar } from "./BotGuestAvatar.tsx";

/** The bot whose pet marks a thread's row. */
export interface BotThreadMark {
  readonly environmentId: EnvironmentId;
  readonly pet: string;
}

let previousMarks: ReadonlyMap<string, BotThreadMark> = new Map();

// Every marked thread in one map, so a row costs a lookup instead of atoms of its own. A mark keeps
// its identity until its bot's pet changes, so a bot at work re-renders no row.
const botThreadMarksAtom = Atom.make((get) => {
  const watched = new Map<string, BotThreadMark>();
  const started = new Map<string, BotThreadMark>();
  for (const { environmentId, bot } of get(environmentBots.environmentBotsAtom)) {
    const mark = { environmentId, pet: bot.pet };
    for (const session of bot.sessions ?? []) {
      const watchedKey = threadKey({
        environmentId: session.environmentId ?? environmentId,
        threadId: session.threadId,
      });
      if (session.watching && !watched.has(watchedKey)) watched.set(watchedKey, mark);
      const startedKey = threadKey({ environmentId, threadId: session.threadId });
      if ((session.startedByBot || session.watching) && !started.has(startedKey)) {
        started.set(startedKey, mark);
      }
    }
  }
  const next = new Map([...started, ...watched]);
  for (const [key, mark] of next) {
    const previous = previousMarks.get(key);
    if (previous?.environmentId === mark.environmentId && previous.pet === mark.pet) {
      next.set(key, previous);
    }
  }
  previousMarks = next;
  return next;
}).pipe(Atom.keepAlive, Atom.withLabel("nitro:bot-thread-marks"));

const subscribeMarks = (onChange: () => void) =>
  appAtomRegistry.subscribe(botThreadMarksAtom, onChange);

/** The bot watching this thread, else the one that started it; null for most rows. */
export function useBotThreadMark(threadRef: ScopedThreadRef): BotThreadMark | null {
  const key = threadKey(threadRef);
  return useSyncExternalStore(
    subscribeMarks,
    () => appAtomRegistry.get(botThreadMarksAtom).get(key) ?? null,
  );
}

const MARK_SIZE = 16;
const TITLE_LINE_HEIGHT = 23;
const MARK_LAYOUT = {
  height: TITLE_LINE_HEIGHT,
  justifyContent: "center",
  flexShrink: 0,
} as const;
const MARKED_TITLE_LAYOUT = {
  flexDirection: "row",
  alignItems: "flex-start",
  gap: 4,
} as const;
const TITLE_LAYOUT = { flexShrink: 1, minWidth: 0 } as const;

/** The still pet of the bot watching or that started a thread, centered on its title's first line. */
export function BotStartedByMark(props: {
  readonly mark: BotThreadMark;
  /** The title's own opacity, so the two dim together. */
  readonly opacity?: number;
}) {
  return (
    <View layout={MARK_LAYOUT} style={{ opacity: props.opacity ?? 1 }}>
      <BotGuestAvatar
        environmentId={props.mark.environmentId}
        pet={props.mark.pet}
        size={MARK_SIZE}
      />
    </View>
  );
}

/** A row's title with its thread's mark before it: Nitro text cannot hold a view inline. */
export function BotMarkedTitle(props: {
  readonly mark: BotThreadMark;
  readonly opacity?: number;
  readonly children: ReactNode;
}) {
  return (
    <View layout={MARKED_TITLE_LAYOUT}>
      <BotStartedByMark
        mark={props.mark}
        {...(props.opacity === undefined ? {} : { opacity: props.opacity })}
      />
      <View layout={TITLE_LAYOUT}>{props.children}</View>
    </View>
  );
}
