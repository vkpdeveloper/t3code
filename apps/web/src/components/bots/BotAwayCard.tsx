import { useAtomValue } from "@effect/atom-react";
import {
  type BotAwayGroup,
  type BotAwaySummary,
  botAwayItemKey,
  botAwaySince,
  botAwaySummary,
} from "@t3tools/client-runtime/bots";
import { scopedThreadKey, scopeThreadRef } from "@t3tools/client-runtime/environment";
import { Link } from "@tanstack/react-router";
import { T, useGT } from "gt-react";
import { XIcon } from "lucide-react";
import { Atom } from "effect/reactivity";
import { useState } from "react";

import { useNowMinute } from "../../hooks/useNowMinute";
import { type EnvironmentBot, environmentBotsAtom } from "../../state/bots";
import { useQuietThreadShell } from "../../state/entities";
import { useEnvironmentQueryData } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { environmentThreadShells } from "../../state/threads";
import { buildThreadRouteParams } from "../../threadRoutes";
import { useUiStateStore } from "../../uiStateStore";
import { resolveThreadLastVisitedAt } from "../Sidebar.logic";
import { Button } from "../ui/button";

// Each of the bot's sessions with its shell, null where this client cannot see it.
const botSessionShellsAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const entry = get(environmentBotsAtom).find(
      (candidate) => `${candidate.environmentId}:${candidate.bot.id}` === key,
    );
    if (entry === undefined) return [];
    return (entry.bot.sessions ?? []).map((session) => ({
      session,
      shell: get(
        environmentThreadShells.quietThreadShellAtom({
          environmentId: session.environmentId ?? entry.environmentId,
          threadId: session.threadId,
        }),
      ),
    }));
  }).pipe(Atom.withLabel(`web-bot-session-shells:${key}`)),
);

/**
 * What the bot did while the user was away from its chat, read once as the chat opens. Goes on
 * Dismiss and once the user writes; the next open starts a new period from that visit.
 */
export function BotAwayCard({ entry }: { readonly entry: EnvironmentBot }) {
  const ref = scopeThreadRef(entry.environmentId, entry.bot.threadId);
  const key = scopedThreadKey(ref);
  const shell = useQuietThreadShell(ref);
  const localLastVisitedAt = useUiStateStore((state) => state.threadLastVisitedAtById[key]);
  const nowMs = Date.parse(`${useNowMinute()}Z`);
  const [away, setAway] = useState<{ readonly key: string; readonly sinceMs: number | null }>();
  const [dismissed, setDismissed] = useState(false);
  // Taken from the first shell seen, before this visit moves the watermark.
  if (shell !== null && away?.key !== key) {
    setAway({
      key,
      sinceMs: botAwaySince({
        lastVisitedAt: resolveThreadLastVisitedAt(shell.lastVisitedAt, localLastVisitedAt),
        lastUserMessageAt: shell.latestUserAuthoredMessageAt,
        nowMs,
      }),
    });
    setDismissed(false);
  }
  const sinceMs = away?.key === key ? away.sinceMs : null;
  const wroteSince =
    sinceMs !== null &&
    shell?.latestUserAuthoredMessageAt != null &&
    Date.parse(shell.latestUserAuthoredMessageAt) > sinceMs;
  const open = sinceMs !== null && !dismissed && !wroteSince;
  const sessions = useAtomValue(botSessionShellsAtom(`${entry.environmentId}:${entry.bot.id}`));
  const activity = useEnvironmentQueryData(
    open
      ? serverEnvironment.botActivity({
          environmentId: entry.environmentId,
          input: { botId: entry.bot.id, limit: 50 },
        })
      : null,
  );
  if (!open || activity === null) return null;
  const summary = botAwaySummary({
    sinceMs,
    sessions,
    activity: activity.entries,
    recentRuns: entry.bot.recentRuns,
  });
  if (summary === null) return null;
  return <BotAwayCardView entry={entry} summary={summary} onDismiss={() => setDismissed(true)} />;
}

function BotAwayCardView(props: {
  readonly entry: EnvironmentBot;
  readonly summary: BotAwaySummary;
  readonly onDismiss: () => void;
}) {
  const gt = useGT();
  const { summary } = props;
  const groups: ReadonlyArray<readonly [string, BotAwayGroup]> = [
    [gt({ context: "sessions a bot started or watches" })`Waiting on you`, summary.waiting],
    [gt({ context: "sessions a bot started or watches" })`Failed`, summary.failed],
    [gt({ context: "sessions a bot started or watches" })`Stuck`, summary.stuck],
    [gt({ context: "sessions a bot started or watches" })`Finished`, summary.finished],
    [gt({ context: "approvals and questions a bot answered" })`Answered for you`, summary.answered],
    [gt({ context: "secrets a bot handed to sessions" })`Gave secrets`, summary.secrets],
    [gt({ context: "messages a bot sent to sessions" })`Sent follow-ups`, summary.followUps],
  ];
  return (
    <div className="chat-content-lane pb-5">
      <section
        className="max-w-[85%] rounded-2xl bg-foreground/[0.07] py-2 ps-3.5 pe-1.5 dark:bg-foreground/[0.11]"
        data-bot-away-card=""
      >
        <div className="flex items-center justify-between gap-2">
          <h3 className="font-medium text-sm">
            <T>While you were away</T>
          </h3>
          <Button
            size="icon-xs"
            variant="ghost-muted"
            aria-label={gt`Dismiss`}
            onClick={props.onDismiss}
          >
            <XIcon />
          </Button>
        </div>
        <ul className="space-y-0.5 pe-2 pb-0.5 text-sm">
          {groups.map(([label, group]) =>
            group.count === 0 ? null : (
              <li key={label} className="flex min-w-0 items-baseline gap-1.5">
                <span className="shrink-0 text-muted-foreground">{label}</span>
                <span className="shrink-0 font-medium tabular-nums">{group.count}</span>
                <AwayItems entry={props.entry} group={group} />
              </li>
            ),
          )}
        </ul>
      </section>
    </div>
  );
}

function AwayItems(props: { readonly entry: EnvironmentBot; readonly group: BotAwayGroup }) {
  return (
    <span className="min-w-0 truncate">
      {props.group.items.map((item, index) => (
        <span key={botAwayItemKey(item)}>
          {index > 0 ? ", " : null}
          {item.threadId === null ? (
            item.title
          ) : (
            <Link
              to="/$environmentId/$threadId"
              params={buildThreadRouteParams(
                scopeThreadRef(item.environmentId ?? props.entry.environmentId, item.threadId),
              )}
              className="hover:underline"
            >
              {item.title}
            </Link>
          )}
        </span>
      ))}
      {props.group.more > 0 ? (
        <span className="text-muted-foreground"> +{props.group.more}</span>
      ) : null}
    </span>
  );
}
