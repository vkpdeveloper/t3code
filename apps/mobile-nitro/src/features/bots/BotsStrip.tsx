import { useAtomValue } from "@effect/atom-react";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import { memo, useEffect, useState } from "react";
import { type StackNavigationProp, useNavigation } from "nitro-ui-navigation";
import { List, ListDataSource, type ListRenderers, Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { selectSplitDetail, useSplitRole } from "../../navigation/splitView.ts";
import type { DetailRoutes } from "../../routes.ts";
import { type EnvironmentBot, useBot, useBotKeys } from "../../state/bots.ts";
import { preferencesAtom, readPreferences, savePreferences } from "../../state/preferences.ts";
import { serverEnvironment } from "../../state/server.ts";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { impactHaptic } from "../../ui/uikit.ts";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import {
  botMachineLabelKeysAtom,
  botsUnreadTotalAtom,
  useBotEnvironments,
  useBotMachineLabel,
  useBotPresence,
  useBotScreenActive,
} from "./botPresence.ts";
import { botChatTarget, botRouteParams, useSelectBotThread } from "./botRoutes.ts";
import { useBotPet } from "./petSprites.ts";
import { UnreadBadge } from "./UnreadBadge.tsx";

// Stored with the project folders' collapsed keys, under a key no project folder can take.
const BOTS_SECTION_KEY = "section:bots";
const ITEM_WIDTH = 76;
const AVATAR_SIZE = 64;
const COLLAPSED_AVATARS = 4;
const NO_PERMISSION_ATOM = Atom.make(false);

/** Whether a bot can be made here: a connected machine has bots on and lets this session. */
function useOffersCreate(): boolean {
  const maker = useBotEnvironments()[0];
  return useAtomValue(
    maker === undefined
      ? NO_PERMISSION_ATOM
      : serverEnvironment.createBot.permissionAtom(maker.environmentId),
  );
}

/** Whether the thread list has a Bots section: a bot to show, or one that can be made. */
export function useHasBotsStrip(): boolean {
  const keys = useBotKeys();
  const offersCreate = useOffersCreate();
  return keys.length > 0 || offersCreate;
}

function toggleBotsSection() {
  const next = new Set(readPreferences().threadListCollapsedProjectFolders);
  if (!next.delete(BOTS_SECTION_KEY)) next.add(BOTS_SECTION_KEY);
  void savePreferences({ threadListCollapsedProjectFolders: [...next] });
}

/** The Bots section at the top of the thread list: a strip of pets, or one row when collapsed. */
export const BotsStrip = memo(function BotsStrip(props: { readonly sidebarPane: boolean }) {
  const keys = useBotKeys();
  const offersCreate = useOffersCreate();
  const collapsed = useAtomValue(preferencesAtom, (preferences) =>
    preferences.threadListCollapsedProjectFolders.includes(BOTS_SECTION_KEY),
  );
  return (
    <View layout={{ paddingBottom: 4 }}>
      <BotsHeader keys={keys} collapsed={collapsed} sidebarPane={props.sidebarPane} />
      {collapsed ? null : (
        <BotsScroller keys={keys} offersCreate={offersCreate} sidebarPane={props.sidebarPane} />
      )}
    </View>
  );
});

function BotsHeader(props: {
  readonly keys: ReadonlyArray<string>;
  readonly collapsed: boolean;
  readonly sidebarPane: boolean;
}) {
  const theme = useTheme();
  const m = useMessages();
  const total = useAtomValue(botsUnreadTotalAtom);
  const color = props.sidebarPane ? theme.drawerForegroundMuted : theme.muted;
  const inset = props.sidebarPane ? 18.5 : 20;
  return (
    <Pressable
      onPress={toggleBotsSection}
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 8,
        minHeight: rem(2.75),
        paddingLeft: inset,
        paddingRight: inset,
      }}
    >
      <Text
        fontSize={13}
        fontWeight="medium"
        color={color}
        numberOfLines={1}
        iosRenderer="core-text"
      >
        {m(msg("Bots"))}
      </Text>
      <View layout={{ flex: 1, minWidth: 0, flexDirection: "row", alignItems: "center" }}>
        {props.collapsed
          ? props.keys
              .slice(0, COLLAPSED_AVATARS)
              .map((key, index) => (
                <CollapsedAvatar
                  key={key}
                  botKey={key}
                  first={index === 0}
                  sidebarPane={props.sidebarPane}
                />
              ))
          : null}
      </View>
      {props.collapsed ? <UnreadBadge count={total} /> : null}
      <Icon name={props.collapsed ? "chevron.right" : "chevron.down"} size={12} color={color} />
    </Pressable>
  );
}

function CollapsedAvatar(props: {
  readonly botKey: string;
  readonly first: boolean;
  readonly sidebarPane: boolean;
}) {
  const theme = useTheme();
  const entry = useBot(props.botKey);
  const pet = useBotPet(entry?.environmentId ?? null, entry?.bot.pet ?? "");
  if (entry === null) return null;
  const surface = props.sidebarPane ? theme.drawer : theme.screen;
  return (
    <View
      layout={{ marginLeft: props.first ? 0 : -8, padding: 2, overflow: "hidden" }}
      style={{ background: surface, cornerRadius: 13 }}
    >
      <BotPetAvatar
        pet={pet}
        state={entry.bot.paused ? "sleeping" : "idle"}
        size={22}
        motion="still"
      />
    </View>
  );
}

