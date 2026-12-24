import type { ThreadId } from "@t3tools/contracts/baseSchemas";
import {
  reportedScheduledRunStatus,
  type ScheduledTask,
  type ScheduledTaskUpsertInput,
} from "@t3tools/contracts/scheduledTask";

export type BotRoutineResult = "never" | "queued" | "running" | "succeeded" | "failed";

export interface BotRoutine {
  readonly task: ScheduledTask;
  /** Null while it is paused or has no time of its own. */
  readonly nextRunAt: string | null;
  readonly lastResult: BotRoutineResult;
  readonly lastRunAt: string | null;
  readonly lastError: string | null;
}

/** A bot's routines, which are the scheduled tasks that write in its thread, soonest first. */
export function botRoutines(
  tasks: ReadonlyArray<ScheduledTask>,
  botThreadId: ThreadId,
): ReadonlyArray<BotRoutine> {
  return (
    tasks
      .filter((task) => task.threadId === botThreadId)
      .map((task): BotRoutine => {
        const lastResult = reportedScheduledRunStatus(task);
        return {
          task,
          nextRunAt: task.enabled && task.blockedByPolicy === undefined ? task.nextRunAt : null,
          lastResult,
          lastRunAt: task.lastRunAt,
          lastError: lastResult === "failed" ? task.lastRunError : null,
        };
      })
      // `map` returned a new array; Hermes has no `toSorted`.
      .sort((left, right) =>
        left.nextRunAt === right.nextRunAt
          ? left.task.createdAt.localeCompare(right.task.createdAt)
          : left.nextRunAt === null
            ? 1
            : right.nextRunAt === null
              ? -1
              : left.nextRunAt.localeCompare(right.nextRunAt),
      )
  );
}

/** From `botRoutines`: the one that runs next, or null when none will. */
export function nextBotRoutine(routines: ReadonlyArray<BotRoutine>): BotRoutine | null {
  const [first] = routines;
  return first?.nextRunAt == null ? null : first;
}

/** What saves a deleted routine again under its id. Null for a webhook, whose address is gone. */
export function botRoutineRestore(task: ScheduledTask): ScheduledTaskUpsertInput | null {
  const { schedule } = task;
  if (schedule.type === "webhook") return null;
  return {
    id: task.id,
    title: task.title,
    prompt: task.prompt,
    enabled: task.enabled,
    schedule,
    projectId: task.projectId,
    threadId: task.threadId,
    ...(task.threadMode === undefined ? {} : { threadMode: task.threadMode }),
    sendMode: task.sendMode,
    workspaceStrategy: task.workspaceStrategy,
    modelSelection: task.modelSelection,
    runtimeMode: task.runtimeMode,
    interactionMode: task.interactionMode,
    ...(task.gateScript === undefined ? {} : { gateScript: task.gateScript }),
    createdBy: task.createdBy,
    creationSource: task.creationSource,
    ...(task.createdFrom === undefined ? {} : { createdFrom: task.createdFrom }),
  };
}
