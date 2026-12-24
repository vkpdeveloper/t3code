import { OrchestratorMcpFailure } from "@t3tools/contracts/orchestratorMcp";
import * as Effect from "effect/Effect";

import * as DriftService from "../../../drift/DriftService.ts";
import * as McpToolAccess from "../../McpToolAccess.ts";
import { DriftToolkit } from "./tools.ts";

const DEFAULT_SECONDS = 6;

export const layer = McpToolAccess.toLayer(DriftToolkit, {
  drift_show: McpToolAccess.drifts(({ text, scale, fill, position, point, seconds, clear }) =>
    Effect.gen(function* () {
      const drift = yield* DriftService.DriftService;
      if (clear === true) {
        yield* drift.show(null);
        return { shown: false };
      }
      const shown = text === undefined || text.trim() === "" ? null : text.trim();
      if (shown === null && point === undefined && scale === undefined && fill !== true) {
        return yield* new OrchestratorMcpFailure({
          code: "invalid_request",
          message: "Give `text`, a `point`, a `scale`, or `clear: true`.",
        });
      }
      yield* drift.show({
        text: shown,
        scale: scale ?? null,
        fill: fill === true,
        position: position ?? null,
        point: point ?? null,
        seconds: seconds ?? DEFAULT_SECONDS,
      });
      return { shown: true };
    }),
  ),
});
