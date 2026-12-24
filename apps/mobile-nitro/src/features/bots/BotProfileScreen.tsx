import { useAtomValue } from "@effect/atom-react";
import { botRoutines, nextBotRoutine } from "@t3tools/client-runtime/bot-routines";
import { botPetCareMotion } from "@t3tools/client-runtime/bots";
import { formatRelativeTimeLabel } from "@t3tools/client-runtime/relative-time";
import type { BotArtifactEntry } from "@t3tools/contracts/bot";
import { BOT_PET_FRAMES_PER_STATE, botPetMotionLabel } from "@t3tools/contracts/botPets";
import { msg, part, plural } from "gt-i18n";
import { useState } from "react";
import { Platform } from "nitro-ui-core";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useFormattingLocale, useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams, DetailRoutes } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { botSecretEnvironment } from "../../state/botSecrets.ts";
import { botStatuses } from "../../state/botStatus.ts";
import { useEnvironmentQuery } from "../../state/query.ts";
import { serverEnvironment } from "../../state/server.ts";
import { environmentThreadDetails } from "../../state/threads.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { BOT_ACTIVITY_LIMIT } from "./BotActivityScreen.tsx";
import { BotControlButtons } from "./BotControlButtons.tsx";
import { botFileName } from "./BotFilesScreen.tsx";
import { OkCard } from "./BotOkCard.tsx";
import { useBotOkCards } from "./botOkCards.ts";
import { BotPage } from "./BotPage.tsx";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { BotPetJobs } from "./BotPetJobs.tsx";
import {
  botEntryKey,
  botThreadRef,
  useBotPresence,
  useBotScreenActive,
  useBotStatusText,
} from "./botPresence.ts";
import { botChatTarget, type BotPageName, useOpenBotPage, usePushBotThread } from "./botRoutes.ts";
import { upcomingTime } from "./chatTime.ts";
import { useBotPet } from "./petSprites.ts";
import { PET_FRAME_MS } from "./petTicker.ts";

const MOTION_ITEM = "motion:";
/** From this share of its day's runs on, the profile counts them. */
const RUNS_CLOSE_TO_LIMIT = 0.8;
const DAY_MS = 24 * 60 * 60 * 1_000;

/** A bot's own page: its pet, how it is doing, and everything it keeps. */
export function BotProfileScreen() {
  return (
    <BotPage params={useRoute().params as BotRouteParams} title={(entry) => entry.bot.name}>
      {(entry) => <BotProfileBody entry={entry} />}
    </BotPage>
  );
}

function BotProfileBody(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const openChat = useOpenChatFromProfile(entry);
  return (
    <>
      <BotNeedsYouSection entry={entry} />
      <BotProfileHero entry={entry} />
      <BotPetJobs environmentId={entry.environmentId} petId={entry.bot.pet} />
      <BotQuickActions entry={entry} openChat={openChat} />
      <BotProfileRows entry={entry} />
    </>
  );
}

/** Opens the bot's chat, or goes back to it when this profile was opened from there. */
function useOpenChatFromProfile(entry: EnvironmentBot) {
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const routeKey = useRoute().key;
  const pushThread = usePushBotThread();
  return () => {
    const { routes } = navigation.getState();
    const below = routes[routes.findIndex((route) => route.key === routeKey) - 1];
    const params =
      below?.name === "Thread" ? (below.params as DetailRoutes["Thread"] | undefined) : undefined;
    if (params?.environmentId === entry.environmentId && params.threadId === entry.bot.threadId) {
      navigation.goBack();
      return;
    }
    pushThread(botChatTarget(entry));
  };
}

/** What "Needs you" is about: its cards, answered here, and its sessions waiting on the user. */
function BotNeedsYouSection(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const { bot, environmentId } = entry;
  const m = useMessages();
  const theme = useTheme();
  const pushThread = usePushBotThread();
  // Older servers do not count its waiting cards, so its chat is asked instead.
  const cards = useBotOkCards(environmentId, bot.pendingOks === 0 ? null : bot.threadId).filter(
    (card) => card.status === "pending",
  );
  const waiting = useAtomValue(botStatuses.sessionStatesAtom(botEntryKey(entry))).filter(
    (session) => session.status === "needs-input",
  );
  return (
    <>
      {cards.map((card) => (
        <OkCard
          key={card.id}
          card={card}
          environmentId={environmentId}
          threadRef={botThreadRef(entry)}
          fullWidth
        />
      ))}
      {waiting.length === 0 ? null : (
        <GroupedSection title={m(msg({ context: "status of a bot" })`Needs you`)}>
          {waiting.map(({ ref, title }) => (
            <GroupedRow
              key={`${ref.environmentId}:${ref.threadId}`}
              icon="exclamationmark.circle"
              iconColor={theme.warning}
              title={title}
              chevron
              onPress={() => pushThread({ ...ref, title })}
            />
          ))}
        </GroupedSection>
      )}
    </>
  );
}

