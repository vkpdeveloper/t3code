import { useAtomValue } from "@effect/atom-react";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import {
  type BotRoutine,
  botRoutineRestore,
  botRoutines,
} from "@t3tools/client-runtime/bot-routines";
import { DEFAULT_MORNING_BRIEF_TIME, localMorningBrief } from "@t3tools/client-runtime/bots";
import type { ScheduledTask, ScheduledTaskUpsertInput } from "@t3tools/contracts/scheduledTask";
import * as Haptics from "../../lib/haptics";
import { useGT, useLocale, useMessages } from "gt-react-native";
import { type ReactNode, useRef, useState } from "react";
import { Pressable, View } from "react-native";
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
import { ThemedSwitch } from "../../components/ui/ThemedSwitch";
import { cn } from "../../lib/cn";
import type { EnvironmentBot } from "../../state/bots";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { useSavedEnvironmentLabels } from "../../state/use-remote-environment-registry";
import { startScheduledTaskEditor } from "../settings/scheduled-task-editor-state";
import { createDraft, editDraft } from "../settings/scheduledTaskDraft";
import { describeSchedule, formatTime } from "../settings/scheduledTaskPresentation";
import { alertBotFailure } from "./botFailureAlert";
import { BotLoadState } from "./BotLoadState";
import { BotPage } from "./BotPage";
import type { BotRouteParams } from "./botRoutes";
import { useBotEnvironments } from "./botPresence";
import { useBotTimeLabel } from "./botTime";
import { BotTimePicker } from "./BotTimeRow";
import { showBotToast } from "./BotToast";
import { useBotChanges } from "./useBotChanges";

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
  const routines = botRoutines(tasks.data?.tasks ?? [], entry.bot.threadId);
  const edit = (task: ScheduledTask) => {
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
      <ListSection>
        <MorningBriefRow entry={entry} />
      </ListSection>
      {tasks.error !== null || tasks.data === null ? (
        <BotLoadState query={tasks} />
      ) : routines.length === 0 ? (
        <EmptyState
          variant="plain"
          title={gt`No routines yet`}
          detail={gt`Ask the bot in chat, or add one here.`}
        />
      ) : null}
      <ListSection separated>
        {routines.map((routine) => (
          <RoutineRow
            key={routine.task.id}
            entry={entry}
            routine={routine}
            timeZone={tasks.data?.timeZone}
            onEdit={() => edit(routine.task)}
          />
        ))}
        <ListActionRow icon="plus" label={gt`Add a routine`} disabled={!canAdd} onPress={add} />
      </ListSection>
    </>
  );
}

/** A name over its lines, a menu and a switch at the end; a tap beside them opens it. */
function SwitchedRow(props: {
  readonly title: string;
  readonly detail: string | null;
  /** How it last went, under the detail. */
  readonly result?: { readonly text: string; readonly failed: boolean } | null;
  readonly on: boolean;
  readonly disabled: boolean;
  readonly menu?: ReactNode;
  readonly onSwitch: (on: boolean) => void;
  readonly onPress?: () => void;
}) {
  const { result } = props;
  return (
    <View className="min-h-14 flex-row items-center gap-1 bg-grouped-card pe-4">
      <Pressable
        accessibilityRole="button"
        accessibilityState={{ disabled: props.onPress === undefined }}
        disabled={props.onPress === undefined}
        onPress={props.onPress}
        className="min-h-14 min-w-0 flex-1 justify-center gap-1 py-3 ps-4 active:opacity-70"
      >
        <Text className="text-base text-foreground" numberOfLines={2}>
          {props.title}
        </Text>
        {props.detail === null ? null : (
          <Text className="text-sm text-foreground-muted">{props.detail}</Text>
        )}
        {result == null ? null : (
          <Text
            className={cn(
              "text-sm",
              result.failed ? "text-danger-foreground" : "text-foreground-muted",
            )}
            numberOfLines={3}
          >
            {result.text}
          </Text>
        )}
      </Pressable>
      {props.menu}
      <ThemedSwitch
        accessibilityLabel={props.title}
        value={props.on}
        disabled={props.disabled}
        onValueChange={props.onSwitch}
      />
    </View>
  );
}

function MorningBriefRow(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { bot, save } = useBotChanges(props.entry);
  const canChange = useAtomValue(
    serverEnvironment.updateBot.permissionAtom(props.entry.environmentId),
  );
  const [picking, setPicking] = useState(false);
  const time = bot.morningBrief?.time ?? null;
  const setTime = (next: string) => void save({ morningBrief: localMorningBrief(next) });
  return (
    <>
      <SwitchedRow
        title={gt`Morning brief`}
        detail={time === null ? null : gt`Every day at ${{ time: formatTime(time) }}`}
        on={time !== null}
        disabled={!canChange}
        onSwitch={(on) => {
          setPicking(false);
          if (on) setTime(DEFAULT_MORNING_BRIEF_TIME);
          else void save({ morningBrief: null });
        }}
        {...(time === null || !canChange
          ? {}
          : { onPress: () => setPicking((current) => !current) })}
      />
      {picking && time !== null && canChange ? (
        <BotTimePicker value={time} onChange={setTime} onClose={() => setPicking(false)} />
      ) : null}
    </>
  );
}

