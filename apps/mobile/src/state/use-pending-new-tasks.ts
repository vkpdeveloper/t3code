import { groupUpdates } from "@t3tools/client-runtime/state/grouped-updates";
import { useAtomValue } from "@effect/atom-react";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import * as Atom from "effect/reactivity/Atom";
import * as Option from "effect/Option";
import { useMessages } from "gt-react-native";
import { useMemo } from "react";
import { visibleThreadRefs } from "@t3tools/client-runtime/state/threads";
import type { EnvironmentThreadShell } from "@t3tools/client-runtime/state/shell";
import { keepSameMap, keepSameSet } from "../lib/collectionEquality";
import {
  buildPendingNewTasks,
  isQueuedCreationSending,
  type PendingNewTask,
  type ThreadOutboxSendGate,
} from "./pending-new-tasks-model";
import { pendingThreadCreationOutcomesAtom, withLaunchingThreads } from "./pending-thread-creation";
import { flattenQueuedThreadMessages } from "./thread-outbox-model";
import { environmentThreadShells } from "./threads";
import { listedNewTaskDraftsAtom } from "./use-composer-drafts";
import {
  editingQueuedMessageIdsAtom,
  retryingQueuedMessageIdsAtom,
  threadOutboxShellStatusesAtom,
  useThreadOutboxMessages,
} from "./use-thread-outbox";
import { environmentSession, sessionHasScope } from "./session";
import { workspaceConnections } from "./workspace";

export type {
  PendingDraftTask,
  PendingNewTask,
  PendingQueuedTask,
} from "./pending-new-tasks-model";

export const threadOutboxSendGateAtom = Atom.make((get): ThreadOutboxSendGate => {
  // Reconnects rebuild the environment list; an unchanged gate keeps pending rows as they are.
  const previous = Option.getOrUndefined(get.self<ThreadOutboxSendGate>());
  const connected = get(workspaceConnections.environmentsAtom).flatMap((environment) =>
    environment.connectionState === "connected" ? [environment.environmentId] : [],
  );
  const next = {
    connectedEnvironmentIds: keepSameSet(previous?.connectedEnvironmentIds, new Set(connected)),
    operableEnvironmentIds: keepSameSet(
      previous?.operableEnvironmentIds,
      new Set(
        connected.filter((environmentId) =>
          sessionHasScope(
            get(environmentSession.sessionStateAtom(environmentId)),
            AuthOrchestrationOperateScope,
          ),
        ),
      ),
    ),
    shellStatuses: keepSameMap(previous?.shellStatuses, get(threadOutboxShellStatusesAtom)),
    retryingMessageIds: get(retryingQueuedMessageIdsAtom),
    heldMessageIds: get(editingQueuedMessageIdsAtom),
  };
  return previous !== undefined &&
    previous.connectedEnvironmentIds === next.connectedEnvironmentIds &&
    previous.operableEnvironmentIds === next.operableEnvironmentIds &&
    previous.shellStatuses === next.shellStatuses &&
    previous.retryingMessageIds === next.retryingMessageIds
    ? previous
    : next;
}).pipe(Atom.withLabel("mobile:pending-new-tasks:send-gate"));
const shownSendGateAtom = groupUpdates(threadOutboxSendGateAtom);

export function usePendingNewTasks(): ReadonlyArray<PendingNewTask> {
  const resolve = useMessages();
  const queuedMessagesByThreadKey = useThreadOutboxMessages();
  const drafts = useAtomValue(listedNewTaskDraftsAtom);
  const hiddenKeys = useAtomValue(environmentThreadShells.hiddenThreadKeysAtom);
  const sendGate = useAtomValue(shownSendGateAtom);
  // A delivered creation can stay queued after its thread is live and hidden.
  const queuedMessages = visibleThreadRefs(
    flattenQueuedThreadMessages(queuedMessagesByThreadKey),
    hiddenKeys,
  );
  return buildPendingNewTasks(
    {
      queuedMessages,
      drafts,
      sendGate,
    },
    resolve,
  );
}

/** The list's threads, with creations the outbox is sending placed as working. */
export function useLaunchingThreads(
  threads: ReadonlyArray<EnvironmentThreadShell>,
): ReadonlyArray<EnvironmentThreadShell> {
  const resolve = useMessages();
  const queuedMessagesByThreadKey = useThreadOutboxMessages();
  const outcomes = useAtomValue(pendingThreadCreationOutcomesAtom);
  const hiddenThreadKeys = useAtomValue(environmentThreadShells.hiddenThreadKeysAtom);
  const sendGate = useAtomValue(shownSendGateAtom);
  return useMemo(() => {
    const launches = [
      ...flattenQueuedThreadMessages(queuedMessagesByThreadKey).filter((message) =>
        isQueuedCreationSending(message, sendGate),
      ),
      ...Object.values(outcomes).flatMap((outcome) =>
        outcome.kind === "delivered" ? [outcome.message] : [],
      ),
    ];
    return withLaunchingThreads({ threads, launches, hiddenThreadKeys }, resolve);
  }, [threads, queuedMessagesByThreadKey, outcomes, hiddenThreadKeys, sendGate, resolve]);
}
