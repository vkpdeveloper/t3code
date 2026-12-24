import { useAtomValue } from "@effect/atom-react";
import { type StaticScreenProps, useNavigation, useRoute } from "@react-navigation/native";
import { botPetCareMotion, botSessionStatus } from "@t3tools/client-runtime/bots";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import { BOT_PET_FRAMES_PER_STATE, botPetMotionLabel } from "@t3tools/contracts/botPets";
import * as Atom from "effect/reactivity/Atom";
import { part, plural, useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { Platform, Pressable, ScrollView, View } from "react-native";

import { SymbolView, type AppSymbolName } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { Chip } from "../../components/ui/Chip";
import { Menu } from "../../components/ui/Menu";
import { ListSection } from "../../components/ui/ListSection";
import { NavigationRow } from "../../components/ui/NavigationRow";
import { useAndroidControlSizing } from "../../components/ui/useAndroidControlSizing";
import { environmentBotKey, environmentBots, type EnvironmentBot } from "../../state/bots";
import { MOBILE_SHAPE } from "../../lib/designTokens";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { environmentThreadShells } from "../../state/threads";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotPage } from "./BotPage";
import { BotPetJobs } from "./BotPetJobs";
import { botSecretEnvironment } from "../../state/botSecrets";
import { useQuietThreadStructure } from "../../state/use-thread-detail";
import { useBotOkCards } from "./botChat";
import { BotMuteButton } from "./BotMuteButton";
import { BotPauseButton } from "./BotPauseButton";
import { useBotLiveActivity, useBotPresence, useBotStatusText } from "./botPresence";
import {
  useOpenBotPage,
  useOpenBotThread,
  type BotPage as BotPageName,
  type BotRouteParams,
} from "./botRoutes";
import { useBotScreenActive } from "./BotsStrip";
import { BOT_ACTIVITY_LIMIT } from "./BotActivityScreen";
import { useBotPet } from "./petSprites";
import { PET_FRAME_MS } from "./petTicker";

const GROUP_RADIUS =
  Platform.OS === "android" ? MOBILE_SHAPE.group.android : MOBILE_SHAPE.group.ios;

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
      <BotNeedsYouSection entry={entry} openChat={openChat} />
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

// The sessions it started that wait on the user, by their quiet shells; one atom per bot.
const waitingSessionsAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const entry = get(environmentBots.botAtom(key));
    if (entry === null) return [];
    return (entry.bot.sessions ?? []).flatMap((session) => {
      const ref = scopeThreadRef(session.environmentId ?? entry.environmentId, session.threadId);
      const shell = get(environmentThreadShells.quietThreadShellAtom(ref));
      return shell !== null && botSessionStatus(shell) === "needs-input"
        ? [{ ref, title: shell.title }]
        : [];
    });
  }).pipe(Atom.withLabel(`mobile-bot-waiting-sessions:${key}`)),
);

/** What "Needs you" is about: its cards waiting for an OK and its sessions waiting on the user. */
function BotNeedsYouSection(props: {
  readonly entry: EnvironmentBot;
  readonly openChat: () => void;
}) {
  const gt = useGT();
  const { entry } = props;
  const openThread = useOpenBotThread();
  const pendingOks = entry.bot.pendingOks;
  // Older servers do not count its waiting cards, so read them from its chat instead.
  const cards = useBotOkCards(
    entry.environmentId,
    pendingOks === undefined ? entry.bot.threadId : null,
  );
  const okCount = pendingOks ?? cards.filter((card) => card.answeredAt === null).length;
  const waiting = useAtomValue(
    waitingSessionsAtom(environmentBotKey(entry.environmentId, entry.bot.id)),
  );
  if (okCount === 0 && waiting.length === 0) return null;
  return (
    <ListSection title={gt({ context: "status of a bot" })`Needs you`}>
      {okCount === 0 ? null : (
        <NavigationRow
          title={gt`${plural(
            { count: okCount },
            {
              one: part`${{ count: okCount }} waiting for your OK`,
              other: part`${{ count: okCount }} waiting for your OK`,
            },
          )}`}
          className="bg-grouped-card"
          leading={
            <SymbolView
              name="exclamationmark.triangle"
              size={20}
              tintColorClassName="accent-warning-foreground"
              type="monochrome"
            />
          }
          onPress={props.openChat}
        />
      )}
      {waiting.map((session, index) => (
        <NavigationRow
          key={`${session.ref.environmentId}:${session.ref.threadId}`}
          title={session.title}
          className={
            okCount === 0 && index === 0
              ? "bg-grouped-card"
              : "border-t border-border-subtle bg-grouped-card"
          }
          leading={
            <SymbolView
              name="terminal"
              size={20}
              tintColorClassName="accent-warning-foreground"
              type="monochrome"
            />
          }
          onPress={() => openThread(session.ref)}
        />
      ))}
    </ListSection>
  );
}

