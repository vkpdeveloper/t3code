import { CommandId, type RunId } from "@t3tools/contracts/baseSchemas";
import type { Bot } from "@t3tools/contracts/bot";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import type { OrchestrationV2Run } from "@t3tools/contracts/orchestrationV2";
import { modelSelectionCommandType, modelSelectionsEqual } from "@t3tools/shared/model";
import * as DateTime from "effect/DateTime";
import * as Effect from "effect/Effect";

import type * as ThreadManagementService from "../orchestration-v2/ThreadManagementService.ts";
import type * as ServerSettings from "../serverSettings.ts";
import type * as BotStore from "./BotStore.ts";
import { runFailure } from "./runFailure.ts";

// A routine that runs longer than this is logged as failed; the run itself goes on.
const UNATTENDED_RUN_WAIT_MS = 6 * 60 * 60 * 1_000;

/**
 * Why a bot must not take an unattended run now, or null. Paused bots and bots over their daily
 * cap are skipped; the skip is logged so the user can see it in the bot's activity.
 */
export const unattendedRunRefusal = Effect.fn("Bots.unattendedRunRefusal")(function* (
  store: BotStore.BotStore["Service"],
  settings: ServerSettings.ServerSettingsService["Service"],
  bot: Bot,
) {
  const current = yield* settings.getSettings.pipe(Effect.orElseSucceed(() => null));
  if (current?.botsEnabled !== true) return "Bots is off on this machine.";
  if (bot.paused) return "The bot is paused.";
  if (bot.dailyRunCap !== null) {
    const today = yield* store.countRunsToday(bot.id).pipe(Effect.orElseSucceed(() => 0));
    if (today >= bot.dailyRunCap)
      return `The bot reached its limit of ${bot.dailyRunCap} unattended runs today.`;
  }
  return null;
});

/**
 * How an unattended run is sent. It starts a fresh side session from the bot's memory and its
 * thread's recent exchanges, so it costs the same however old the bot is; the bot's own
 * conversation carries on past it and hears what it said on the next turn. A bot that keeps its
 * whole conversation runs in it, as the user's messages do.
 */
export function unattendedRunContext(bot: Pick<Bot, "rememberWholeConversation">) {
  return bot.rememberWholeConversation
    ? {}
    : { freshContext: true, sideConversation: true as const };
}

/**
 * Logs an unattended run, then records how it ended: replied, quiet, failed, or `answered` for
 * another bot, whose `answer` gets the result whatever the ending. A run on the routine model
 * puts the thread back on the model it had.
 */
export const watchUnattendedRun = Effect.fn("Bots.watchUnattendedRun")(function* (input: {
  readonly store: BotStore.BotStore["Service"];
  readonly threads: ThreadManagementService.ThreadManagementService["Service"];
  readonly bot: Bot;
  readonly activityId: string;
  readonly runId: RunId;
  /** What the run was for, leading its activity reason. */
  readonly label?: string;
  readonly routineModel?: { readonly used: ModelSelection; readonly previous: ModelSelection };
  readonly answer?: (result: {
    readonly run: OrchestrationV2Run | null;
    readonly quietReason: string | null;
  }) => Effect.Effect<void>;
}) {
  const { store, threads, bot } = input;
  const waited = yield* threads
    .waitForThread({
      projectId: bot.projectId,
      threadId: bot.threadId,
      runId: input.runId,
      timeoutMs: UNATTENDED_RUN_WAIT_MS,
    })
    .pipe(Effect.result);
  const status = waited._tag === "Success" ? (waited.success.run?.status ?? null) : null;
  const quietReason = yield* store
    .quietReason(input.activityId)
    .pipe(Effect.orElseSucceed(() => null));
  const labelled = (reason: string | null) => {
    // The activity log shows plain text, so a bot's markdown links keep only their text.
    const plain = reason?.replace(/\[([^\]]+)\]\([^)]*\)/g, "$1") ?? null;
    return input.label === undefined ? plain : [input.label, plain].filter(Boolean).join(" ");
  };
  if (status === "completed") {
    const completedAt = waited._tag === "Success" ? waited.success.run?.completedAt : null;
    yield* store.finishActivity({
      activityId: input.activityId,
      outcome:
        quietReason !== null ? "stayed_quiet" : input.answer === undefined ? "replied" : "answered",
      reason: labelled(quietReason),
      // The run's own end, which a visit to the thread reaches; now is later, so it never would.
      finishedAt: completedAt == null ? null : DateTime.formatIso(completedAt),
    });
  } else {
    const run = waited._tag === "Success" ? waited.success.run : null;
    const timedOut = waited._tag === "Success" && waited.success.timedOut;
    const items =
      run === null || timedOut
        ? []
        : yield* threads
            .getThreadRecords(bot.threadId, ["turnItems"], {
              turnItemRunIds: [run.id],
              turnItemTypes: ["error", "run_interrupt_request"],
              messageRoles: [],
            })
            .pipe(
              Effect.map((records) => records?.turnItems ?? []),
              Effect.orElseSucceed(() => []),
            );
    yield* store.finishActivity({
      activityId: input.activityId,
      outcome: "failed",
      // One still running after the wait would run twice, so it is not offered again.
      failure:
        run === null || timedOut
          ? { reason: "stopped", message: "", retryable: !timedOut }
          : runFailure(run, items),
      finishedAt: run?.completedAt == null ? null : DateTime.formatIso(run.completedAt),
      reason: labelled(
        waited._tag === "Failure"
          ? "The run could not be followed."
          : waited.success.timedOut
            ? "The run took too long to follow."
            : // People read this in the activity log: "rolled back", not "rolled_back".
              `The run ended as ${(status ?? "unknown").replaceAll("_", " ")}.`,
      ),
    });
  }
  if (input.answer !== undefined) {
    yield* input.answer({
      run: waited._tag === "Success" ? waited.success.run : null,
      quietReason,
    });
  }
  const routineModel = input.routineModel;
  if (routineModel === undefined) return;
  const shell = yield* threads.getThreadShell(bot.threadId).pipe(Effect.orElseSucceed(() => null));
  if (shell === null || !modelSelectionsEqual(shell.modelSelection, routineModel.used)) return;
  yield* threads
    .dispatch({
      type: modelSelectionCommandType(shell.providerInstanceId, routineModel.previous),
      commandId: CommandId.make(`bot-model-restore:${input.activityId}`),
      threadId: bot.threadId,
      modelSelection: routineModel.previous,
    })
    .pipe(
      Effect.catch((cause) =>
        Effect.logWarning("Could not restore the bot thread's model", { botId: bot.id, cause }),
      ),
    );
});

/**
 * What to do with an answer for another bot when one of the request's runs ends. Work the request
 * started (delegates, the runs their results wake, watched sessions) holds the answer, so the
 * reply of the run that ends with nothing left pending is the answer. A follow-up that stays quiet
 * or fails sends what the bot said last, marked partial. A failed first run answers at once.
 */
export function answerStep(input: {
  readonly ended: "replied" | "quiet" | "failed";
  readonly followUp: boolean;
  readonly workPending: boolean;
}): "hold" | "deliver" | "partial" {
  if (input.ended !== "failed" && input.workPending) return "hold";
  if (!input.followUp || input.ended === "replied") return "deliver";
  return "partial";
}
