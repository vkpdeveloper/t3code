import { type EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { RunId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { type BotStep, botStep, sameBotStep } from "@t3tools/shared/botChatActivity";
import { useAtomValue } from "@effect/atom-react";
import { msg } from "gt-i18n";
import { useState } from "react";

import { useMessages } from "../../i18n/messages.ts";
import { useOptionalAtomValue } from "../../state/optionalAtom.ts";
import { environmentThreadDetails, environmentThreadShells } from "../../state/threads.ts";

/**
 * What a run of an open thread does now, null while it is over. Draws again only when the step
 * changes, so streamed text costs nothing.
 */
export function useBotStep(threadRef: ScopedThreadRef, runId: RunId | null): BotStep | null {
  const [read, setRead] = useState(() => stepReader(runId));
  if (read.runId !== runId) setRead(stepReader(runId));
  return useAtomValue(environmentThreadDetails.visibleTurnItemsAtom(threadRef), read.step);
}

function stepReader(runId: RunId | null) {
  let previous: BotStep | null = null;
  return {
    runId,
    step: (items: Parameters<typeof botStep>[0]) => {
      const next = botStep(items, runId);
      if (!sameBotStep(previous, next)) previous = next;
      return previous;
    },
  };
}

/** What a bot or one of its sessions is doing, in the words every bot screen uses. */
export function useBotStepLabel(environmentId: EnvironmentId, step: BotStep | null): string {
  const m = useMessages();
  // A session it waits on goes by its title, which the client knows.
  const waitedOn = useOptionalAtomValue(
    step?.kind === "waiting" && step.name === null && step.threadId !== null
      ? environmentThreadShells.quietThreadShellAtom({
          environmentId,
          threadId: ThreadId.make(step.threadId),
        })
      : null,
  );
  switch (step?.kind) {
    case undefined:
      return m(msg({ context: "what a bot is doing" })`Working`);
    case "thinking":
      return m(msg({ context: "what a bot is doing" })`Thinking`);
    case "reading":
      return m(msg({ context: "what a bot is doing" })`Reading files`);
    case "searching":
      return m(msg({ context: "what a bot is doing" })`Searching the web`);
    case "editing":
      return m(msg({ context: "what a bot is doing" })`Editing files`);
    case "running":
      return m(msg({ context: "what a bot is doing" })`Running a command`);
    case "browsing":
      return m(msg({ context: "what a bot is doing" })`Browsing`);
    case "writing":
      return m(msg({ context: "what a bot is doing" })`Writing`);
    case "waiting": {
      const name = step.name ?? waitedOn?.title.trim();
      return name
        ? m(msg({ context: "what a bot is doing" })`Waiting for ${{ name }}`)
        : m(msg({ context: "what a bot is doing" })`Waiting`);
    }
  }
}

/** What its pet does meanwhile. */
export const STEP_PET_STATES = {
  thinking: "thinking",
  waiting: "thinking",
  reading: "searching",
  searching: "searching",
  browsing: "searching",
  editing: "working",
  running: "working",
  writing: "talking",
} as const satisfies Record<BotStep["kind"], string>;
