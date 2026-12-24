import { useAtomValue } from "@effect/atom-react";
import {
  type BotMentionCandidate,
  botMentionCandidates,
  botTagRequest,
  type BotTagPlan,
} from "@t3tools/client-runtime/bot-mentions";
import type { BotThreadNotesResult } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import * as Option from "effect/Option";

import { serverEnvironment } from "./server";
import { useEnvironmentBots } from "./bots";
import { useEnvironmentIdentities } from "./environments";

const NO_NOTES: BotThreadNotesResult = { notes: [], watchers: [] };
const noNotesAtom = Atom.make(AsyncResult.success(NO_NOTES));
const noLinkedAtom = Atom.make(AsyncResult.success({ machines: [] }));

/** Bot notes and linked machines' watchers in a thread; none while `threadRef` is null. */
export function useBotThreadNotes(threadRef: ScopedThreadRef | null): BotThreadNotesResult {
  const result = useAtomValue(
    threadRef === null
      ? noNotesAtom
      : serverEnvironment.botThreadNotes({
          environmentId: threadRef.environmentId,
          input: { threadId: threadRef.threadId },
        }),
  );
  return Option.getOrElse(AsyncResult.value(result), () => NO_NOTES);
}

/**
 * The bots the composer of `threadRef` can tag. Linked machines' bots are asked for only while
 * `active`, as listing them calls each machine.
 */
export function useBotMentionCandidates(
  threadRef: ScopedThreadRef | null,
  active: boolean,
): ReadonlyArray<BotMentionCandidate> {
  const bots = useEnvironmentBots();
  const identities = useEnvironmentIdentities();
  const linked = useAtomValue(
    threadRef === null || !active
      ? noLinkedAtom
      : serverEnvironment.linkedBots({ environmentId: threadRef.environmentId, input: {} }),
  );
  if (threadRef === null) return [];
  const labels = new Map(identities.map((identity) => [identity.environmentId, identity.label]));
  const environmentIds = [...new Set(bots.map((entry) => entry.environmentId))];
  return botMentionCandidates({
    threadEnvironmentId: threadRef.environmentId,
    threadId: threadRef.threadId,
    connected: environmentIds.map((environmentId) => ({
      environmentId,
      machine: labels.get(environmentId) ?? environmentId,
      bots: bots.filter((entry) => entry.environmentId === environmentId).map(({ bot }) => bot),
    })),
    linked: Option.match(AsyncResult.value(linked), {
      onNone: () => [],
      onSome: (value) => value.machines,
    }),
  });
}

/** The tag requests a sent message makes, one per tagged bot, each to the server that carries it. */
export function botTagRequests(plan: BotTagPlan, threadRef: ScopedThreadRef) {
  return plan.bots.map((bot) =>
    botTagRequest({
      bot,
      threadEnvironmentId: threadRef.environmentId,
      threadId: threadRef.threadId,
      text: plan.text,
    }),
  );
}
