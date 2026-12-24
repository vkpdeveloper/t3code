import { useAtomValue } from "@effect/atom-react";
import { type StaticScreenProps, useNavigation, useRoute } from "@react-navigation/native";
import { botRoutines, nextBotRoutine } from "@t3tools/client-runtime/bot-routines";
import { botPetCareMotion } from "@t3tools/client-runtime/bots";
import { formatRelativeTimeLabel } from "@t3tools/client-runtime/relative-time";
import type { BotArtifactEntry } from "@t3tools/contracts/bot";
import { BOT_PET_FRAMES_PER_STATE, botPetMotionLabel } from "@t3tools/contracts/botPets";
import { part, plural, useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { Pressable, View } from "react-native";

import { SymbolView, type AppSymbolName } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { ListRow } from "../../components/ui/ListRow";
import { LIST_SECTION_RADIUS, ListSection } from "../../components/ui/ListSection";
import { Menu } from "../../components/ui/Menu";
import { useFormattingLocale } from "../../i18n/formattingLocale";
import { useNowMinuteMs } from "../../lib/clock";
import { cn } from "../../lib/cn";
import { environmentBotKey, type EnvironmentBot } from "../../state/bots";
import { botSecretEnvironment } from "../../state/botSecrets";
import { botStatuses } from "../../state/botStatus";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { useQuietThreadStructure } from "../../state/use-thread-detail";
import { BOT_ACTIVITY_LIMIT } from "./BotActivityScreen";
import { botFileName } from "./BotFilesScreen";
import { BotMuteButton } from "./BotMuteButton";
import { BotOkCardBox, useBotOkCards } from "./BotOkCards";
import { BotPage } from "./BotPage";
import { BotPauseButton } from "./BotPauseButton";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotPetJobs } from "./BotPetJobs";
import { useBotLive, useBotPresence, useBotStatusText } from "./botPresence";
import {
  useDrillIntoBotThread,
  useOpenBotPage,
  useOpenBotThread,
  type BotPage as BotPageName,
  type BotRouteParams,
} from "./botRoutes";
import { useBotScreenActive } from "./BotsStrip";
import { formatUpcomingTime } from "./botTime";
import { useBotPet } from "./petSprites";
import { PET_FRAME_MS } from "./petTicker";

const MOTION_ITEM = "motion:";
/** From this share of its day's runs on, the profile counts them. */
const RUNS_CLOSE_TO_LIMIT = 0.8;
const DAY_MS = 24 * 60 * 60 * 1_000;

/** A bot's own page: its pet, how it is doing, and everything it keeps. */
export function BotProfileScreen(props: StaticScreenProps<BotRouteParams>) {
  return (
    <BotPage params={props.route.params} title={(entry) => entry.bot.name}>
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
  const navigation = useNavigation();
  const routeKey = useRoute().key;
  const openThread = useOpenBotThread();
  return () => {
    const routes = navigation.getState()?.routes ?? [];
    const below = routes[routes.findIndex((route) => route.key === routeKey) - 1];
    const params =
      below?.name === "Thread"
        ? (below.params as ReactNavigation.RootParamList["Thread"])
        : undefined;
    if (params?.environmentId === entry.environmentId && params.threadId === entry.bot.threadId) {
      navigation.goBack();
      return;
    }
    openThread({ environmentId: entry.environmentId, threadId: entry.bot.threadId });
  };
}

/** What "Needs you" is about: its cards, answered here, and its sessions waiting on the user. */
function BotNeedsYouSection(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { bot, environmentId } = props.entry;
  const openThread = useDrillIntoBotThread();
  // Older servers do not count its waiting cards, so its chat is asked instead.
  const cards = useBotOkCards(environmentId, bot.pendingOks === 0 ? null : bot.threadId).filter(
    (card) => card.status === "pending",
  );
  const waiting = useAtomValue(
    botStatuses.sessionStatesAtom(environmentBotKey(environmentId, bot.id)),
  ).filter((session) => session.status === "needs-input");
  return (
    <>
      {cards.map((card) => (
        <BotOkCardBox key={card.id} environmentId={environmentId} card={card} />
      ))}
      {waiting.length === 0 ? null : (
        <ListSection title={gt({ context: "status of a bot" })`Needs you`} separated>
          {waiting.map(({ ref, title }) => (
            <ListRow
              key={`${ref.environmentId}:${ref.threadId}`}
              leading={
                <SymbolView
                  name="exclamationmark.circle"
                  size={22}
                  tintColorClassName="accent-warning-foreground"
                  type="monochrome"
                />
              }
              label={title}
              onPress={() => openThread(ref)}
            />
          ))}
        </ListSection>
      )}
    </>
  );
}

function BotProfileHero(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { entry } = props;
  const active = useBotScreenActive();
  const live = useBotLive(entry);
  const { state, reacting, statusLine, celebrating } = useBotPresence(entry, {
    live: live.activity,
  });
  const status = useBotStatusText(entry, statusLine, live.step);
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
      className="items-center gap-3 border-continuous bg-grouped-card px-4 pb-5 pt-6"
      style={{ borderRadius: LIST_SECTION_RADIUS }}
    >
      <Menu
        actions={[
          {
            id: "feed",
            title: gt({ context: "give a bot's pet a treat" })`Feed`,
            image: "fork.knife",
          },
          { id: "pet", title: gt({ context: "stroke a bot's pet" })`Pet`, image: "heart" },
          ...pet.learned.map((motion) => ({
            id: `${MOTION_ITEM}${motion}`,
            title: botPetMotionLabel(motion),
            image: "play",
          })),
        ]}
        onPressAction={({ nativeEvent }) => {
          const { event } = nativeEvent;
          if (event === "feed" || event === "pet") play(botPetCareMotion(event, pet));
          else if (event.startsWith(MOTION_ITEM)) play(event.slice(MOTION_ITEM.length));
        }}
        shouldOpenOnLongPress
      >
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={gt`Say hello to ${{ name: entry.bot.name }}`}
          accessibilityHint={gt`Touch and hold to feed or pet it.`}
          onPress={() => play("greeting")}
        >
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
        </Pressable>
      </Menu>
      <View className="w-full items-center gap-0.5">
        <Text className="text-center font-t3-bold text-2xl text-foreground" numberOfLines={2}>
          {entry.bot.name}
        </Text>
        <Text className="text-center text-sm text-foreground-muted" numberOfLines={2}>
          {status}
        </Text>
        {cap !== null && runs !== undefined && runs >= cap * RUNS_CLOSE_TO_LIMIT ? (
          <Text
            className={cn(
              "text-center text-sm",
              runs >= cap ? "text-warning-foreground" : "text-foreground-muted",
            )}
          >
            {gt`${{ count: runs }} of ${{ limit: cap }} runs today`}
          </Text>
        ) : null}
      </View>
    </View>
  );
}