function BotProfileHero(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const active = useBotScreenActive();
  const { state, reacting, statusLine, celebrating } = useBotPresence(entry);
  const status = useBotStatusText(entry, statusLine, true);
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const { dailyRunCap: cap, runsToday: runs } = entry.bot;
  // A tap or a motion from its menu plays over the live state once, then the pet goes back to it.
  const [played, setPlayed] = useState<{ readonly state: string; readonly key: number } | null>(
    null,
  );
  const play = (next: string) => {
    const key = (played?.key ?? 0) + 1;
    setPlayed({ state: next, key });
    setTimeout(
      () => setPlayed((current) => (current?.key === key ? null : current)),
      PET_FRAME_MS * (BOT_PET_FRAMES_PER_STATE + 2),
    );
  };
  return (
    <View
      layout={{
        alignItems: "center",
        gap: 12,
        paddingLeft: rem(1),
        paddingRight: rem(1),
        paddingTop: rem(1.5),
        paddingBottom: rem(1.25),
      }}
      style={{ background: theme.groupedCard, cornerRadius: Platform.OS === "android" ? 28 : 24 }}
    >
      <View>
        <BotPetAvatar
          pet={pet}
          state={played?.state ?? state}
          size={112}
          motion={active ? "auto" : "still"}
          loop={played === null && reacting}
          once={played !== null}
          replayKey={played?.key ?? 0}
          confetti={active && played === null && celebrating}
        />
        <MenuOverlay
          items={[
            {
              id: "feed",
              title: m(msg({ context: "give a bot's pet a treat" })`Feed`),
              systemImage: "fork.knife",
              group: "",
              on: false,
            },
            {
              id: "pet",
              title: m(msg({ context: "stroke a bot's pet" })`Pet`),
              systemImage: "heart",
              group: "",
              on: false,
            },
            ...pet.learned.map((motion) => ({
              id: `${MOTION_ITEM}${motion}`,
              title: botPetMotionLabel(motion),
              systemImage: "play",
              group: "motions",
              on: false,
            })),
          ]}
          accessibilityTitle={m(msg`Say hello to ${{ name: entry.bot.name }}`)}
          onPress={() => play("greeting")}
          onSelect={(id) => {
            if (id === "feed" || id === "pet") play(botPetCareMotion(id, pet));
            else if (id.startsWith(MOTION_ITEM)) play(id.slice(MOTION_ITEM.length));
          }}
        />
      </View>
      <View layout={{ alignSelf: "stretch", alignItems: "center", gap: 2 }}>
        <Text
          fontSize={size("title")}
          fontWeight="bold"
          color={theme.foreground}
          textAlign="center"
          numberOfLines={2}
        >
          {entry.bot.name}
        </Text>
        <Text fontSize={size("footnote")} color={theme.muted} textAlign="center" numberOfLines={2}>
          {status}
        </Text>
        {cap !== null && runs !== undefined && runs >= cap * RUNS_CLOSE_TO_LIMIT ? (
          <Text
            fontSize={size("footnote")}
            color={runs >= cap ? theme.warning : theme.muted}
            textAlign="center"
            numberOfLines={0}
          >
            {m(msg`${{ count: runs }} of ${{ limit: cap }} runs today`)}
          </Text>
        ) : null}
      </View>
    </View>
  );
}

function BotQuickActions(props: { readonly entry: EnvironmentBot; readonly openChat: () => void }) {
  const { entry } = props;
  const m = useMessages();
  return (
    <View layout={{ gap: 8 }}>
      <Button
        label={m(msg({ context: "button that opens a bot's chat" })`Chat`)}
        icon="text.bubble"
        tone="primary"
        fullWidth
        onPress={props.openChat}
      />
      <BotControlButtons entry={entry} />
    </View>
  );
}

