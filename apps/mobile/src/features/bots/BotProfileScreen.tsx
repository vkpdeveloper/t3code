import { useAtomValue } from "@effect/atom-react";
import type { StaticScreenProps } from "@react-navigation/native";
import { botPetCareMotion } from "@t3tools/client-runtime/bots";
import { BOT_PET_FRAMES_PER_STATE, botPetMotionLabel } from "@t3tools/contracts";
import { useGT, useMessages } from "gt-react-native";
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
import type { EnvironmentBot } from "../../state/bots";
import { MOBILE_SHAPE } from "../../lib/designTokens";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { BotPetAvatar } from "./BotPetAvatar";
import { BotPage } from "./BotPage";
import { BotPetJobs } from "./BotPetJobs";
import { botSecretEnvironment } from "../../state/botSecrets";
import { useQuietThreadStructure } from "../../state/use-thread-detail";
import { BotMuteButton } from "./BotMuteButton";
import { useBotLiveActivity, useBotPresence, useBotStatusText } from "./botPresence";
import { useOpenBotPage, type BotPage as BotPageName, type BotRouteParams } from "./botRoutes";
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
  return (
    <>
      <BotProfileHero entry={entry} />
      <BotPetJobs environmentId={entry.environmentId} petId={entry.bot.pet} />
      <BotQuickActions entry={entry} />
      <BotProfileRows entry={entry} />
    </>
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

function BotQuickActions(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { entry } = props;
  const setPaused = useAtomCommand(serverEnvironment.setBotPaused, "bot pause");
  const canOperate = useAtomValue(
    serverEnvironment.setBotPaused.permissionAtom(entry.environmentId),
  );
  return (
    <View className="flex-row gap-2">
      <View className="flex-1">
        <Button
          label={entry.bot.paused ? gt`Resume` : gt`Pause`}
          icon={entry.bot.paused ? "play" : "pause"}
          tone="secondary"
          fullWidth
          disabled={!canOperate}
          onPress={() =>
            void setPaused({
              environmentId: entry.environmentId,
              input: { botId: entry.bot.id, paused: !entry.bot.paused },
            })
          }
        />
      </View>
      <View className="flex-1">
        <BotMuteButton entry={entry} />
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
  const rows: ReadonlyArray<{
    readonly page: BotPageName;
    readonly icon: AppSymbolName;
    readonly title: string;
    readonly count: number | undefined;
  }> = [
    { page: "BotMemory", icon: "brain", title: gt`Memory`, count: memory.data?.notes.length },
    { page: "BotFiles", icon: "folder", title: gt`Files`, count: fileCount },
    { page: "BotSkills", icon: "cube", title: gt`Skills`, count: skills.data?.skills.length },
    {
      page: "BotActivity",
      icon: "clock",
      title: gt`Activity`,
      count: activity.data?.entries.length,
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
