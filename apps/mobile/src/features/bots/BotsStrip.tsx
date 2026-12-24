import { useAtomValue } from "@effect/atom-react";
import { useIsFocused, useNavigation } from "@react-navigation/native";
import * as Haptics from "../../lib/haptics";
import { type BotStatus, holdBotOrder } from "@t3tools/client-runtime/bot-status";
import { BUILT_IN_BOT_PET_IDS } from "@t3tools/contracts/botPets";
import { part, plural, useGT } from "gt-react-native";
import * as Atom from "effect/reactivity/Atom";
import { useState, type ReactNode } from "react";
import {
  Platform,
  Pressable,
  ScrollView,
  useWindowDimensions,
  View,
  type LayoutChangeEvent,
  type NativeScrollEvent,
  type NativeSyntheticEvent,
} from "react-native";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { usePaneRole } from "../../components/ui/Pane";
import { useAndroidRipple } from "../../components/ui/useAndroidRipple";
import { useAppActive } from "../../lib/appState";
import { cn } from "../../lib/cn";
import { DEFAULT_BASE_FONT_SIZE } from "../../lib/appearancePreferences";
import { useBot, type EnvironmentBot } from "../../state/bots";
import { botStatuses } from "../../state/botStatus";
import { serverEnvironment } from "../../state/server";
import { useThreadListShelfPreferences } from "../threads/use-thread-list-shelf-preferences";
import { BotPetAvatar } from "./BotPetAvatar";
import { useAppearancePreferences } from "../settings/appearance/AppearancePreferencesProvider";
import { useBotEnvironments, useBotMachineLabel, useBotPresence } from "./botPresence";
import { botRouteParams, useOpenBotThread } from "./botRoutes";
import { useBotPet } from "./petSprites";

// Stored with the project folders' collapsed keys, under a key no project folder can take.
const BOTS_SECTION_KEY = "section:bots";
const ITEM_WIDTH = 76;
const MAX_ITEM_WIDTH = 104;
const AVATAR_SIZE = 64;
const COLLAPSED_AVATARS = 4;
const OFFLINE_OPACITY = 0.5;
const NO_PERMISSION_ATOM = Atom.make(false);
const PRESS_DELAY = Platform.OS === "android" ? 50 : undefined;

export function UnreadBadge(props: { readonly count: number; readonly className?: string }) {
  if (props.count === 0) return null;
  return (
    <View
      className={cn(
        "min-h-[18px] min-w-[18px] items-center justify-center rounded-full bg-primary px-1 py-px",
        props.className,
      )}
    >
      <Text
        className="text-[11px] font-t3-medium tabular-nums leading-[14px] text-primary-foreground"
        maxFontSizeMultiplier={1.3}
      >
        {props.count > 99 ? "99+" : props.count}
      </Text>
    </View>
  );
}

/** The bot waits for the user, which matters more than how much is new. */
function NeedsYouBadge(props: { readonly className?: string }) {
  return (
    <View
      className={cn(
        "min-h-[18px] min-w-[18px] items-center justify-center rounded-full bg-warning-foreground px-1 py-px",
        props.className,
      )}
    >
      <Text
        className="text-[11px] font-t3-bold leading-[14px] text-warning"
        maxFontSizeMultiplier={1.3}
      >
        !
      </Text>
    </View>
  );
}

/** An item grows with the text size, so a name keeps about as many letters. */
function useItemWidth(): number {
  const { fontScale } = useWindowDimensions();
  const { appearance } = useAppearancePreferences();
  const scale = (fontScale * appearance.baseFontSize) / DEFAULT_BASE_FONT_SIZE;
  return Math.round(Math.min(MAX_ITEM_WIDTH, ITEM_WIDTH * Math.max(1, scale)));
}

/** Who needs the user first. Holds while the strip is in front, so no pet moves under a finger. */
function useBotOrder(): ReadonlyArray<string> {
  const active = useBotScreenActive();
  const live = useAtomValue(botStatuses.orderedKeysAtom);
  const [held, setHeld] = useState(live);
  const order = holdBotOrder(active ? held : null, live);
  if (order !== held) setHeld(order);
  return order;
}

/** Pets move only while their screen is the one in front and the app is open. */
export function useBotScreenActive(): boolean {
  const focused = useIsFocused();
  const inSidebar = usePaneRole() === "sidebar";
  const appActive = useAppActive();
  return (focused || inSidebar) && appActive;
}

