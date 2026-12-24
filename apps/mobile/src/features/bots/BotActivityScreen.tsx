import type { StaticScreenProps } from "@react-navigation/native";
import type { BotActivityEntry } from "@t3tools/contracts/bot";
import { part, plural, useGT, useMessages } from "gt-react-native";
import { Pressable, View } from "react-native";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListSection } from "../../components/ui/ListSection";
import { useFormattingLocale } from "../../i18n/formattingLocale";
import { useNowMinuteMs } from "../../lib/clock";
import { cn } from "../../lib/cn";
import { useEnvironmentBots, type EnvironmentBot } from "../../state/bots";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { useMessageTimeFormatter } from "../threads/useMessageTimeFormatter";
import { BOT_RUN_OUTCOME_LABELS, BOT_RUN_TRIGGER_LABELS } from "./botCopy";
import { BotLoadState } from "./BotLoadState";
import { BotPage } from "./BotPage";
import { useOpenBotThread, type BotRouteParams } from "./botRoutes";

/** The profile counts the same page of runs, so both share one request. */
export const BOT_ACTIVITY_LIMIT = 200;

const activityAtom = (entry: EnvironmentBot) =>
  serverEnvironment.botActivity({
    environmentId: entry.environmentId,
    input: { botId: entry.bot.id, limit: BOT_ACTIVITY_LIMIT },
  });

export function BotActivityScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Activity`} refreshQuery={activityAtom}>
      {(entry) => <BotActivityBody entry={entry} />}
    </BotPage>
  );
}

const localDay = (iso: string) => {
  const date = new Date(iso);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
};

/** Runs by the local day they started, newest day first. */
function groupByDay(entries: ReadonlyArray<BotActivityEntry>) {
  const days = new Map<number, BotActivityEntry[]>();
  for (const entry of entries) {
    const day = localDay(entry.startedAt);
    days.set(day, [...(days.get(day) ?? []), entry]);
  }
  return [...days].sort(([left], [right]) => right - left);
}

function BotActivityBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const locale = useFormattingLocale();
  const nowMs = useNowMinuteMs();
  const activity = useEnvironmentQuery(activityAtom(props.entry));
  if (activity.error !== null || activity.data === null) {
    return <BotLoadState query={activity} />;
  }
  if (activity.data.entries.length === 0) {
    return (
      <EmptyState
        variant="plain"
        title={gt`Nothing yet`}
        detail={gt`Runs the bot does on its own, from routines or other bots, show up here.`}
      />
    );
  }
  const today = localDay(new Date(nowMs).toISOString());
  const yesterday = today - 24 * 60 * 60 * 1_000;
  const dayLabel = (day: number) =>
    day === today
      ? gt`Today`
      : day === yesterday
        ? gt`Yesterday`
        : new Intl.DateTimeFormat(locale, {
            weekday: "long",
            month: "long",
            day: "numeric",
          }).format(day);
  return groupByDay(activity.data.entries).map(([day, runs]) => (
    <ListSection key={day} title={dayLabel(day)}>
      {runs.map((run, index) => (
        <ActivityRow key={run.id} entry={props.entry} run={run} first={index === 0} />
      ))}
    </ListSection>
  ));
}

/** A run: what it did and what started it. A failed one opens the bot's chat to see why. */
function ActivityRow(props: {
  readonly entry: EnvironmentBot;
  readonly run: BotActivityEntry;
  readonly first: boolean;
}) {
  const gt = useGT();
  const m = useMessages();
  const formatTime = useMessageTimeFormatter();
  const bots = useEnvironmentBots();
  const openThread = useOpenBotThread();
  const { run } = props;
  const failed = run.outcome === "failed";
  const quiet = run.outcome === "stayed_quiet" || run.outcome === "skipped";
  const asker =
    run.fromBotId === null ? null : (bots.find((entry) => entry.bot.id === run.fromBotId) ?? null);
  const content = (
    <>
      <View className="flex-row items-baseline gap-2">
        <Text
          className={cn(
            "font-t3-medium text-base",
            failed ? "text-danger-foreground" : quiet ? "text-foreground-muted" : "text-foreground",
          )}
        >
          {run.skipCount === undefined
            ? m(BOT_RUN_OUTCOME_LABELS[run.outcome])
            : gt({
                context: "bot run outcome",
              })`${plural({ count: run.skipCount }, { one: part`Skipped ${{ count: run.skipCount }} time`, other: part`Skipped ${{ count: run.skipCount }} times` })}`}
        </Text>
        <Text className="min-w-0 flex-1 text-sm text-foreground-muted" numberOfLines={1}>
          {/* An action on a session is the bot's own doing; nothing woke it. */}
          {run.outcome === "acted"
            ? null
            : asker !== null
              ? asker.bot.name
              : run.fromRemoteBot !== undefined
                ? `${run.fromRemoteBot.name} (${run.fromRemoteBot.machine})`
                : m(BOT_RUN_TRIGGER_LABELS[run.trigger])}
        </Text>
        <Text className="text-xs tabular-nums text-foreground-muted">
          {run.skipCount !== undefined && run.finishedAt !== null
            ? `${formatTime(run.startedAt)} - ${formatTime(run.finishedAt)}`
            : formatTime(run.startedAt)}
        </Text>
        {failed ? (
          <SymbolView
            name="chevron.right"
            size={12}
            tintColorClassName="accent-foreground-muted"
            type="monochrome"
          />
        ) : null}
      </View>
      {run.reason ? <Text className="text-sm text-foreground-secondary">{run.reason}</Text> : null}
    </>
  );
  const className = cn("gap-1 px-4 py-3", !props.first && "border-t border-border-subtle");
  if (!failed) return <View className={className}>{content}</View>;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityHint={gt`Opens the bot's chat.`}
      onPress={() =>
        openThread({ environmentId: props.entry.environmentId, threadId: props.entry.bot.threadId })
      }
      android_ripple={{ color: "rgba(127,127,127,0.15)" }}
      className={className}
    >
      {content}
    </Pressable>
  );
}
