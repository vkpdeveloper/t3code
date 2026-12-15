import type { RelayAgentAwarenessPhase } from "@t3tools/contracts/relay";
import { getLocale, msg, part, plural } from "gt-react-native";

import { m } from "../../i18n/messages";

/**
 * Native code picks a plural form with ICU, so a count message goes over once per plural category
 * of the language: rendered at a count in that category, with the number swapped for `{count}`.
 */
function countForms(locale: string, format: (count: number) => string) {
  const rules = new Intl.PluralRules(locale);
  const forms: Record<string, string> = {};
  for (let count = 0; count <= 100; count++) {
    const category = rules.select(count);
    forms[category] ??= format(count).replace(String(count), "{count}");
  }
  return forms;
}

/** What agent notifications say; native code shows it while JS is not running. */
export function agentActivityCopy() {
  const locale = getLocale();
  return {
    locale,
    alertChannel: m(msg("Agent alerts")),
    activityChannel: m(msg("Ongoing agent activity")),
    title: m(msg("Agent activity")),
    active: m(msg({ context: "thread list section" })`Active`),
    open: m(msg({ context: "verb, opens a thread" })`Open`),
    dismiss: m(msg("Dismiss")),
    allFinished: m(msg("All finished")),
    statuses: {
      starting: m(msg({ context: "agent status" })`Connecting`),
      running: m(msg({ context: "agent status" })`Working`),
      waiting_for_approval: m(msg({ context: "agent waits for an approval" })`Approval`),
      waiting_for_input: m(msg({ context: "agent waits for user input" })`Input`),
      stale: m(msg({ context: "agent status" })`Waiting`),
      completed: m(msg({ context: "agent work status" })`Done`),
      failed: m(msg({ context: "agent work status" })`Failed`),
    } satisfies Record<RelayAgentAwarenessPhase, string>,
    // The Live Update chip, and for a request the button that answers it.
    chips: {
      starting: m(msg({ context: "agent status" })`Working`),
      running: m(msg({ context: "agent status" })`Working`),
      waiting_for_approval: m(msg("Approve")),
      waiting_for_input: m(msg({ context: "verb, answers an agent's question" })`Answer`),
      stale: m(msg({ context: "agent status" })`Waiting`),
      completed: m(msg({ context: "agent work status" })`Done`),
      failed: m(msg({ context: "agent work status" })`Failed`),
    } satisfies Record<RelayAgentAwarenessPhase, string>,
    // A bot's alert about a session that has not finished names its state.
    headings: {
      starting: m(msg({ context: "what a session a bot started is doing" })`Starting`),
      running: m(msg({ context: "agent status" })`Working`),
      waiting_for_approval: m(msg("Approval needed")),
      waiting_for_input: m(msg("Question for you")),
      stale: m(msg("Waiting for an update")),
    } satisfies Record<Exclude<RelayAgentAwarenessPhase, "completed" | "failed">, string>,
    counts: {
      needYou: countForms(locale, (count) =>
        m(
          msg`${plural(
            { count },
            { one: part`${{ count }} needs you`, other: part`${{ count }} need you` },
          )}`,
        ),
      ),
      working: countForms(locale, (count) => m(msg`${{ count }} working`)),
      failed: countForms(locale, (count) => m(msg`${{ count }} failed`)),
      finishedFailed: countForms(locale, (count) => m(msg`Finished, ${{ count }} failed`)),
      active: countForms(locale, (count) =>
        m(
          msg({ context: "number of agents working" })`${plural(
            { count },
            { one: part`${{ count }} active`, other: part`${{ count }} active` },
          )}`,
        ),
      ),
      threads: countForms(locale, (count) =>
        m(
          msg`${plural(
            { count },
            { one: part`${{ count }} thread`, other: part`${{ count }} threads` },
          )}`,
        ),
      ),
      live: countForms(locale, (count) =>
        m(
          msg({
            context: "agents working, on a status chip with room for about 7 characters",
          })`${plural(
            { count },
            { one: part`${{ count }} live`, other: part`${{ count }} live` },
          )}`,
        ),
      ),
    },
  };
}