/** The Bots section at the top of the thread list: a strip of pets, or one row when collapsed. */
export function BotsStrip(props: {
  readonly pane: "screen" | "sidebar";
  /** The list has scrolled the strip out of sight, so its pets hold still. */
  readonly scrolledAway?: boolean;
  /** Where the strip ends in the list's content, for telling when it scrolls away. */
  readonly onBottomChange?: (bottom: number) => void;
}) {
  const gt = useGT();
  const keys = useBotOrder();
  const itemWidth = useItemWidth();
  const environments = useBotEnvironments();
  const { loaded, collapsedProjectFolderKeys, toggleProjectFolder } =
    useThreadListShelfPreferences();
  const navigation = useNavigation();
  const makerEnvironment = environments[0];
  const canCreate = useAtomValue(
    makerEnvironment === undefined
      ? NO_PERMISSION_ATOM
      : serverEnvironment.createBot.permissionAtom(makerEnvironment.environmentId),
  );
  const offersCreate = environments.length > 0 && canCreate;
  const ripple = useAndroidRipple();
  if (keys.length === 0 && !offersCreate) return null;
  const collapsed = loaded && collapsedProjectFolderKeys.has(BOTS_SECTION_KEY);
  const sidebarPane = props.pane === "sidebar";
  const reportBottom = (event: LayoutChangeEvent) =>
    props.onBottomChange?.(event.nativeEvent.layout.y + event.nativeEvent.layout.height);
  if (keys.length === 0) {
    return (
      <View className="pb-1" onLayout={reportBottom}>
        <FirstBotRow pane={props.pane} />
      </View>
    );
  }
  return (
    <View className="pb-1" onLayout={reportBottom}>
      <BotsHeader
        pane={props.pane}
        keys={keys}
        collapsed={collapsed}
        onToggle={() => toggleProjectFolder(BOTS_SECTION_KEY)}
      />
      {collapsed ? null : (
        <BotsScroller
          keys={keys}
          pane={props.pane}
          itemWidth={itemWidth}
          scrolledAway={props.scrolledAway === true}
          trailing={
            offersCreate ? (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={gt`New bot`}
                onPress={() => navigation.navigate("BotCreate")}
                android_ripple={ripple}
                unstable_pressDelay={PRESS_DELAY}
                className="items-center gap-1.5"
                style={({ pressed }) => ({
                  width: itemWidth,
                  opacity: pressed && Platform.OS !== "android" ? 0.6 : 1,
                })}
              >
                <View
                  className={cn(
                    "items-center justify-center rounded-full border border-dashed",
                    sidebarPane ? "border-drawer-border" : "border-border",
                  )}
                  style={{ width: AVATAR_SIZE, height: AVATAR_SIZE }}
                >
                  <SymbolView
                    name="plus"
                    size={22}
                    tintColorClassName="accent-foreground-muted"
                    type="monochrome"
                  />
                </View>
                <Text className="text-xs text-foreground-muted" numberOfLines={1}>
                  {gt({ context: "button under the bots strip" })`New`}
                </Text>
              </Pressable>
            ) : null
          }
        />
      )}
    </View>
  );
}

/** In place of the strip while there is no bot. */
function FirstBotRow(props: { readonly pane: "screen" | "sidebar" }) {
  const gt = useGT();
  const navigation = useNavigation();
  const pet = useBotPet(null, BUILT_IN_BOT_PET_IDS[0]);
  const active = useBotScreenActive();
  const ripple = useAndroidRipple();
  const sidebarPane = props.pane === "sidebar";
  return (
    <Pressable
      accessibilityRole="button"
      onPress={() => navigation.navigate("BotCreate")}
      android_ripple={ripple}
      unstable_pressDelay={PRESS_DELAY}
      className={cn("min-h-14 flex-row items-center gap-3", sidebarPane ? "px-3" : "px-5")}
      style={({ pressed }) => ({ opacity: pressed && Platform.OS !== "android" ? 0.6 : 1 })}
    >
      <BotPetAvatar pet={pet} state="idle" size={44} motion={active ? "auto" : "still"} />
      <Text
        className={cn(
          "min-w-0 flex-1 font-t3-medium text-base",
          sidebarPane ? "text-drawer-foreground" : "text-foreground",
        )}
      >
        {gt`Make your first bot`}
      </Text>
      <SymbolView
        name="plus"
        size={18}
        tintColorClassName={
          sidebarPane ? "accent-drawer-foreground-muted" : "accent-foreground-muted"
        }
        type="monochrome"
      />
    </Pressable>
  );
}

