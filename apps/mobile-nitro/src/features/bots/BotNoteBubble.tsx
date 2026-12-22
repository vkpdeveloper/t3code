import type { BotThreadNote, EnvironmentId } from "@t3tools/contracts";
import type { ReactNode } from "react";

export function BotNoteBubble(_props: {
  readonly note: BotThreadNote;
  /** The thread's machine, where a bot on it loads its pet. */
  readonly environmentId: EnvironmentId;
  /** The answer, drawn as the timeline draws markdown. */
  readonly body: ReactNode;
}) {
  return null;
}
