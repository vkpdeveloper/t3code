import type { BotActivityEntry } from "@t3tools/contracts/bot";
import { createMessageTimeFormatter } from "@t3tools/shared/messageTimestamp";
import { msg, part, plural } from "gt-i18n";
import { Fragment, useMemo } from "react";
import { Platform } from "nitro-ui-core";
import { useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useFormattingLocale, useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams } from "../../routes.ts";
import { type EnvironmentBot, useEnvironmentBots } from "../../state/bots.ts";
import { useEnvironmentQuery } from "../../state/query.ts";
import { serverEnvironment } from "../../state/server.ts";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { BOT_RUN_OUTCOME_LABELS, BOT_RUN_TRIGGER_LABELS } from "./botCopy.ts";
import { BotLoadState } from "./BotLoadState.tsx";
import { BotPage } from "./BotPage.tsx";
import { BotProfilePageList, CARD_ROW_LAYOUT, CardRow } from "./BotProfilePageList.tsx";
import { botChatTarget, usePushBotThread } from "./botRoutes.ts";

/** The profile counts the same page of runs, so both share one request. */
export const BOT_ACTIVITY_LIMIT = 200;

export function BotActivityScreen() {
  const m = useMessages();
  return (
    <BotPage params={useRoute().params as BotRouteParams} title={() => m(msg("Activity"))} scrolls>
      {(entry) => <BotActivityBody entry={entry} />}
    </BotPage>
  );
}

const localDay = (at: string | number) => {
  const date = new Date(at);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
};

/** Runs by the local day they started, newest day first. */
function groupByDay(entries: ReadonlyArray<BotActivityEntry>) {
  const days = new Map<number, BotActivityEntry[]>();
  for (const entry of entries) {
    const day = localDay(entry.startedAt);
    const runs = days.get(day);
    if (runs === undefined) days.set(day, [entry]);
    else runs.push(entry);
  }
  return [...days].sort(([left], [right]) => right - left);
}

function BotActivityBody(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const m = useMessages();
  const locale = useFormattingLocale();
  const nowMs = useNowMinuteMs();
  const activityAtom = serverEnvironment.botActivity({
    environmentId: entry.environmentId,
    input: { botId: entry.bot.id, limit: BOT_ACTIVITY_LIMIT },
  });
  const activity = useEnvironmentQuery(activityAtom);
  const dayFormat = useMemo(
    () => new Intl.DateTimeFormat(locale, { weekday: "long", month: "long", day: "numeric" }),
    [locale],
  );
  const formatTime = useMemo(() => createMessageTimeFormatter(undefined, locale), [locale]);
  const today = localDay(nowMs);
  const yesterday = today - 24 * 60 * 60 * 1_000;
  const dayLabel = (day: number) =>
    day === today
      ? m(msg("Today"))
      : day === yesterday
        ? m(msg("Yesterday"))
        : dayFormat.format(day);
  return (
    <BotProfilePageList query={activityAtom} gap={0}>
      {activity.error !== null || activity.data === null ? (
        <BotLoadState key="load" query={activity} />
      ) : activity.data.entries.length === 0 ? (
        <ListMessage
          key="empty"
          icon="clock"
          title={m(msg("Nothing yet"))}
          detail={m(
            msg("Runs the bot does on its own, from routines or other bots, show up here."),
          )}
        />
      ) : (
        // A cell for each run: a busy day can hold all of them.
        groupByDay(activity.data.entries).map(([day, runs], dayIndex) => (
          <Fragment key={day}>
            <DayTitle first={dayIndex === 0}>{dayLabel(day)}</DayTitle>
            {runs.map((run, index) => (
              <CardRow key={run.id} first={index === 0} last={index === runs.length - 1}>
                <ActivityRow entry={entry} run={run} formatTime={(at) => formatTime(at, nowMs)} />
              </CardRow>
            ))}
          </Fragment>
        ))
      )}
    </BotProfilePageList>
  );
}

function DayTitle(props: { readonly first: boolean; readonly children: string }) {
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <Text
      fontSize={size("footnote")}
      fontWeight="medium"
      color={theme.muted}
      layout={{
        paddingLeft: Platform.OS === "android" ? 16 : rem(0.5),
        paddingTop: props.first ? 0 : rem(1.25),
        paddingBottom: rem(0.5),
      }}
    >
      {props.children}
    </Text>
  );
}

/** A run: what it did and what started it. A failed one opens the bot's chat to see why. */
function ActivityRow(props: {
  readonly entry: EnvironmentBot;
  readonly run: BotActivityEntry;
  readonly formatTime: (at: string) => string;
}) {
  const { entry, run, formatTime } = props;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const bots = useEnvironmentBots();
  const openThread = usePushBotThread();
  const failed = run.outcome === "failed";
  const quiet = run.outcome === "stayed_quiet" || run.outcome === "skipped";
  const asker =
    run.fromBotId === null
      ? null
      : (bots.find((candidate) => candidate.bot.id === run.fromBotId) ?? null);
  // An action on a session is the bot's own doing; nothing woke it.
  const startedBy =
    run.outcome === "acted"
      ? ""
      : asker !== null
        ? asker.bot.name
        : run.fromRemoteBot !== undefined
          ? `${run.fromRemoteBot.name} (${run.fromRemoteBot.machine})`
          : m(BOT_RUN_TRIGGER_LABELS[run.trigger]);
  const startedAt = formatTime(run.startedAt);
  const content = (
    <>
      <View layout={{ flexDirection: "row", alignItems: "baseline", gap: 8 }}>
        <Text
          fontSize={size("body")}
          fontWeight="medium"
          color={failed ? theme.danger : quiet ? theme.muted : theme.foreground}
        >
          {run.skipCount === undefined
            ? m(BOT_RUN_OUTCOME_LABELS[run.outcome])
            : m(
                msg({
                  context: "bot run outcome",
                })`${plural({ count: run.skipCount }, { one: part`Skipped ${{ count: run.skipCount }} time`, other: part`Skipped ${{ count: run.skipCount }} times` })}`,
              )}
        </Text>
        <Text
          fontSize={size("footnote")}
          color={theme.muted}
          numberOfLines={1}
          ellipsizeMode="tail"
          layout={{ flex: 1, minWidth: 0 }}
        >
          {startedBy}
        </Text>
        <Text fontSize={size("caption")} color={theme.muted} numberOfLines={1}>
          {run.skipCount !== undefined && run.finishedAt !== null
            ? `${startedAt} - ${formatTime(run.finishedAt)}`
            : startedAt}
        </Text>
        {failed ? <Icon name="chevron.right" size={12} color={theme.chevron} /> : null}
      </View>
      {run.reason ? (
        <Text fontSize={size("footnote")} color={theme.secondary} numberOfLines={0}>
          {run.reason}
        </Text>
      ) : null}
    </>
  );
  if (!failed) return <View layout={CARD_ROW_LAYOUT}>{content}</View>;
  return (
    <Pressable onPress={() => openThread(botChatTarget(entry))} layout={CARD_ROW_LAYOUT}>
      {content}
    </Pressable>
  );
}