function BotsHeader(props: {
  readonly pane: "screen" | "sidebar";
  readonly keys: ReadonlyArray<string>;
  readonly collapsed: boolean;
  readonly onToggle: () => void;
}) {
  const gt = useGT();
  const { needsYou, unread } = useAtomValue(botStatuses.totalsAtom);
  const sidebarPane = props.pane === "sidebar";
  const muted = sidebarPane ? "text-drawer-foreground-muted" : "text-foreground-muted";
  const ripple = useAndroidRipple();
  const waiting = gt`${plural(
    { count: needsYou },
    {
      one: part`${{ count: needsYou }} needs you`,
      other: part`${{ count: needsYou }} need you`,
    },
  )}`;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={
        needsYou > 0
          ? gt`Bots, ${{ waiting }}`
          : unread > 0
            ? gt`Bots, ${{ count: unread }} new`
            : gt`Bots`
      }
      accessibilityState={{ expanded: !props.collapsed }}
      onPress={props.onToggle}
      android_ripple={ripple}
      unstable_pressDelay={PRESS_DELAY}
      className={cn("min-h-11 flex-row items-center gap-2", sidebarPane ? "px-3" : "px-5")}
      style={({ pressed }) => ({ opacity: pressed && Platform.OS !== "android" ? 0.6 : 1 })}
    >
      <Text className={cn("text-xs font-t3-medium", muted)}>{gt`Bots`}</Text>
      <View className="min-w-0 flex-1 flex-row items-center">
        {props.collapsed
          ? props.keys
              .slice(0, COLLAPSED_AVATARS)
              .map((key, index) => (
                <CollapsedAvatar key={key} botKey={key} first={index === 0} pane={props.pane} />
              ))
          : null}
      </View>
      {!props.collapsed ? null : needsYou > 0 ? (
        <Text className="text-xs font-t3-medium text-warning-foreground">{waiting}</Text>
      ) : (
        <UnreadBadge count={unread} />
      )}
      <SymbolView
        name="chevron.down"
        size={12}
        tintColorClassName={
          sidebarPane ? "accent-drawer-foreground-muted" : "accent-foreground-muted"
        }
        type="monochrome"
        style={{ transform: [{ rotate: props.collapsed ? "-90deg" : "0deg" }] }}
      />
    </Pressable>
  );
}

function CollapsedAvatar(props: {
  readonly botKey: string;
  readonly first: boolean;
  readonly pane: "screen" | "sidebar";
}) {
  const entry = useBot(props.botKey);
  const { kind } = useAtomValue(botStatuses.statusAtom(props.botKey));
  const pet = useBotPet(entry?.environmentId ?? null, entry?.bot.pet ?? "");
  if (entry === null) return null;
  return (
    <View
      className={cn(
        "overflow-hidden rounded-full border-2",
        props.pane === "sidebar" ? "border-drawer bg-drawer" : "border-screen bg-screen",
      )}
      style={{ marginLeft: props.first ? 0 : -8 }}
    >
      <View style={{ opacity: kind === "offline" ? OFFLINE_OPACITY : 1 }}>
        <BotPetAvatar
          pet={pet}
          state={kind === "needs-you" ? "needs-you" : entry.bot.paused ? "sleeping" : "idle"}
          size={22}
          motion="still"
        />
      </View>
    </View>
  );
}

function BotsScroller(props: {
  readonly keys: ReadonlyArray<string>;
  readonly pane: "screen" | "sidebar";
  readonly itemWidth: number;
  readonly scrolledAway: boolean;
  readonly trailing: ReactNode;
}) {
  const { itemWidth } = props;
  const screenActive = useBotScreenActive() && !props.scrolledAway;
  // The items in view, so pets scrolled out of sight hold still.
  const [range, setRange] = useState({ first: 0, last: 5 });
  const [viewport, setViewport] = useState(0);
  const updateRange = (offset: number, width: number) => {
    if (width === 0) return;
    const first = Math.max(0, Math.floor((offset - 16) / itemWidth));
    const last = Math.ceil((offset + width) / itemWidth);
    if (first !== range.first || last !== range.last) setRange({ first, last });
  };
  return (
    <ScrollView
      horizontal
      showsHorizontalScrollIndicator={false}
      contentContainerClassName={props.pane === "sidebar" ? "gap-1 px-2 py-1" : "gap-1 px-3.5 py-1"}
      onLayout={(event: LayoutChangeEvent) => {
        setViewport(event.nativeEvent.layout.width);
        updateRange(0, event.nativeEvent.layout.width);
      }}
      scrollEventThrottle={100}
      onScroll={(event: NativeSyntheticEvent<NativeScrollEvent>) =>
        updateRange(event.nativeEvent.contentOffset.x, viewport)
      }
    >
      {props.keys.map((key, index) => (
        <BotStripItem
          key={key}
          botKey={key}
          active={screenActive && index >= range.first && index <= range.last}
          pane={props.pane}
          width={itemWidth}
        />
      ))}
      {props.trailing}
    </ScrollView>
  );
}

