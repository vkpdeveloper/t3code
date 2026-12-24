import { useAtomValue } from "@effect/atom-react";
import * as Atom from "effect/reactivity/Atom";
import { Text, View } from "nitro-ui-renderer";

import { type EnvironmentBot, useEnvironmentBots } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { BotGuestAvatar } from "../bots/BotGuestAvatar.tsx";

// Set while a share waits for the project picker to say where it goes: a bot, or null for the new
// chat the picker is open over.
const shareDestinationAtom = Atom.make<{
  readonly choose: (entry: EnvironmentBot | null) => void;
} | null>(null).pipe(Atom.keepAlive, Atom.withLabel("nitro:share-destination"));

/** Offers the bots in the project picker until {@linkcode chooseShareDestination} is called. */
export function waitForShareDestination(): Promise<EnvironmentBot | null> {
  return new Promise((choose) => appAtomRegistry.set(shareDestinationAtom, { choose }));
}

/** Sends the waiting share to a bot, or with null to the new chat; does nothing without one. */
export function chooseShareDestination(entry: EnvironmentBot | null): void {
  const waiting = appAtomRegistry.get(shareDestinationAtom);
  if (waiting === null) return;
  appAtomRegistry.set(shareDestinationAtom, null);
  waiting.choose(entry);
}

const NO_BOTS: ReadonlyArray<EnvironmentBot> = [];

/**
 * Bots that can take the share the picker is open for; none without one. The saved list counts, so
 * a share that launches the app offers bots before their machines connect.
 */
export function useShareBots(): ReadonlyArray<EnvironmentBot> {
  const bots = useEnvironmentBots();
  return useAtomValue(shareDestinationAtom) === null ? NO_BOTS : bots;
}

/** The share picker's bot rows, listed ahead of projects. */
export function ShareBotDestinations(props: {
  readonly bots: ReadonlyArray<EnvironmentBot>;
  readonly onChoose: (entry: EnvironmentBot) => void;
}) {
  const theme = useTheme();
  return (
    <GroupedSection>
      {props.bots.map((entry) => (
        <Pressable
          key={`${entry.environmentId}:${entry.bot.id}`}
          onPress={() => props.onChoose(entry)}
          layout={{
            flexDirection: "row",
            alignItems: "center",
            gap: 13,
            minHeight: 56,
            paddingLeft: 16,
            paddingRight: 16,
            paddingTop: 10,
            paddingBottom: 10,
          }}
        >
          <BotGuestAvatar environmentId={entry.environmentId} pet={entry.bot.pet} size={28} />
          <View layout={{ flex: 1, minWidth: 0 }}>
            <Text
              fontSize={16}
              fontWeight="bold"
              color={theme.foreground}
              numberOfLines={1}
              iosRenderer="label"
              ellipsizeMode="tail"
            >
              {entry.bot.name}
            </Text>
          </View>
          <Icon name="chevron.right" size={12} color={theme.chevron} />
        </Pressable>
      ))}
    </GroupedSection>
  );
}
