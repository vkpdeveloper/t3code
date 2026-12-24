import { useAtomValue } from "@effect/atom-react";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import type { BotSkill } from "@t3tools/contracts/bot";
import * as Haptics from "../../lib/haptics";
import { part, plural, useGT, useMessages } from "gt-react-native";
import { useRef } from "react";
import { Pressable, View } from "react-native";
import ReanimatedSwipeable, {
  type SwipeableMethods,
} from "react-native-gesture-handler/ReanimatedSwipeable";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import * as Dialog from "../../components/ui/Dialog";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListSection } from "../../components/ui/ListSection";
import { RefreshControl } from "../../components/ui/RefreshControl";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import { tryOpenExternalUrl } from "../../lib/openExternalUrl";
import { scopedThreadKey } from "../../lib/scopedEntities";
import type { EnvironmentBot } from "../../state/bots";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { appendComposerDraftText } from "../../state/use-composer-drafts";
import { usePullToRefresh } from "../../state/use-pull-to-refresh";
import { fileRoutePathSegments } from "../files/filePath";
import { alertBotFailure } from "./botFailureAlert";
import { BotLoadState } from "./BotLoadState";
import { BotPage } from "./BotPage";
import { useOpenBotThread, type BotRouteParams } from "./botRoutes";

export function BotSkillsScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Skills`} scrolls>
      {(entry) => <BotSkillsBody entry={entry} />}
    </BotPage>
  );
}

function BotSkillsBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const { entry } = props;
  const insets = useSafeAreaInsets();
  const navigation = useNavigation();
  const skillsAtom = serverEnvironment.botSkills({
    environmentId: entry.environmentId,
    input: { botId: entry.bot.id },
  });
  const skills = useEnvironmentQuery(skillsAtom);
  const pull = usePullToRefresh(skillsAtom);
  const canDelete = useAtomValue(
    serverEnvironment.deleteBotSkill.permissionAtom(entry.environmentId),
  );
  const deleteSkill = useAtomCommand(serverEnvironment.deleteBotSkill, "bot skill delete");

  const open = (skill: BotSkill) =>
    navigation.navigate("ThreadFile", {
      environmentId: String(entry.environmentId),
      threadId: String(entry.bot.threadId),
      path: fileRoutePathSegments(skill.path),
    });
  const confirmDelete = (skill: BotSkill) => {
    void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
    Dialog.confirm({
      title: gt`Delete the skill "${{ name: skill.name }}"?`,
      message: gt`${{ name: entry.bot.name }} will not be able to do this any more. The skill's saved data stays.`,
      confirmText: gt`Delete`,
      destructive: true,
      onConfirm: () => {
        void deleteSkill({
          environmentId: entry.environmentId,
          input: { botId: entry.bot.id, name: skill.name },
        }).then((result) => {
          if (result._tag === "Success") skills.refresh();
          else alertBotFailure(gt`Could not delete the skill`, result, m);
        });
      },
    });
  };

  const list = skills.data?.skills ?? [];
  return (
    <ScreenScrollView
      contentInsetAdjustmentBehavior="automatic"
      contentContainerClassName="gap-3 px-4 pt-3"
      contentContainerStyle={{ paddingBottom: insets.bottom + 24 }}
      refreshControl={
        <RefreshControl refreshing={pull.refreshing} onRefresh={() => void pull.onRefresh()} />
      }
    >
      <BotLoadState query={skills} />
      {skills.data !== null && list.length === 0 ? <NoSkills entry={entry} /> : null}
      {list.length > 0 ? (
        <ListSection footer={canDelete ? gt`Swipe a skill left to delete it.` : undefined}>
          {list.map((skill, index) => (
            <SkillRow
              key={skill.name}
              skill={skill}
              first={index === 0}
              canDelete={canDelete}
              onOpen={() => open(skill)}
              onDelete={() => confirmDelete(skill)}
            />
          ))}
        </ListSection>
      ) : null}
    </ScreenScrollView>
  );
}

function NoSkills(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { bot, environmentId } = props.entry;
  const openThread = useOpenBotThread();
  const teach = () => {
    appendComposerDraftText(
      scopedThreadKey(environmentId, bot.threadId),
      gt({ context: "start of a message to a bot; what it should learn follows" })`Learn how to `,
    );
    openThread({ environmentId, threadId: bot.threadId });
  };
  return (
    <View className="gap-3">
      <EmptyState variant="plain" title={gt`No skills yet`} />
      <Button label={gt`Teach it something`} tone="primary" fullWidth onPress={teach} />
      <Button
        label={gt`Browse skills`}
        fullWidth
        onPress={() => void tryOpenExternalUrl("https://skills.sh")}
      />
    </View>
  );
}

function SkillRow(props: {
  readonly skill: BotSkill;
  readonly first: boolean;
  readonly canDelete: boolean;
  readonly onOpen: () => void;
  readonly onDelete: () => void;
}) {
  const gt = useGT();
  const swipeable = useRef<SwipeableMethods>(null);
  const { skill } = props;
  const uses = gt`${plural(
    { count: skill.uses },
    {
      one: part`${{ count: skill.uses }} use`,
      other: part`${{ count: skill.uses }} uses`,
    },
  )}`;
  const row = (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`${skill.name}, ${uses}`}
      accessibilityActions={props.canDelete ? [{ name: "delete", label: gt`Delete` }] : []}
      onAccessibilityAction={(event) => {
        if (event.nativeEvent.actionName === "delete") props.onDelete();
      }}
      onPress={props.onOpen}
      android_ripple={{ color: "rgba(127,127,127,0.15)" }}
      className={
        props.first
          ? "flex-row items-center gap-3 bg-grouped-card px-4 py-3"
          : "flex-row items-center gap-3 border-t border-border-subtle bg-grouped-card px-4 py-3"
      }
    >
      <SymbolView name="cube" size={18} tintColorClassName="accent-icon-muted" />
      <View className="min-w-0 flex-1 gap-0.5">
        <Text className="text-base text-foreground" numberOfLines={1}>
          {skill.name}
        </Text>
        {skill.description === "" ? null : (
          <Text className="text-xs text-foreground-muted" numberOfLines={2}>
            {skill.description}
          </Text>
        )}
      </View>
      <Text className="text-sm text-foreground-muted tabular-nums">{uses}</Text>
    </Pressable>
  );
  if (!props.canDelete) return row;
  return (
    <ReanimatedSwipeable
      friction={1.4}
      rightThreshold={72}
      overshootRight={false}
      renderRightActions={() => (
        <View className="w-24 items-center justify-center bg-danger">
          <SymbolView name="trash" size={20} tintColorClassName="accent-white" type="monochrome" />
        </View>
      )}
      ref={swipeable}
      onSwipeableOpen={() => {
        swipeable.current?.close();
        props.onDelete();
      }}
    >
      {row}
    </ReanimatedSwipeable>
  );
}
