import type { HostPressureAgent } from "@t3tools/contracts/resourceTelemetry";
import { formatBytes } from "@t3tools/shared/formatBytes";
import { msg, part, plural } from "gt-i18n";

import type { MessageResolver } from "../../i18n/messages.ts";

/** Memory or cores, whichever the server ranked agents by. */
export function hostPressureAgentUsage(
  resolve: MessageResolver,
  agent: HostPressureAgent,
  rankedBy: "memory" | "cpu",
  locale: string,
): string {
  return rankedBy === "memory" || agent.cpuCores === null
    ? formatBytes(agent.memoryBytes, locale)
    : resolve(
        msg`${plural(
          { count: agent.cpuCores },
          {
            one: part`${{ count: agent.cpuCores }} core`,
            other: part`${{ count: agent.cpuCores }} cores`,
          },
        )}`,
      );
}
