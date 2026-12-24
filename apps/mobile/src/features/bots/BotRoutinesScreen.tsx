import { useAtomValue } from "@effect/atom-react";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import type { ScheduledTask } from "@t3tools/contracts/scheduledTask";
import * as Haptics from "../../lib/haptics";
import { useGT, useMessages } from "gt-react-native";
import { useRef } from "react";
import { View } from "react-native";
import ReanimatedSwipeable, {
  type SwipeableMethods,
} from "react-native-gesture-handler/ReanimatedSwipeable";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { EmptyState } from "../../components/ui/EmptyState";
import * as Dialog from "../../components/ui/Dialog";
import { ListActionRow } from "../../components/ui/ListActionRow";
import { ListSection } from "../../components/ui/ListSection";
import { Menu } from "../../components/ui/Menu";
import { NavigationRow } from "../../components/ui/NavigationRow";
import { useNowMinuteMs } from "../../lib/clock";
import type { EnvironmentBot } from "../../state/bots";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { useSavedEnvironmentLabels } from "../../state/use-remote-environment-registry";
import { startScheduledTaskEditor } from "../settings/scheduled-task-editor-state";
import { createDraft, editDraft } from "../settings/scheduledTaskDraft";
import { formatNextScheduledTaskRun } from "../settings/scheduledTaskPresentation";
import { alertBotFailure } from "./botFailureAlert";
import { BotPage } from "./BotPage";
import type { BotRouteParams } from "./botRoutes";
import { useBotEnvironments } from "./botPresence";

export function BotRoutinesScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Routines`}>
      {(entry) => <BotRoutinesBody entry={entry} />}
    </BotPage>
  );
}

function BotRoutinesBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { entry } = props;
  const navigation = useNavigation();
  const environments = useBotEnvironments();
  const savedLabels = useSavedEnvironmentLabels();
  const environmentLabel =
    environments.find((environment) => environment.environmentId === entry.environmentId)?.label ??
    savedLabels.get(entry.environmentId) ??
    gt`Machine`;
  const tasks = useEnvironmentQuery(
    serverEnvironment.scheduledTasksLive({ environmentId: entry.environmentId, input: {} }),
  );
  const canAdd = useAtomValue(
    serverEnvironment.upsertScheduledTask.permissionAtom(entry.environmentId),
  );
  const canDelete = useAtomValue(
    serverEnvironment.deleteScheduledTask.permissionAtom(entry.environmentId),
  );
  const routines = (tasks.data?.tasks ?? []).filter((task) => task.threadId === entry.bot.threadId);
  const open = (task: ScheduledTask) => {
    startScheduledTaskEditor({
      environmentId: entry.environmentId,
      environmentLabel,
      draft: editDraft(task),
    });
    navigation.navigate("SettingsScheduledTaskEdit");
  };
  const add = () => {
    startScheduledTaskEditor({
      environmentId: entry.environmentId,
      environmentLabel,
      // A routine continues the bot's own chat.
      draft: {
        ...createDraft(entry.bot.projectId, entry.bot.modelSelection),
        threadId: entry.bot.threadId,
        threadMode: "continue",
      },
    });
    navigation.navigate("SettingsScheduledTaskNew");
  };
  return (
    <>
      {tasks.error !== null ? (
        <Text className="px-1 text-sm text-danger-foreground">{tasks.error}</Text>
      ) : null}
      {tasks.data !== null && routines.length === 0 ? (
        <EmptyState
          variant="plain"
          title={gt`No routines yet`}
          detail={gt`Ask the bot in chat, or add one here.`}
        />
      ) : null}
      <ListSection
        footer={
          canDelete && routines.length > 0 ? gt`Swipe a routine left to delete it.` : undefined
        }
      >
        {routines.map((task, index) => (
          <RoutineRow
            key={task.id}
            entry={entry}
            task={task}
            first={index === 0}
            canDelete={canDelete}
            onOpen={() => open(task)}
          />
        ))}
        <View className={routines.length === 0 ? undefined : "border-t border-border-subtle"}>
          <ListActionRow icon="plus" label={gt`Add a routine`} disabled={!canAdd} onPress={add} />
        </View>
      </ListSection>
    </>
  );
}

/** A routine: when it runs next, opens its editor, and deletes from a swipe or a long press. */
function RoutineRow(props: {
  readonly entry: EnvironmentBot;
  readonly task: ScheduledTask;
  readonly first: boolean;
  readonly canDelete: boolean;
  readonly onOpen: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const nowMs = useNowMinuteMs();
  const swipeable = useRef<SwipeableMethods>(null);
  const { entry, task, canDelete } = props;
  const remove = useAtomCommand(serverEnvironment.deleteScheduledTask, "bot routine delete");
  const confirmDelete = () =>
    Dialog.confirm({
      title: gt`Delete this routine?`,
      message: task.title,
      confirmText: gt({ context: "verb, confirm button" })`Delete`,
      destructive: true,
      onConfirm: () =>
        void remove({ environmentId: entry.environmentId, input: { id: task.id } }).then((result) =>
          alertBotFailure(gt`Could not delete the routine`, result, m),
        ),
    });
  const row = (
    <Menu
      actions={[
        {
          id: "delete",
          title: gt`Delete`,
          attributes: { destructive: true, disabled: !canDelete },
        },
      ]}
      shouldOpenOnLongPress
      onPressAction={({ nativeEvent }) => {
        if (nativeEvent.event === "delete") confirmDelete();
      }}
    >
      <NavigationRow
        title={task.title}
        subtitle={
          !task.enabled
            ? gt({ context: "status of a routine" })`Paused`
            : task.nextRunAt === null
              ? null
              : formatNextScheduledTaskRun(task.nextRunAt, nowMs, m)
        }
        className={
          props.first ? "bg-grouped-card" : "border-t border-border-subtle bg-grouped-card"
        }
        accessibilityActions={canDelete ? [{ name: "delete", label: gt`Delete` }] : []}
        onAccessibilityAction={(event) => {
          if (event.nativeEvent.actionName === "delete") confirmDelete();
        }}
        onPress={props.onOpen}
      />
    </Menu>
  );
  if (!canDelete) return row;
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
        void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
        confirmDelete();
      }}
    >
      {row}
    </ReanimatedSwipeable>
  );
}