function BotProfileHero(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const { entry } = props;
  const active = useBotScreenActive();
  const live = useBotLiveActivity(entry);
  const { state, reacting, statusLine, celebrating } = useBotPresence(entry, { live });
  const status = useBotStatusText(entry, statusLine);
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  // A tap or a motion chip plays over the live state once, then the pet goes back to it.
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
      style={{ borderRadius: GROUP_RADIUS }}
    >
      <Menu
        actions={[
          {
            id: "feed",
            title: gt({ context: "give a bot's pet a treat" })`Feed`,
            image: "fork.knife",
          },
          { id: "pet", title: gt({ context: "stroke a bot's pet" })`Pet`, image: "heart" },
        ]}
        onPressAction={({ nativeEvent }) => {
          if (nativeEvent.event === "feed" || nativeEvent.event === "pet") {
            play(botPetCareMotion(nativeEvent.event, pet));
          }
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
            size={160}
            motion={active ? "auto" : "still"}
            loop={played === null && reacting}
            once={played !== null}
            replayKey={played?.key ?? 0}
            confetti={active && played === null && celebrating}
          />
        </Pressable>
      </Menu>
      {pet.learned.length > 0 ? (
        <ScrollView
          horizontal
          showsHorizontalScrollIndicator={false}
          contentContainerClassName="gap-2 px-1"
        >
          {pet.learned.map((motion) => (
            <Chip
              key={motion}
              size="small"
              label={botPetMotionLabel(motion)}
              selected={played?.state === motion}
              onPress={() => play(motion)}
            />
          ))}
        </ScrollView>
      ) : null}
      <View className="w-full items-center gap-0.5">
        <Text className="text-center font-t3-bold text-2xl text-foreground" numberOfLines={2}>
          {entry.bot.name}
        </Text>
        <Text className="text-center text-sm text-foreground-muted" numberOfLines={2}>
          {status}
        </Text>
        <Text className="text-xs text-foreground-muted" numberOfLines={1}>
          {m(pet.label)}
        </Text>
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
  const { entry } = props;
  const openPage = useOpenBotPage();
  const { smallIconSize } = useAndroidControlSizing();
  const target = { environmentId: entry.environmentId, input: { botId: entry.bot.id } };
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
    useQuietThreadStructure({ environmentId: entry.environmentId, threadId: entry.bot.threadId })
      ?.projection.subagents.length ?? 0;
  const fileCount = artifacts.data?.entries.filter((file) => file.kind === "file").length;
  const routineCount = tasks.data?.tasks.filter(
    (task) => task.threadId === entry.bot.threadId,
  ).length;
  const activityCount = activity.data?.entries.length;
  const rows: ReadonlyArray<{
    readonly page: BotPageName;
    readonly icon: AppSymbolName;
    readonly title: string;
    readonly count: number | string | undefined;
  }> = [
    { page: "BotMemory", icon: "brain", title: gt`Memory`, count: memory.data?.notes.length },
    { page: "BotFiles", icon: "folder", title: gt`Files`, count: fileCount },
    { page: "BotSkills", icon: "cube", title: gt`Skills`, count: skills.data?.skills.length },
    {
      page: "BotActivity",
      icon: "clock",
      title: gt`Activity`,
      // Only its newest runs are read, so a full read means there are more.
      count:
        activityCount !== undefined && activityCount >= BOT_ACTIVITY_LIMIT
          ? `${BOT_ACTIVITY_LIMIT}+`
          : activityCount,
    },
    {
      page: "BotSessions",
      icon: "terminal",
      title: gt`Sessions`,
      count: (entry.bot.sessions?.length ?? 0) + subagentCount,
    },
    { page: "BotRoutines", icon: "alarm", title: gt`Routines`, count: routineCount },
    { page: "BotSecrets", icon: "key", title: gt`Secrets`, count: secrets.data?.secrets.length },
  ];
  return (
    <>
      <ListSection>
        {rows.map((row, index) => (
          <NavigationRow
            key={row.page}
            title={row.title}
            className={
              index === 0 ? "bg-grouped-card" : "border-t border-border-subtle bg-grouped-card"
            }
            leading={
              <SymbolView
                name={row.icon}
                size={20}
                tintColorClassName="accent-foreground-muted"
                type="monochrome"
              />
            }
            // A count joins the chevron, so rows still loading line up with the counted ones.
            trailing={
              <View className="flex-row items-center gap-2">
                {row.count === undefined ? null : (
                  <Text className="text-sm tabular-nums text-foreground-muted">{row.count}</Text>
                )}
                <SymbolView
                  name="chevron.right"
                  size={smallIconSize}
                  tintColorClassName="accent-chevron"
                />
              </View>
            }
            onPress={() => openPage(row.page, entry)}
          />
        ))}
      </ListSection>
      <ListSection>
        <NavigationRow
          title={gt`Settings`}
          className="bg-grouped-card"
          leading={
            <SymbolView
              name="gearshape"
              size={20}
              tintColorClassName="accent-foreground-muted"
              type="monochrome"
            />
          }
          onPress={() => openPage("BotSettings", entry)}
        />
      </ListSection>
    </>
  );
}
