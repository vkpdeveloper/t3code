import { useAtomValue } from "@effect/atom-react";
import { type BotStatus, holdBotOrder } from "@t3tools/client-runtime/bot-status";
import { BUILT_IN_BOT_PET_IDS } from "@t3tools/contracts/botPets";
import * as Atom from "effect/reactivity/Atom";
import { msg, part, plural } from "gt-i18n";
import { memo, useEffect, useState } from "react";
import { type StackNavigationProp, useNavigation } from "nitro-ui-navigation";
import { List, ListDataSource, type ListRenderers, Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { selectSplitDetail, useSplitRole } from "../../navigation/splitView.ts";
import type { DetailRoutes } from "../../routes.ts";
import { type EnvironmentBot, useBot, useBotKeys } from "../../state/bots.ts";
import { botStatuses } from "../../state/botStatus.ts";
import { preferencesAtom, readPreferences, savePreferences } from "../../state/preferences.ts";
import { serverEnvironment } from "../../state/server.ts";
import { useDeadlinePassed } from "../../state/threadList.ts";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { impactHaptic } from "../../ui/uikit.ts";
import { BotBadge } from "./BotBadge.tsx";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import {
  botEntryKey,
  botMachineLabelKeysAtom,
  useBotEnvironments,
  useBotMachineLabel,
  useBotPresence,
  useBotScreenActive,
} from "./botPresence.ts";
import { botChatTarget, botRouteParams, useSelectBotThread } from "./botRoutes.ts";
import { useBotPet } from "./petSprites.ts";

// Stored with the project folders' collapsed keys, under a key no project folder can take.
const BOTS_SECTION_KEY = "section:bots";
/** One name on one line; wider as the text grows, up to a third of a phone. */
const itemWidth = (captionSize: number) =>
  Math.min(104, Math.max(76, Math.round((76 * captionSize) / 12)));
/** Statuses arrive a moment after the list does; from then on nothing moves under a finger. */
const ORDER_SETTLES_MS = 2_000;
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

/** Whose pets show, those that need the user first, in an order that holds while they are looked at. */
function useStripKeys(): ReadonlyArray<string> {
  const live = useAtomValue(botStatuses.orderedKeysAtom);
  const active = useBotScreenActive();
  const [shown, setShown] = useState(() => ({ active, sinceMs: Date.now(), keys: live }));
  const settled = useDeadlinePassed(shown.sinceMs + ORDER_SETTLES_MS);
  const keys = active && settled ? holdBotOrder(shown.keys, live) : live;
  if (shown.active !== active || shown.keys !== keys) {
    setShown((current) => ({
      active,
      sinceMs: current.active === active ? current.sinceMs : Date.now(),
      keys,
    }));
  }
  return keys;
}

/** The Bots section at the top of the thread list: a strip of pets, or one row when collapsed. */
export const BotsStrip = memo(function BotsStrip(props: { readonly sidebarPane: boolean }) {
  const keys = useStripKeys();
  const offersCreate = useOffersCreate();
  const collapsed = useAtomValue(preferencesAtom, (preferences) =>
    preferences.threadListCollapsedProjectFolders.includes(BOTS_SECTION_KEY),
  );
  return (
    <View layout={{ paddingBottom: 4 }}>
      <BotsHeader keys={keys} collapsed={collapsed} sidebarPane={props.sidebarPane} />
      {collapsed ? null : keys.length === 0 ? (
        <FirstBotRow sidebarPane={props.sidebarPane} />
      ) : (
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
  const size = useTextRoles();
  const { needsYou, unread } = useAtomValue(botStatuses.totalsAtom);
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
        fontSize={size("label")}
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
      {!props.collapsed ? null : needsYou > 0 ? (
        <Text
          fontSize={size("caption")}
          fontWeight="medium"
          color={theme.warning}
          numberOfLines={1}
          iosRenderer="core-text"
        >
          {m(
            msg`${plural(
              { count: needsYou },
              {
                one: part`${{ count: needsYou }} needs you`,
                other: part`${{ count: needsYou }} need you`,
              },
            )}`,
          )}
        </Text>
      ) : (
        <BotBadge needsYou={false} unread={unread} />
      )}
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
  const { kind } = useAtomValue(botStatuses.statusAtom(props.botKey));
  if (entry === null) return null;
  const surface = props.sidebarPane ? theme.drawer : theme.screen;
  return (
    <View
      layout={{ marginLeft: props.first ? 0 : -8, padding: 2, overflow: "hidden" }}
      style={{ background: surface, cornerRadius: 13, opacity: kind === "offline" ? 0.5 : 1 }}
    >
      <BotPetAvatar
        pet={pet}
        state={kind === "needs-you" ? "needs-you" : entry.bot.paused ? "sleeping" : "idle"}
        size={22}
        motion="still"
      />
    </View>
  );
}

/** In place of the strip until the first bot is made. */
function FirstBotRow(props: { readonly sidebarPane: boolean }) {
  const theme = useTheme();
  const m = useMessages();
  const size = useTextRoles();
  const openCreate = useOpenBotCreate();
  const environmentId = useBotEnvironments()[0]?.environmentId ?? null;
  const pet = useBotPet(environmentId, BUILT_IN_BOT_PET_IDS[0]);
  const inset = props.sidebarPane ? 18.5 : 20;
  return (
    <Pressable
      onPress={openCreate}
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 12,
        minHeight: rem(3.5),
        paddingLeft: inset,
        paddingRight: inset,
        paddingBottom: 8,
      }}
    >
      <BotPetAvatar pet={pet} state="idle" size={48} motion="still" />
      <Text
        fontSize={size("body")}
        fontWeight="medium"
        color={props.sidebarPane ? theme.drawerForeground : theme.foreground}
        numberOfLines={2}
        layout={{ flex: 1, minWidth: 0 }}
      >
        {m(msg("Make your first bot"))}
      </Text>
      <Icon name="chevron.right" size={14} color={theme.muted} />
    </Pressable>
  );
}

function useOpenBotCreate() {
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const role = useSplitRole();
  return () => selectSplitDetail<DetailRoutes, "BotCreate">(navigation, role, "BotCreate");
}

type StripRows = {
  bot: { readonly botKey: string; readonly sidebarPane: boolean };
  create: { readonly sidebarPane: boolean };
};

const stripRenderers: ListRenderers<StripRows> = {
  bot: ({ item }) => <BotStripItem {...item.data} />,
  create: ({ item }) => <NewBotItem {...item.data} />,
};

/** Whether any pet has a line under its name: a machine two bots share a name on, or "Offline". */
const stripHasMachineLineAtom = Atom.make(
  (get) =>
    get(botMachineLabelKeysAtom).size > 0 ||
    get(botStatuses.orderedKeysAtom).some(
      (key) => get(botStatuses.statusAtom(key)).kind === "offline",
    ),
).pipe(Atom.withLabel("nitro:bots-strip-machine-line"));

/** What a screen reader says for a pet, whose state the eye reads from its pose and badge. */
function useStripItemTitle(entry: EnvironmentBot, status: BotStatus, unread: number): string {
  const m = useMessages();
  const { name } = entry.bot;
  switch (status.kind) {
    case "needs-you":
      return status.oks > 0 ? m(msg`${{ name }}, needs your OK`) : m(msg`${{ name }}, needs you`);
    case "offline":
      return m(msg`${{ name }}, offline`);
  }
  if (unread > 0) {
    return m(
      msg`${{ name }}, ${plural(
        { count: unread },
        {
          one: part`${{ count: unread }} new message`,
          other: part`${{ count: unread }} new messages`,
        },
      )}`,
    );
  }
  switch (status.kind) {
    case "working":
      return m(msg`${{ name }}, working`);
    case "paused":
      return m(msg`${{ name }}, paused`);
    case "ready":
      return name;
  }
}

function BotsScroller(props: {
  readonly keys: ReadonlyArray<string>;
  readonly offersCreate: boolean;
  readonly sidebarPane: boolean;
}) {
  const { keys, offersCreate, sidebarPane } = props;
  const size = useTextRoles();
  const labelled = useAtomValue(stripHasMachineLineAtom);
  const width = itemWidth(size("caption"));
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
        width,
        data: { botKey, sidebarPane },
      })),
      ...(offersCreate
        ? [{ type: "create" as const, key: "create", width, data: { sidebarPane } }]
        : []),
    ]);
  }, [keys, offersCreate, rows, sidebarPane, width]);
  const inset = sidebarPane ? 8 : 12;
  // A sideways list needs its height: the pet, its name and, when two machines share a name, theirs.
  // The unseen lines give it, because Android also scales text by the system's font size.
  return (
    <View>
      <View
        layout={{ gap: 4, paddingTop: 4, paddingBottom: 8, width: 0, overflow: "hidden" }}
        style={{ opacity: 0 }}
      >
        <View layout={{ height: AVATAR_SIZE }} />
        <Text fontSize={size("caption")} numberOfLines={1}>
          {" "}
        </Text>
        {labelled ? (
          <Text fontSize={size("micro")} numberOfLines={1} layout={{ marginTop: -4 }}>
            {" "}
          </Text>
        ) : null}
      </View>
      <List
        horizontal
        showsHorizontalScrollIndicator={false}
        dataSource={rows}
        renderers={stripRenderers}
        estimatedItemSize={width}
        contentPadding={{ left: inset, right: inset }}
        layout={{ flex: undefined, position: "absolute", top: 0, left: 0, right: 0, bottom: 0 }}
      />
    </View>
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
  const status = useAtomValue(botStatuses.statusAtom(botEntryKey(entry)));
  const offline = status.kind === "offline";
  const m = useMessages();
  const machineLabel = useBotMachineLabel(entry);
  const machine = offline ? m(msg("Offline")) : machineLabel;
  const width = itemWidth(size("caption"));
  return (
    <Pressable
      accessibilityTitle={useStripItemTitle(entry, status, unreadCount)}
      onPress={() => openThread(botChatTarget(entry))}
      onLongPress={() => {
        impactHaptic();
        navigation.push("BotPeek", botRouteParams(entry));
      }}
      layout={{ width, alignItems: "center", gap: 4, paddingTop: 4 }}
      style={{ cornerRadius: 16 }}
    >
      <View>
        <View style={{ opacity: offline ? 0.5 : 1 }}>
          <BotPetAvatar
            pet={pet}
            state={offline ? "idle" : state}
            size={AVATAR_SIZE}
            motion={active && !offline ? "auto" : "still"}
            loop={reacting}
            confetti={active && celebrating}
          />
        </View>
        <BotBadge
          needsYou={status.kind === "needs-you"}
          unread={unreadCount}
          layout={{ position: "absolute", top: -2, right: -2 }}
        />
      </View>
      <Text
        fontSize={size("caption")}
        color={sidebarPane ? theme.drawerForeground : theme.foreground}
        numberOfLines={1}
        ellipsizeMode="tail"
        iosRenderer="core-text"
        layout={{ maxWidth: width - 4 }}
        style={{ opacity: entry.bot.paused ? 0.6 : 1 }}
      >
        {entry.bot.name}
      </Text>
      {machine === null ? null : (
        <Text
          fontSize={size("micro")}
          color={sidebarPane ? theme.drawerForegroundMuted : theme.muted}
          numberOfLines={1}
          ellipsizeMode="tail"
          iosRenderer="core-text"
          layout={{ maxWidth: width - 4, marginTop: -4 }}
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
  const openCreate = useOpenBotCreate();
  const muted = props.sidebarPane ? theme.drawerForegroundMuted : theme.muted;
  const width = itemWidth(size("caption"));
  return (
    <Pressable
      accessibilityTitle={m(msg("New bot"))}
      onPress={openCreate}
      layout={{ width, alignItems: "center", gap: 4, paddingTop: 4 }}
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
