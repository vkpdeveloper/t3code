import { useAtomValue } from "@effect/atom-react";
import { StackActions, useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { BOT_WATCH_GOAL_MAX_LENGTH, type Bot } from "@t3tools/contracts/bot";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { Platform, ScrollView, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { AppBar } from "../../components/ui/AppBar";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { ListChoiceRow } from "../../components/ui/ListChoiceRow";
import { ListSection } from "../../components/ui/ListSection";
import { ScreenContent } from "../../components/ui/ScreenContent";
import { SheetHeader } from "../../components/ui/SheetHeader";
import { NativeStackScreenOptions } from "../../native/StackHeader";
import { botSessionFor, type EnvironmentBot, useEnvironmentBots } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { alertBotFailure } from "./botFailureAlert";
import { BotTextField } from "./BotFormFields";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petSprites";

export type BotWatchParams = {
  readonly environmentId: string;
  readonly threadId: string;
  /** Edits the goal of this bot's watch instead of picking a bot. */
  readonly botId?: string;
};

/**
 * Hands a thread to a bot, with an optional goal it follows the thread up toward. A bot on
 * another machine watches it over that machine's link.
 */
export function BotWatchSheet({ route }: StaticScreenProps<BotWatchParams>) {
  const gt = useGT();
  const m = useMessages();
  const navigation = useNavigation();
  const insets = useSafeAreaInsets();
  const environmentId = EnvironmentId.make(route.params.environmentId);
  const threadId = ThreadId.make(route.params.threadId);
  const local = useEnvironmentBots().filter((entry) => entry.bot.threadId !== threadId);
  const editing =
    route.params.botId === undefined
      ? undefined
      : local.find((entry) => entry.bot.id === route.params.botId);
  const [picked, setPicked] = useState<Bot["id"] | null>(null);
  const chosen =
    editing ??
    local.find((entry) => entry.bot.id === picked) ??
    local.find((entry) => botSessionFor(entry, threadId)?.watching !== true) ??
    local[0];
  const [goal, setGoal] = useState(() => (editing && botSessionFor(editing, threadId)?.goal) ?? "");
  const [saving, setSaving] = useState(false);
  const watch = useAtomCommand(serverEnvironment.watchBotThread, "bot watch thread");
  const canWatch = useAtomValue(
    serverEnvironment.watchBotThread.permissionAtom(chosen?.environmentId ?? environmentId),
  );
  const canCreate = useAtomValue(serverEnvironment.createBot.permissionAtom(environmentId));
  const close = () => navigation.goBack();
  const title = editing === undefined ? gt`Watch with a bot` : gt`Edit goal`;

  const submit = async () => {
    if (chosen === undefined || saving) return;
    setSaving(true);
    const trimmed = goal.trim();
    const result = await watch({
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
      if (navigation.isFocused()) close();
      return;
    }
    alertBotFailure(
      editing === undefined ? gt`Could not start watching` : gt`Could not save the goal`,
      result,
      m,
    );
  };
  const confirm = {
    label:
      editing === undefined
        ? gt({ context: "verb, hands the thread to a bot" })`Watch`
        : gt({ context: "verb, saves a goal" })`Save`,
    onPress: () => void submit(),
    disabled: chosen === undefined || !canWatch,
    loading: saving,
  };

  const content = (
    <ScrollView
      className="flex-1"
      keyboardShouldPersistTaps="handled"
      contentInsetAdjustmentBehavior={Platform.OS === "ios" ? "automatic" : "never"}
      contentContainerClassName="gap-5 px-4 pt-4"
      contentContainerStyle={{ paddingBottom: Math.max(insets.bottom, 16) + 8 }}
    >
      {chosen === undefined ? (
        <View className="items-start gap-3">
          <Text className="text-sm text-foreground-muted">{gt`No bots yet.`}</Text>
          {canCreate ? (
            <Button
              label={gt`Make a bot`}
              tone="primary"
              onPress={() => navigation.dispatch(StackActions.replace("BotCreate"))}
            />
          ) : null}
        </View>
      ) : (
        <>
          {editing === undefined ? (
            <ListSection>
              {local.map((entry, index) => (
                <BotChoice
                  key={entry.bot.id}
                  entry={entry}
                  separated={index > 0}
                  selected={entry.bot.id === chosen.bot.id}
                  onPress={() => setPicked(entry.bot.id)}
                />
              ))}
            </ListSection>
          ) : null}
          <ListSection>
            <BotTextField
              label={gt`Goal`}
              value={goal}
              onChange={setGoal}
              maxLength={BOT_WATCH_GOAL_MAX_LENGTH}
              placeholder={gt`Until when? (optional)`}
              multiline
              disabled={saving}
            />
          </ListSection>
        </>
      )}
    </ScrollView>
  );

  if (Platform.OS === "ios") {
    return (
      <View collapsable={false} className="flex-1 bg-sheet">
        <SheetHeader presentation="native" title={title} onCancel={close} confirm={confirm} />
        {content}
      </View>
    );
  }

  return (
    <View collapsable={false} className="flex-1 bg-header">
      <NativeStackScreenOptions options={{ sheetCornerRadius: 28 }} />
      <AppBar sheet title={title} hideBottomBorder onBack={close} confirm={confirm} />
      <ScreenContent>{content}</ScreenContent>
    </View>
  );
}

function BotChoice(props: {
  readonly entry: EnvironmentBot;
  readonly separated: boolean;
  readonly selected: boolean;
  readonly onPress: () => void;
}) {
  const gt = useGT();
  const pet = useBotPet(props.entry.environmentId, props.entry.bot.pet);
  return (
    <ListChoiceRow
      label={props.entry.bot.name}
      {...(props.entry.bot.paused
        ? { description: gt({ context: "status of a bot" })`Paused` }
        : {})}
      leading={<BotPetAvatar pet={pet} state="idle" size={28} motion="still" />}
      selected={props.selected}
      separated={props.separated}
      onPress={props.onPress}
    />
  );
}