function useLastResult(routine: BotRoutine) {
  const gt = useGT();
  const timeLabel = useBotTimeLabel();
  const { lastResult, lastRunAt, lastError } = routine;
  if (lastResult === "queued") {
    return { text: gt({ context: "status of a routine" })`Waiting to start`, failed: false };
  }
  if (lastResult === "running") {
    return { text: gt({ context: "status of a routine" })`Running`, failed: false };
  }
  if (lastResult === "never" || lastRunAt === null) return null;
  const time = timeLabel(lastRunAt);
  if (lastResult === "succeeded") {
    return { text: gt({ context: "a routine's last run" })`Done ${{ time }}`, failed: false };
  }
  const failed = gt({ context: "a routine's last run" })`Failed ${{ time }}`;
  return { text: lastError === null ? failed : `${failed} · ${lastError}`, failed: true };
}

/** A routine: when it runs, how it last went, a switch, and its moves on a menu or a swipe. */
function RoutineRow(props: {
  readonly entry: EnvironmentBot;
  readonly routine: BotRoutine;
  readonly timeZone: string | undefined;
  readonly onEdit: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const locale = useLocale();
  const { environmentId } = props.entry;
  const { task } = props.routine;
  const swipeable = useRef<SwipeableMethods>(null);
  const result = useLastResult(props.routine);
  const canChange = useAtomValue(
    serverEnvironment.upsertScheduledTask.permissionAtom(environmentId),
  );
  const setEnabled = useAtomCommand(
    serverEnvironment.setScheduledTaskEnabled,
    "bot routine switch",
  );
  const runNow = useAtomCommand(serverEnvironment.runScheduledTaskNow, "bot routine run");
  const deleteTask = useAtomCommand(serverEnvironment.deleteScheduledTask, "bot routine delete");
  const saveTask = useAtomCommand(serverEnvironment.upsertScheduledTask, "bot routine restore");
  // Holds until the task itself changes, so the switch does not jump back while it saves.
  const [switched, setSwitched] = useState<{ on: boolean; updatedAt: string } | null>(null);
  const on = switched?.updatedAt === task.updatedAt ? switched.on : task.enabled;

  const setOn = async (next: boolean) => {
    setSwitched({ on: next, updatedAt: task.updatedAt });
    const saved = await setEnabled({ environmentId, input: { id: task.id, enabled: next } });
    if (saved._tag === "Success") return;
    setSwitched(null);
    alertBotFailure(gt`Could not change the routine`, saved, m);
  };
  const run = async () => {
    const started = await runNow({ environmentId, input: { id: task.id } });
    alertBotFailure(gt`Could not run the routine`, started, m);
  };
  const deleteNow = async (restore: ScheduledTaskUpsertInput | null) => {
    void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
    const deleted = await deleteTask({ environmentId, input: { id: task.id } });
    if (deleted._tag !== "Success") {
      alertBotFailure(gt`Could not delete the routine`, deleted, m);
      return;
    }
    if (restore === null) return;
    showBotToast({
      message: gt`Routine deleted`,
      undo: () => {
        void saveTask({ environmentId, input: restore }).then((restored) =>
          alertBotFailure(gt`Could not bring the routine back`, restored, m),
        );
      },
    });
  };
  const remove = () => {
    const restore = botRoutineRestore(task);
    if (restore !== null) {
      void deleteNow(restore);
      return;
    }
    void Dialog.confirm({
      title: gt`Delete this routine?`,
      message: gt`Its web address stops working for good.`,
      confirmText: gt({ context: "verb, confirm button" })`Delete`,
      destructive: true,
      onConfirm: () => void deleteNow(null),
    });
  };
  const actions = [
    ...(task.schedule.type === "webhook"
      ? []
      : [{ id: "run", title: gt`Run now`, attributes: { disabled: !canChange } }]),
    { id: "edit", title: gt`Edit` },
    { id: "delete", title: gt`Delete`, attributes: { destructive: true, disabled: !canChange } },
  ];
  const row = (
    <SwitchedRow
      title={task.title}
      detail={task.blockedByPolicy ?? describeSchedule(task, props.timeZone, m, locale)}
      result={result}
      on={on}
      disabled={!canChange}
      onSwitch={(next) => void setOn(next)}
      onPress={props.onEdit}
      menu={
        <Menu
          actions={actions}
          onPressAction={({ nativeEvent }) => {
            if (nativeEvent.event === "run") void run();
            else if (nativeEvent.event === "edit") props.onEdit();
            else if (nativeEvent.event === "delete") remove();
          }}
        >
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={gt`Actions for ${{ title: task.title }}`}
            className="size-11 items-center justify-center active:opacity-60"
          >
            <SymbolView
              name="ellipsis"
              size={18}
              tintColorClassName="accent-icon"
              type="monochrome"
            />
          </Pressable>
        </Menu>
      }
    />
  );
  if (!canChange) return row;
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
        remove();
      }}
    >
      {row}
    </ReanimatedSwipeable>
  );
}
