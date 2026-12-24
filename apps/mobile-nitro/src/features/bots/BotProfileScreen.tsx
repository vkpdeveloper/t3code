import { useAtomValue } from "@effect/atom-react";
import { botPetCareMotion, botSessionStatus } from "@t3tools/client-runtime/bots";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import { BOT_PET_FRAMES_PER_STATE, botPetMotionLabel } from "@t3tools/contracts/botPets";
import * as Atom from "effect/reactivity/Atom";
import { msg, part, plural } from "gt-i18n";
import { useState } from "react";
import { Platform } from "nitro-ui-core";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { ScrollView, ScrollViewContent, Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams, DetailRoutes } from "../../routes.ts";
import { type EnvironmentBot, environmentBots } from "../../state/bots.ts";
import { botSecretEnvironment } from "../../state/botSecrets.ts";
import { useEnvironmentQuery } from "../../state/query.ts";
import { serverEnvironment } from "../../state/server.ts";
import { environmentThreadDetails, environmentThreadShells } from "../../state/threads.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { BOT_ACTIVITY_LIMIT } from "./BotActivityScreen.tsx";
import { BotMuteButton } from "./BotMuteButton.tsx";
import { useBotOkCards } from "./botOkCards.ts";
import { BotPage } from "./BotPage.tsx";
import { BotPauseButton } from "./BotPauseButton.tsx";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { BotPetJobs } from "./BotPetJobs.tsx";
import {
  botEntryKey,
  botThreadRef,
  useBotLiveActivity,
  useBotPresence,
  useBotScreenActive,
  useBotStatusText,
} from "./botPresence.ts";
import { botChatTarget, type BotPageName, useOpenBotPage, usePushBotThread } from "./botRoutes.ts";
import { useBotPet } from "./petSprites.ts";
import { PET_FRAME_MS } from "./petTicker.ts";

const CHIP_HEIGHT = 30;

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

// The sessions it started that wait on the user, by their quiet shells; one atom per bot.
const waitingSessionsAtom = Atom.family((key: string) =>
  Atom.make((get) => {
    const entry = get(environmentBots.botAtom(key));
    if (entry === null) return [];
    return (entry.bot.sessions ?? []).flatMap((session) => {
      const ref = scopeThreadRef(session.environmentId ?? entry.environmentId, session.threadId);
      const shell = get(environmentThreadShells.quietThreadShellAtom(ref));
      return shell !== null && botSessionStatus(shell) === "needs-input"
        ? [{ ...ref, title: shell.title }]
        : [];
    });
  }).pipe(Atom.withLabel(`nitro:bot-waiting-sessions:${key}`)),
);

/** What "Needs you" is about: its cards waiting for an OK and its sessions waiting on the user. */
function BotNeedsYouSection(props: {
  readonly entry: EnvironmentBot;
  readonly openChat: () => void;
}) {
  const { entry } = props;
  const m = useMessages();
  const theme = useTheme();
  const pushThread = usePushBotThread();
  const pendingOks = entry.bot.pendingOks;
  // Older servers do not count its waiting cards, so read them from its chat instead.
  const cards = useBotOkCards(
    entry.environmentId,
    pendingOks === undefined ? entry.bot.threadId : null,
  );
  const okCount = pendingOks ?? cards.filter((card) => card.answeredAt === null).length;
  const waiting = useAtomValue(waitingSessionsAtom(botEntryKey(entry)));
  if (okCount === 0 && waiting.length === 0) return null;
  return (
    <GroupedSection title={m(msg({ context: "status of a bot" })`Needs you`)}>
      {okCount === 0 ? null : (
        <GroupedRow
          key="oks"
          icon="exclamationmark.triangle"
          iconColor={theme.warningForeground}
          title={m(
            msg`${plural(
              { count: okCount },
              {
                one: part`${{ count: okCount }} waiting for your OK`,
                other: part`${{ count: okCount }} waiting for your OK`,
              },
            )}`,
          )}
          chevron
          onPress={props.openChat}
        />
      )}
      {waiting.map((session) => (
        <GroupedRow
          key={`${session.environmentId}:${session.threadId}`}
          icon="terminal"
          iconColor={theme.warningForeground}
          title={session.title}
          chevron
          onPress={() => pushThread(session)}
        />
      ))}
    </GroupedSection>
  );
}