function BotProfileRows(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const m = useMessages();
  const theme = useTheme();
  const openPage = useOpenBotPage();
  const { bot } = entry;
  const locale = useFormattingLocale();
  const nowMs = useNowMinuteMs();
  const target = { environmentId: entry.environmentId, input: { botId: bot.id } };
  const memory = useEnvironmentQuery(serverEnvironment.botMemory(target));
  const artifacts = useEnvironmentQuery(serverEnvironment.botArtifacts(target));
  const skills = useEnvironmentQuery(serverEnvironment.botSkills(target));
  const activity = useEnvironmentQuery(
    serverEnvironment.botActivity({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, limit: BOT_ACTIVITY_LIMIT },
    }),
  );
  const tasks = useEnvironmentQuery(
    serverEnvironment.scheduledTasksLive({ environmentId: entry.environmentId, input: {} }),
  );
  const secrets = useEnvironmentQuery(botSecretEnvironment.list(target));
  const subagentCount =
    useAtomValue(environmentThreadDetails.quietThreadAtom(botThreadRef(entry)))?.projection
      .subagents.length ?? 0;
  const sessions = useAtomValue(botStatuses.sessionStatesAtom(botEntryKey(entry)));
  const waitingCount = sessions.filter((session) => session.status === "needs-input").length;
  const workingCount = sessions.filter((session) => session.status === "working").length;
  const nextRun =
    tasks.data === null
      ? null
      : (nextBotRoutine(botRoutines(tasks.data.tasks, bot.threadId))?.nextRunAt ?? null);
  const lastRun = activity.data?.entries[0];
  const failedCount = (activity.data?.entries ?? []).filter(
    (run) => run.outcome === "failed" && nowMs - Date.parse(run.startedAt) < DAY_MS,
  ).length;
  const newestFile = artifacts.data?.entries
    .filter((file) => file.kind === "file")
    .reduce<BotArtifactEntry | null>(
      (newest, file) =>
        newest === null || (file.modifiedAt ?? "") > (newest.modifiedAt ?? "") ? file : newest,
      null,
    );
  const count = (total: number | undefined) =>
    total === undefined || total === 0 ? undefined : String(total);
  const rows: ReadonlyArray<{
    readonly page: BotPageName;
    readonly icon: string;
    readonly title: string;
    /** What is next, last or waiting there; how many where that says more. */
    readonly detail: string | undefined;
  }> = [
    {
      page: "BotRoutines",
      icon: "alarm",
      title: m(msg("Routines")),
      detail:
        nextRun === null
          ? undefined
          : m(msg`Next: ${{ time: upcomingTime(locale, new Date(nextRun), nowMs) }}`),
    },
    {
      page: "BotActivity",
      icon: "clock",
      title: m(msg("Activity")),
      detail:
        failedCount > 0
          ? m(msg`${{ count: failedCount }} failed`)
          : lastRun === undefined
            ? undefined
            : m(msg`Last: ${{ time: formatRelativeTimeLabel(lastRun.startedAt, m, nowMs) }}`),
    },
    {
      page: "BotSessions",
      icon: "terminal",
      title: m(msg("Sessions")),
      detail:
        waitingCount > 0
          ? m(
              msg`${plural(
                { count: waitingCount },
                {
                  one: part`${{ count: waitingCount }} needs you`,
                  other: part`${{ count: waitingCount }} need you`,
                },
              )}`,
            )
          : workingCount > 0
            ? m(msg`${{ count: workingCount }} working`)
            : count(sessions.length + subagentCount),
    },
    {
      page: "BotFiles",
      icon: "folder",
      title: m(msg("Files")),
      detail: newestFile == null ? undefined : botFileName(newestFile),
    },
    {
      page: "BotMemory",
      icon: "brain",
      title: m(msg("Memory")),
      detail: count(memory.data?.notes.length),
    },
    {
      page: "BotSkills",
      icon: "cube",
      title: m(msg("Skills")),
      detail: count(skills.data?.skills.length),
    },
    {
      page: "BotSecrets",
      icon: "key",
      title: m(msg("Secrets")),
      detail: count(secrets.data?.secrets.length),
    },
  ];
  return (
    <>
      <GroupedSection>
        {rows.map((row) => (
          <GroupedRow
            key={row.page}
            icon={row.icon}
            iconColor={theme.muted}
            title={row.title}
            {...(row.detail === undefined ? {} : { detail: row.detail })}
            chevron
            onPress={() => openPage(row.page, entry)}
          />
        ))}
      </GroupedSection>
      <GroupedSection>
        <GroupedRow
          icon="gearshape"
          iconColor={theme.muted}
          title={m(msg("Settings"))}
          chevron
          onPress={() => openPage("BotSettings", entry)}
        />
      </GroupedSection>
    </>
  );
}
