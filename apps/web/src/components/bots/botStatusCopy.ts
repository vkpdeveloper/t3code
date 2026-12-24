import { type BotStatus, botWorkingMinutes } from "@t3tools/client-runtime/bot-status";
import { formatWorkingDurationLabel } from "@t3tools/client-runtime/state/models";
import type { BotStep } from "@t3tools/shared/botChatActivity";
import { type EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { useGT, useMessages } from "gt-react";

import { useNowMinute } from "../../hooks/useNowMinute";
import type { EnvironmentBot } from "../../state/botEntries";
import { useQuietThreadShell } from "../../state/entities";
import { useEnvironmentLabel } from "../../state/environments";

const NO_STEP: BotStep = { kind: "thinking" };

/** What a bot, or a session it started, is doing: the same words wherever it shows. */
export function useBotStepLabel(environmentId: EnvironmentId, step: BotStep): string {
  const gt = useGT();
  // A session it waits on goes by its title, which the client knows.
  const waitedOn = useQuietThreadShell(
    step.kind === "waiting" && step.name === null && step.threadId !== null
      ? { environmentId, threadId: ThreadId.make(step.threadId) }
      : null,
  );
  switch (step.kind) {
    case "thinking":
      return gt({ context: "what a session a bot started is doing" })`Thinking`;
    case "reading":
      return gt({ context: "what a session a bot started is doing" })`Reading files`;
    case "searching":
      return gt({ context: "what a session a bot started is doing" })`Searching the web`;
    case "editing":
      return gt({ context: "what a session a bot started is doing" })`Editing files`;
    case "running":
      return gt({ context: "what a session a bot started is doing" })`Running a command`;
    case "browsing":
      return gt({ context: "what a session a bot started is doing" })`Browsing`;
    case "writing":
      return gt({ context: "what a session a bot started is doing" })`Writing`;
    case "waiting": {
      const name = step.name ?? waitedOn?.title.trim();
      return name
        ? gt({ context: "what a session a bot started is doing" })`Waiting for ${{ name }}`
        : gt({ context: "what a session a bot started is doing" })`Waiting`;
    }
  }
}

/** How long work that began at `sinceMs` has gone, once it passes a minute; changes once a minute. */
export function useWorkingMinutes(sinceMs: number | null): string | null {
  // The tick is a UTC minute without its zone, such as "2026-12-12T11:09".
  const nowMs = Date.parse(`${useNowMinute()}:00Z`);
  const resolve = useMessages();
  const minutes = botWorkingMinutes(sinceMs, nowMs);
  return minutes === null ? null : formatWorkingDurationLabel(minutes * 60_000, resolve);
}

/** A bot's one status in words; null while it is ready, which needs none. */
export function useBotStatusLabel(entry: EnvironmentBot, status: BotStatus): string | null {
  const gt = useGT();
  const machine = useEnvironmentLabel(status.kind === "offline" ? entry.environmentId : null);
  const step = status.kind === "working" ? status.step : null;
  const stepLabel = useBotStepLabel(entry.environmentId, step ?? NO_STEP);
  const minutes = useWorkingMinutes(status.kind === "working" ? status.sinceMs : null);
  switch (status.kind) {
    case "needs-you":
      return gt({ context: "a bot's status" })`Needs you`;
    case "offline":
      return machine === null
        ? gt({ context: "a bot's status" })`Offline`
        : gt`${{ environment: machine }} is offline`;
    case "working": {
      const label = step === null ? gt({ context: "a bot's status" })`Working` : stepLabel;
      return minutes === null ? label : `${label} · ${minutes}`;
    }
    case "paused":
      return gt({ context: "a bot's status" })`Paused`;
    case "ready":
      return null;
  }
}
