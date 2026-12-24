import type { BotStep } from "@t3tools/shared/botChatActivity";
import { type EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { useGT } from "gt-react-native";

import { useQuietThreadShell } from "../../state/entities";

/** What a bot or one of its sessions is doing, in the words every bot screen uses. */
export function useBotStepLabel(environmentId: EnvironmentId, step: BotStep | null): string {
  const gt = useGT();
  // A session it waits on goes by its title, which the client knows.
  const waitedOn = useQuietThreadShell(
    step?.kind === "waiting" && step.name === null && step.threadId !== null
      ? { environmentId, threadId: ThreadId.make(step.threadId) }
      : null,
  );
  switch (step?.kind) {
    case undefined:
      return gt({ context: "what a bot is doing" })`Working`;
    case "thinking":
      return gt({ context: "what a bot is doing" })`Thinking`;
    case "reading":
      return gt({ context: "what a bot is doing" })`Reading files`;
    case "searching":
      return gt({ context: "what a bot is doing" })`Searching the web`;
    case "editing":
      return gt({ context: "what a bot is doing" })`Editing files`;
    case "running":
      return gt({ context: "what a bot is doing" })`Running a command`;
    case "browsing":
      return gt({ context: "what a bot is doing" })`Browsing`;
    case "writing":
      return gt({ context: "what a bot is doing" })`Writing`;
    case "waiting": {
      const name = step.name ?? waitedOn?.title.trim();
      return name
        ? gt({ context: "what a bot is doing" })`Waiting for ${{ name }}`
        : gt({ context: "what a bot is doing" })`Waiting`;
    }
  }
}