function BotStripItem(props: {
  readonly botKey: string;
  readonly active: boolean;
  readonly pane: "screen" | "sidebar";
  readonly width: number;
}) {
  const entry = useBot(props.botKey);
  if (entry === null) return null;
  return <BotStripPet entry={entry} {...props} />;
}

/** What a screen reader hears for a pet: its name, then the one thing that matters now. */
function useStripLabel(name: string, status: BotStatus, unreadCount: number): string {
  const gt = useGT();
  if (status.kind === "needs-you") {
    return status.oks > 0 ? gt`${{ name }}, needs your OK` : gt`${{ name }}, needs you`;
  }
  if (status.kind === "offline") return gt`${{ name }}, offline`;
  if (unreadCount > 0) {
    return gt`${plural(
      { count: unreadCount },
      {
        one: part`${{ name }}, ${{ count: unreadCount }} new message`,
        other: part`${{ name }}, ${{ count: unreadCount }} new messages`,
      },
    )}`;
  }
  if (status.kind === "working") return gt`${{ name }}, working`;
  if (status.kind === "paused") return gt`${{ name }}, paused`;
  return name;
}

function BotStripPet(props: {
  readonly entry: EnvironmentBot;
  readonly botKey: string;
  readonly active: boolean;
  readonly pane: "screen" | "sidebar";
  readonly width: number;
}) {
  const gt = useGT();
  const { entry } = props;
  const navigation = useNavigation();
  const openThread = useOpenBotThread();
  const { state, reacting, unreadCount, celebrating } = useBotPresence(entry);
  const status = useAtomValue(botStatuses.statusAtom(props.botKey));
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const machine = useBotMachineLabel(entry);
  const name = entry.bot.name;
  const label = useStripLabel(name, status, unreadCount);
  const offline = status.kind === "offline";
  const line = offline ? gt({ context: "status of a bot" })`Offline` : machine;
  const moving = props.active && !offline;
  // Unclipped, so a celebrating pet's confetti can still fly past the item.
  const ripple = useAndroidRipple();
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={label}
      accessibilityHint={gt`Long press for a quick look.`}
      onPress={() =>
        openThread({ environmentId: entry.environmentId, threadId: entry.bot.threadId })
      }
      onLongPress={() => {
        void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
        navigation.navigate("BotPeek", botRouteParams(entry));
      }}
      delayLongPress={350}
      android_ripple={ripple}
      unstable_pressDelay={PRESS_DELAY}
      className="items-center gap-1"
      style={({ pressed }) => ({
        width: props.width,
        opacity: pressed && Platform.OS !== "android" ? 0.7 : 1,
      })}
    >
      <View>
        <View style={{ opacity: offline ? OFFLINE_OPACITY : 1 }}>
          <BotPetAvatar
            pet={pet}
            state={state}
            size={AVATAR_SIZE}
            motion={moving ? "auto" : "still"}
            loop={reacting}
            confetti={moving && celebrating}
          />
        </View>
        {status.kind === "needs-you" ? (
          <NeedsYouBadge className="absolute -right-0.5 -top-0.5" />
        ) : (
          <UnreadBadge count={unreadCount} className="absolute -right-0.5 -top-0.5" />
        )}
      </View>
      <Text
        className={cn(
          "max-w-full text-xs",
          props.pane === "sidebar" ? "text-drawer-foreground" : "text-foreground",
          entry.bot.paused && "opacity-60",
        )}
        numberOfLines={1}
      >
        {name}
      </Text>
      {line === null ? null : (
        <Text
          className={cn(
            "-mt-1 max-w-full text-3xs",
            props.pane === "sidebar" ? "text-drawer-foreground-muted" : "text-foreground-muted",
          )}
          numberOfLines={1}
        >
          {line}
        </Text>
      )}
    </Pressable>
  );
}
