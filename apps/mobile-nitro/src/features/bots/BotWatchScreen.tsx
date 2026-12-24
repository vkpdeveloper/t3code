import { useAtomValue } from "@effect/atom-react";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { BotId } from "@t3tools/contracts/baseSchemas";
import { BOT_WATCH_GOAL_MAX_LENGTH } from "@t3tools/contracts/bot";
import { msg } from "gt-i18n";
import { useState } from "react";
import { useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { openAppLink } from "../../navigation/rootNavigation.ts";
import type { DetailRoutes } from "../../routes.ts";
import { botSessionFor, type EnvironmentBot, useEnvironmentBots } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { dismissKeyboard } from "../../ui/uikit.ts";
import { BotGuestAvatar } from "./BotGuestAvatar.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotTextField } from "./BotFormFields.tsx";

/**
 * Hands a thread to a bot, with an optional goal it follows the thread up toward. A bot on
 * another machine watches it over that machine's link.
 */
export function BotWatchScreen() {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const bottomInset = useBottomInset();
  const navigation = useNavigation();
  const { environmentId, threadId, botId } = useRoute().params as DetailRoutes["BotWatch"];
  const local = useEnvironmentBots().filter((entry) => entry.bot.threadId !== threadId);
  const editing = botId === undefined ? undefined : local.find((entry) => entry.bot.id === botId);
  const [picked, setPicked] = useState<BotId | null>(null);
  const chosen =
    editing ??
    local.find((entry) => entry.bot.id === picked) ??
    local.find((entry) => botSessionFor(entry, threadId)?.watching !== true) ??
    local[0];
  const [goal, setGoal] = useState(() => (editing && botSessionFor(editing, threadId)?.goal) ?? "");
  const [saving, setSaving] = useState(false);
  const canWatch = useAtomValue(
    serverEnvironment.watchBotThread.permissionAtom(chosen?.environmentId ?? environmentId),
  );
  const canCreate = useAtomValue(serverEnvironment.createBot.permissionAtom(environmentId));

  const submit = async () => {
    if (chosen === undefined || saving) return;
    setSaving(true);
    const trimmed = goal.trim();
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.watchBotThread, {
      environmentId: chosen.environmentId,
      input: {
        botId: chosen.bot.id,
        threadId,
        ...(chosen.environmentId === environmentId ? {} : { environmentId }),
        watching: true,
        goal: trimmed === "" ? null : trimmed,
      },
    });
    setSaving(false);
    if (result._tag === "Success") {
      // Dismissed meanwhile, a plain goBack would pop the screen underneath instead.
      if (!navigation.isFocused()) return;
      dismissKeyboard();
      navigation.goBack();
      return;
    }
    alertBotFailure(
      editing === undefined
        ? m(msg("Could not start watching"))
        : m(msg("Could not save the goal")),
      result,
      m,
    );
  };

  return (
    <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
      <NavigationBar
        title={{
          text: editing === undefined ? m(msg("Watch with a bot")) : m(msg("Edit goal")),
        }}
      />
      <ScrollPage
        lazy
        gap={20}
        paddingTop={8}
        paddingBottom={bottomInset + 24}
        paddingHorizontal={20}
        background={theme.screen}
      >
        {chosen === undefined ? (
          <View key="none" layout={{ alignItems: "flex-start", gap: 12 }}>
            <Text fontSize={size("footnote")} color={theme.muted}>
              {m(msg("No bots yet."))}
            </Text>
            {canCreate ? (
              <Button
                label={m(msg("Make a bot"))}
                tone="primary"
                onPress={() => {
                  navigation.goBack();
                  openAppLink({ kind: "bot-new" });
                }}
              />
            ) : null}
          </View>
        ) : (
          <>
            {editing === undefined ? (
              <GroupedSection key="bots">
                {local.map((entry) => (
                  <BotChoice
                    key={`${entry.environmentId}:${entry.bot.id}`}
                    entry={entry}
                    selected={entry.bot.id === chosen.bot.id}
                    onPress={() => setPicked(entry.bot.id)}
                  />
                ))}
              </GroupedSection>
            ) : null}
            <GroupedSection key="goal">
              <BotTextField
                label={m(msg("Goal"))}
                value={goal}
                onChange={setGoal}
                maxLength={BOT_WATCH_GOAL_MAX_LENGTH}
                placeholder={m(msg("Until when? (optional)"))}
                multiline
                disabled={saving}
              />
            </GroupedSection>
            <Button
              key="confirm"
              label={
                editing === undefined
                  ? m(msg({ context: "verb, hands the thread to a bot" })`Watch`)
                  : m(msg({ context: "verb, saves a goal" })`Save`)
              }
              tone="primary"
              fullWidth
              disabled={!canWatch}
              loading={saving}
              onPress={() => void submit()}
            />
          </>
        )}
      </ScrollPage>
    </View>
  );
}

function BotChoice(props: {
  readonly entry: EnvironmentBot;
  readonly selected: boolean;
  readonly onPress: () => void;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <Pressable
      onPress={props.onPress}
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: rem(0.75),
        minHeight: rem(3.5),
        paddingLeft: rem(1),
        paddingRight: rem(1),
        paddingTop: rem(0.5),
        paddingBottom: rem(0.5),
      }}
    >
      <BotGuestAvatar
        environmentId={props.entry.environmentId}
        pet={props.entry.bot.pet}
        size={28}
      />
      <Text
        fontSize={size("body")}
        color={theme.foreground}
        numberOfLines={1}
        ellipsizeMode="tail"
        iosRenderer="core-text"
        layout={{ flex: 1, minWidth: 0 }}
      >
        {props.entry.bot.name}
      </Text>
      {props.entry.bot.paused ? (
        <Text fontSize={size("footnote")} color={theme.muted}>
          {m(msg({ context: "status of a bot" })`Paused`)}
        </Text>
      ) : null}
      {props.selected ? <Icon name="checkmark" size={17} color={theme.primaryText} /> : null}
    </Pressable>
  );
}