function BotQuickActions(props: { readonly entry: EnvironmentBot; readonly openChat: () => void }) {
  const gt = useGT();
  const { entry } = props;
  return (
    <View className="gap-2">
      <Button
        label={gt({ context: "button that opens a bot's chat" })`Chat`}
        icon="text.bubble"
        tone="primary"
        fullWidth
        onPress={props.openChat}
      />
      <View className="flex-row gap-2">
        <View className="flex-1">
          <BotPauseButton entry={entry} />
        </View>
        <View className="flex-1">
          <BotMuteButton entry={entry} />
        </View>
      </View>
    </View>
  );
}

function BotProfileRows(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const { entry } = props;
  const { bot, environmentId } = entry;
  const openPage = useOpenBotPage();
  const locale = useFormattingLocale();
  const nowMs = useNowMinuteMs();
  const target = { environmentId, input: { botId: bot.id } };
  const memory = useEnvironmentQuery(serverEnvironment.botMemory(target));
  const artifacts = useEnvironmentQuery(serverEnvironment.botArtifacts(target));
  const skills = useEnvironmentQuery(serverEnvironment.botSkills(target));
  const activity = useEnvironmentQuery(
    serverEnvironment.botActivity({
      environmentId,
      input: { botId: bot.id, limit: BOT_ACTIVITY_LIMIT },
    }),
  );
  const tasks = useEnvironmentQuery(
    serverEnvironment.scheduledTasksLive({ environmentId, input: {} }),
  );
  const secrets = useEnvironmentQuery(botSecretEnvironment.list(target));
  const subagentCount =
    useQuietThreadStructure({ environmentId, threadId: bot.threadId })?.projection.subagents
      .length ?? 0;
  const sessions = useAtomValue(
    botStatuses.sessionStatesAtom(environmentBotKey(environmentId, bot.id)),
  );
  const waitingCount = sessions.filter((session) => session.status === "needs-input").length;
  const workingCount = sessions.filter((session) => session.status === "working").length;
  const nextRun = nextBotRoutine(botRoutines(tasks.data?.tasks ?? [], bot.threadId))?.nextRunAt;
  const runs = activity.data?.entries ?? [];
  const lastRun = runs[0];
  const failedCount = runs.filter(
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
    readonly icon: AppSymbolName;
    readonly title: string;
    /** What is next, last or waiting there; how many where that says more. */
    readonly detail: string | undefined;
  }> = [
    {
      page: "BotRoutines",
      icon: "alarm",
      title: gt`Routines`,
      detail:
        nextRun == null
          ? undefined
          : gt`Next: ${{ time: formatUpcomingTime(locale, new Date(nextRun), nowMs) }}`,
    },
    {
      page: "BotActivity",
      icon: "clock",
      title: gt`Activity`,
      detail:
        failedCount > 0
          ? gt`${{ count: failedCount }} failed`
          : lastRun === undefined
            ? undefined
            : gt`Last: ${{ time: formatRelativeTimeLabel(lastRun.startedAt, m, nowMs) }}`,
    },
    {
      page: "BotSessions",
      icon: "terminal",
      title: gt`Sessions`,
      detail:
        waitingCount > 0
          ? gt`${plural(
              { count: waitingCount },
              {
                one: part`${{ count: waitingCount }} needs you`,
                other: part`${{ count: waitingCount }} need you`,
              },
            )}`
          : workingCount > 0
            ? gt`${{ count: workingCount }} working`
            : count(sessions.length + subagentCount),
    },
    {
      page: "BotFiles",
      icon: "folder",
      title: gt`Files`,
      detail: newestFile == null ? undefined : botFileName(newestFile),
    },
    {
      page: "BotMemory",
      icon: "brain",
      title: gt`Memory`,
      detail: count(memory.data?.notes.length),
    },
    {
      page: "BotSkills",
      icon: "cube",
      title: gt`Skills`,
      detail: count(skills.data?.skills.length),
    },
    {
      page: "BotSecrets",
      icon: "key",
      title: gt`Secrets`,
      detail: count(secrets.data?.secrets.length),
    },
  ];
  return (
    <>
      <ListSection separated>
        {rows.map((row) => (
          <ListRow
            key={row.page}
            icon={row.icon}
            label={row.title}
            detail={row.detail}
            onPress={() => openPage(row.page, entry)}
          />
        ))}
      </ListSection>
      <ListSection>
        <ListRow
          icon="gearshape"
          label={gt`Settings`}
          onPress={() => openPage("BotSettings", entry)}
        />
      </ListSection>
    </>
  );
}