function BotProfileHero(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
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
          size={160}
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
          ]}
          accessibilityTitle={m(msg`Say hello to ${{ name: entry.bot.name }}`)}
          onPress={() => play("greeting")}
          onSelect={(id) => {
            if (id === "feed" || id === "pet") play(botPetCareMotion(id, pet));
          }}
        />
      </View>
      {pet.learned.length > 0 ? (
        <ScrollView
          showsHorizontalScrollIndicator={false}
          layout={{
            flex: undefined,
            flexDirection: "row",
            alignSelf: "stretch",
            height: CHIP_HEIGHT,
          }}
        >
          <ScrollViewContent
            layout={{ flexDirection: "row", flexGrow: 1, justifyContent: "center", gap: 8 }}
          >
            {pet.learned.map((motion) => (
              <MotionChip
                key={motion}
                label={botPetMotionLabel(motion)}
                selected={played?.state === motion}
                onPress={() => play(motion)}
              />
            ))}
          </ScrollViewContent>
        </ScrollView>
      ) : null}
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
        <Text fontSize={size("caption")} color={theme.muted} numberOfLines={1}>
          {m(pet.label)}
        </Text>
      </View>
    </View>
  );
}

function MotionChip(props: {
  readonly label: string;
  readonly selected: boolean;
  readonly onPress: () => void;
}) {
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <Pressable
      onPress={props.onPress}
      layout={{
        height: CHIP_HEIGHT,
        justifyContent: "center",
        paddingLeft: 12,
        paddingRight: 12,
      }}
      style={{
        background: props.selected ? theme.primary : theme.subtle,
        cornerRadius: CHIP_HEIGHT / 2,
      }}
    >
      <Text
        fontSize={size("caption")}
        color={props.selected ? theme.primaryForeground : theme.muted}
        numberOfLines={1}
        iosRenderer="core-text"
      >
        {props.label}
      </Text>
    </Pressable>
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
      <View layout={{ flexDirection: "row", gap: 8 }}>
        <View layout={{ flex: 1 }}>
          <BotPauseButton entry={entry} />
        </View>
        <View layout={{ flex: 1 }}>
          <BotMuteButton entry={entry} />
        </View>
      </View>
    </View>
  );
}

function BotProfileRows(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const m = useMessages();
  const theme = useTheme();
  const openPage = useOpenBotPage();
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
    useAtomValue(environmentThreadDetails.quietThreadAtom(botThreadRef(entry)))?.projection
      .subagents.length ?? 0;
  const activityCount = activity.data?.entries.length;
  const rows: ReadonlyArray<{
    readonly page: BotPageName;
    readonly icon: string;
    readonly title: string;
    readonly count: number | string | undefined;
  }> = [
    {
      page: "BotMemory",
      icon: "brain",
      title: m(msg("Memory")),
      count: memory.data?.notes.length,
    },
    {
      page: "BotFiles",
      icon: "folder",
      title: m(msg("Files")),
      count: artifacts.data?.entries.filter((file) => file.kind === "file").length,
    },
    {
      page: "BotSkills",
      icon: "cube",
      title: m(msg("Skills")),
      count: skills.data?.skills.length,
    },
    {
      page: "BotActivity",
      icon: "clock",
      title: m(msg("Activity")),
      // Only its newest runs are read, so a full read means there are more.
      count:
        activityCount !== undefined && activityCount >= BOT_ACTIVITY_LIMIT
          ? `${BOT_ACTIVITY_LIMIT}+`
          : activityCount,
    },
    {
      page: "BotSessions",
      icon: "terminal",
      title: m(msg("Sessions")),
      count: (entry.bot.sessions?.length ?? 0) + subagentCount,
    },
    {
      page: "BotRoutines",
      icon: "alarm",
      title: m(msg("Routines")),
      count: tasks.data?.tasks.filter((task) => task.threadId === entry.bot.threadId).length,
    },
    {
      page: "BotSecrets",
      icon: "key",
      title: m(msg("Secrets")),
      count: secrets.data?.secrets.length,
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
            {...(row.count === undefined ? {} : { detail: String(row.count) })}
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