type StripRows = {
  bot: { readonly botKey: string; readonly sidebarPane: boolean };
  create: { readonly sidebarPane: boolean };
};

const stripRenderers: ListRenderers<StripRows> = {
  bot: ({ item }) => <BotStripItem {...item.data} />,
  create: ({ item }) => <NewBotItem {...item.data} />,
};

function BotsScroller(props: {
  readonly keys: ReadonlyArray<string>;
  readonly offersCreate: boolean;
  readonly sidebarPane: boolean;
}) {
  const { keys, offersCreate, sidebarPane } = props;
  const size = useTextRoles();
  const labelled = useAtomValue(botMachineLabelKeysAtom).size > 0;
  const [rows] = useState(
    () =>
      new ListDataSource<StripRows>({
        isContentEqualByType: {
          bot: (left, right) => left.data.sidebarPane === right.data.sidebarPane,
          create: (left, right) => left.data.sidebarPane === right.data.sidebarPane,
        },
      }),
  );
  useEffect(() => {
    rows.replaceData([
      ...keys.map((botKey) => ({
        type: "bot" as const,
        key: botKey,
        width: ITEM_WIDTH,
        data: { botKey, sidebarPane },
      })),
      ...(offersCreate
        ? [{ type: "create" as const, key: "create", width: ITEM_WIDTH, data: { sidebarPane } }]
        : []),
    ]);
  }, [keys, offersCreate, rows, sidebarPane]);
  const inset = sidebarPane ? 8 : 12;
  // A sideways list needs its height: the pet, its name and, when two machines share a name, theirs.
  const height =
    AVATAR_SIZE + 12 + Math.ceil(size("caption") * 1.4) + (labelled ? Math.ceil(10 * 1.4) : 0);
  return (
    <List
      horizontal
      showsHorizontalScrollIndicator={false}
      dataSource={rows}
      renderers={stripRenderers}
      estimatedItemSize={ITEM_WIDTH}
      contentPadding={{ left: inset, right: inset }}
      layout={{ flex: undefined, height }}
    />
  );
}

function BotStripItem(props: StripRows["bot"]) {
  const entry = useBot(props.botKey);
  return entry === null ? null : (
    <BotStripPet key={props.botKey} entry={entry} sidebarPane={props.sidebarPane} />
  );
}

function BotStripPet(props: { readonly entry: EnvironmentBot; readonly sidebarPane: boolean }) {
  const { entry, sidebarPane } = props;
  const theme = useTheme();
  const size = useTextRoles();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const openThread = useSelectBotThread();
  const active = useBotScreenActive();
  const { state, reacting, unreadCount, celebrating } = useBotPresence(entry);
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const machine = useBotMachineLabel(entry);
  return (
    <Pressable
      onPress={() => openThread(botChatTarget(entry))}
      onLongPress={() => {
        impactHaptic();
        navigation.push("BotPeek", botRouteParams(entry));
      }}
      layout={{ width: ITEM_WIDTH, alignItems: "center", gap: 4, paddingTop: 4 }}
      style={{ cornerRadius: 16 }}
    >
      <View>
        <BotPetAvatar
          pet={pet}
          state={state}
          size={AVATAR_SIZE}
          motion={active ? "auto" : "still"}
          loop={reacting}
          confetti={active && celebrating}
        />
        <UnreadBadge count={unreadCount} layout={{ position: "absolute", top: -2, right: -2 }} />
      </View>
      <Text
        fontSize={size("caption")}
        color={sidebarPane ? theme.drawerForeground : theme.foreground}
        numberOfLines={1}
        ellipsizeMode="tail"
        iosRenderer="core-text"
        layout={{ maxWidth: ITEM_WIDTH - 4 }}
        style={{ opacity: entry.bot.paused ? 0.6 : 1 }}
      >
        {entry.bot.name}
      </Text>
      {machine === null ? null : (
        <Text
          fontSize={10}
          color={sidebarPane ? theme.drawerForegroundMuted : theme.muted}
          numberOfLines={1}
          ellipsizeMode="tail"
          iosRenderer="core-text"
          layout={{ maxWidth: ITEM_WIDTH - 4, marginTop: -4 }}
        >
          {machine}
        </Text>
      )}
    </Pressable>
  );
}

function NewBotItem(props: StripRows["create"]) {
  const theme = useTheme();
  const m = useMessages();
  const size = useTextRoles();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const role = useSplitRole();
  const muted = props.sidebarPane ? theme.drawerForegroundMuted : theme.muted;
  return (
    <Pressable
      onPress={() => selectSplitDetail<DetailRoutes, "BotCreate">(navigation, role, "BotCreate")}
      layout={{ width: ITEM_WIDTH, alignItems: "center", gap: 4, paddingTop: 4 }}
      style={{ cornerRadius: 16 }}
    >
      <View
        layout={{
          width: AVATAR_SIZE,
          height: AVATAR_SIZE,
          alignItems: "center",
          justifyContent: "center",
        }}
      >
        <View
          layout={{
            width: AVATAR_SIZE - 8,
            height: AVATAR_SIZE - 8,
            alignItems: "center",
            justifyContent: "center",
          }}
          style={{ background: theme.subtle, cornerRadius: (AVATAR_SIZE - 8) / 2 }}
        >
          <Icon name="plus" size={22} color={muted} />
        </View>
      </View>
      <Text fontSize={size("caption")} color={muted} numberOfLines={1} iosRenderer="core-text">
        {m(msg({ context: "button under the bots strip" })`New`)}
      </Text>
    </Pressable>
  );
}
