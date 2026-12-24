import { useAtomValue } from "@effect/atom-react";
import {
  type BotRoutine,
  botRoutineRestore,
  botRoutines,
} from "@t3tools/client-runtime/bot-routines";
import { DEFAULT_MORNING_BRIEF_TIME, localMorningBrief } from "@t3tools/client-runtime/bots";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { msg } from "gt-i18n";
import { type ReactNode, useState } from "react";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { type MessageResolver, useLocale, useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams, TaskEditorRoutes } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { useEnvironmentQuery } from "../../state/query.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { SwipeActions } from "../../ui/SwipeActions.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { confirm, impactHaptic, pickTime } from "../../ui/uikit.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { Switch } from "../../ui/Switch.tsx";
import { EllipsisMenu } from "../settings/EllipsisMenu.tsx";
import {
  createDraft,
  readScheduledTaskEditorSession,
  setScheduledTaskEditorSession,
} from "../settings/scheduledTaskDraft.ts";
import { describeSchedule, formatTime } from "../settings/scheduledTaskForm.ts";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotLoadState } from "./BotLoadState.tsx";
import { BotPage } from "./BotPage.tsx";
import { BotProfilePageList } from "./BotProfilePageList.tsx";
import { showUndoToast } from "./botUndoToast.ts";
import { upcomingTime } from "./chatTime.ts";
import { useBotChanges } from "./useBotChanges.ts";

export function BotRoutinesScreen() {
  const m = useMessages();
  return (
    <BotPage params={useRoute().params as BotRouteParams} title={() => m(msg("Routines"))} scrolls>
      {(entry) => <BotRoutinesBody entry={entry} />}
    </BotPage>
  );
}

type Navigation = StackNavigationProp<TaskEditorRoutes>;

/** Opens the editor on a new routine, which continues the bot's own chat. */
function openNewRoutine({ bot, environmentId }: EnvironmentBot, navigation: Navigation) {
  // The editor keeps a draft already stored under its key, which is this one for a new task.
  const key = `${environmentId}:new`;
  const stored = readScheduledTaskEditorSession();
  // Its inputs are uncontrolled, so an editor still open in Settings keeps what was typed there.
  const open = stored?.key === key ? stored : null;
  const blank = createDraft(bot.projectId, bot.modelSelection);
  const target = {
    projectId: bot.projectId,
    modelSelection: bot.modelSelection,
    threadId: bot.threadId,
    threadMode: "continue" as const,
  };
  setScheduledTaskEditorSession({
    key,
    environmentId,
    draft: { ...(open?.draft ?? blank), ...target },
    base: { ...(open?.base ?? blank), ...target },
  });
  navigation.push("ScheduledTask", { environmentId, taskId: null, forBot: true });
}

function BotRoutinesBody(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const navigation = useNavigation<Navigation>();
  const m = useMessages();
  const tasks = useEnvironmentQuery(
    serverEnvironment.scheduledTasksLive({ environmentId: entry.environmentId, input: {} }),
  );
  const canAdd = useAtomValue(
    serverEnvironment.upsertScheduledTask.permissionAtom(entry.environmentId),
  );
  const routines = botRoutines(tasks.data?.tasks ?? [], entry.bot.threadId);
  return (
    <BotProfilePageList query={null} gap={rem(1.25)}>
      <GroupedSection key="brief">
        <MorningBriefRow entry={entry} />
      </GroupedSection>
      {tasks.error !== null || tasks.data === null ? (
        <BotLoadState key="load" query={tasks} />
      ) : routines.length === 0 ? (
        <ListMessage
          key="empty"
          icon="alarm"
          title={m(msg("No routines yet"))}
          detail={m(msg("Ask the bot in chat, or add one here."))}
        />
      ) : null}
      <GroupedSection key="routines">
        {routines.map((routine) => (
          <RoutineRow
            key={routine.task.id}
            entry={entry}
            routine={routine}
            timeZone={tasks.data?.timeZone}
          />
        ))}
        <GroupedRow
          key="add"
          icon="plus"
          title={m(msg("Add a routine"))}
          disabled={!canAdd}
          onPress={() => openNewRoutine(entry, navigation)}
        />
      </GroupedSection>
    </BotProfilePageList>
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
  const theme = useTheme();
  const size = useTextRoles();
  const { result } = props;
  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 4,
        minHeight: rem(3.5),
        paddingLeft: rem(1),
        paddingRight: rem(1),
      }}
    >
      <Pressable
        disabled={props.onPress === undefined}
        onPress={() => props.onPress?.()}
        layout={{
          flex: 1,
          minWidth: 0,
          gap: 4,
          justifyContent: "center",
          minHeight: rem(3.5),
          paddingTop: rem(0.75),
          paddingBottom: rem(0.75),
        }}
      >
        <Text fontSize={size("body")} color={theme.foreground} numberOfLines={2}>
          {props.title}
        </Text>
        {props.detail === null ? null : (
          <Text fontSize={size("footnote")} color={theme.muted} numberOfLines={0}>
            {props.detail}
          </Text>
        )}
        {result == null ? null : (
          <Text
            fontSize={size("footnote")}
            color={result.failed ? theme.danger : theme.muted}
            numberOfLines={3}
          >
            {result.text}
          </Text>
        )}
      </Pressable>
      {props.menu}
      <Switch
        value={props.on}
        disabled={props.disabled}
        accessibilityTitle={props.title}
        onChange={props.onSwitch}
      />
    </View>
  );
}

function MorningBriefRow(props: { readonly entry: EnvironmentBot }) {
  const m = useMessages();
  const { bot, save } = useBotChanges(props.entry);
  const canChange = useAtomValue(
    serverEnvironment.updateBot.permissionAtom(props.entry.environmentId),
  );
  const time = bot.morningBrief?.time ?? null;
  const title = m(msg("Morning brief"));
  const setTime = (next: string) => void save({ morningBrief: localMorningBrief(next) });
  const changeTime = async (initial: string) => {
    const picked = await pickTime({ title, confirmText: m(msg("Done")), initial });
    if (picked !== undefined) setTime(picked);
  };
  return (
    <SwitchedRow
      title={title}
      detail={time === null ? null : m(msg`Every day at ${{ time: formatTime(time) }}`)}
      on={time !== null}
      disabled={!canChange}
      onSwitch={(on) => {
        if (on) setTime(DEFAULT_MORNING_BRIEF_TIME);
        else void save({ morningBrief: null });
      }}
      {...(time === null || !canChange ? {} : { onPress: () => void changeTime(time) })}
    />
  );
}

function lastResult(routine: BotRoutine, locale: string, nowMs: number, m: MessageResolver) {
  const { lastResult: outcome, lastRunAt, lastError } = routine;
  if (outcome === "queued") {
    return { text: m(msg({ context: "status of a routine" })`Waiting to start`), failed: false };
  }
  if (outcome === "running") {
    return { text: m(msg({ context: "status of a routine" })`Running`), failed: false };
  }
  if (outcome === "never" || lastRunAt === null) return null;
  const time = upcomingTime(locale, new Date(lastRunAt), nowMs);
  if (outcome === "succeeded") {
    return { text: m(msg({ context: "a routine's last run" })`Done ${{ time }}`), failed: false };
  }
  const failed = m(msg({ context: "a routine's last run" })`Failed ${{ time }}`);
  return { text: lastError === null ? failed : `${failed} · ${lastError}`, failed: true };
}

function RoutineRow(props: {
  readonly entry: EnvironmentBot;
  readonly routine: BotRoutine;
  readonly timeZone: string | undefined;
}) {
  const { environmentId } = props.entry;
  const { task } = props.routine;
  const navigation = useNavigation<Navigation>();
  const m = useMessages();
  const locale = useLocale();
  const theme = useTheme();
  const nowMs = useNowMinuteMs();
  const canChange = useAtomValue(
    serverEnvironment.upsertScheduledTask.permissionAtom(environmentId),
  );
  // Holds until the task itself changes, so the switch does not jump back while it saves.
  const [switched, setSwitched] = useState<{ on: boolean; updatedAt: string } | null>(null);
  const on = switched?.updatedAt === task.updatedAt ? switched.on : task.enabled;

  const setOn = async (next: boolean) => {
    setSwitched({ on: next, updatedAt: task.updatedAt });
    const result = await runAtomCommand(
      appAtomRegistry,
      serverEnvironment.setScheduledTaskEnabled,
      {
        environmentId,
        input: { id: task.id, enabled: next },
      },
    );
    if (result._tag === "Success") return;
    setSwitched(null);
    alertBotFailure(m(msg("Could not change the routine")), result, m);
  };
  const run = async () => {
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.runScheduledTaskNow, {
      environmentId,
      input: { id: task.id },
    });
    alertBotFailure(m(msg("Could not run the routine")), result, m);
  };
  const remove = async () => {
    const restore = botRoutineRestore(task);
    if (restore === null) {
      const confirmed = await confirm({
        title: m(msg("Delete this routine?")),
        message: m(msg("Its web address stops working for good.")),
        confirmText: m(msg({ context: "verb, confirm button" })`Delete`),
        destructive: true,
      });
      if (!confirmed) return false;
    }
    impactHaptic();
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.deleteScheduledTask, {
      environmentId,
      input: { id: task.id },
    });
    alertBotFailure(m(msg("Could not delete the routine")), result, m);
    if (result._tag !== "Success") return false;
    if (restore !== null) {
      showUndoToast(m(msg("Routine deleted")), m(msg("Undo")), () => {
        void runAtomCommand(appAtomRegistry, serverEnvironment.upsertScheduledTask, {
          environmentId,
          input: restore,
        }).then((restored) =>
          alertBotFailure(m(msg("Could not bring the routine back")), restored, m),
        );
      });
    }
    return true;
  };
  const edit = () =>
    navigation.push("ScheduledTask", { environmentId, taskId: task.id, forBot: true });

  const deleteLabel = m(msg("Delete"));
  const row = (
    <SwitchedRow
      title={task.title}
      detail={task.blockedByPolicy ?? describeSchedule(task, props.timeZone, m, locale)}
      result={lastResult(props.routine, locale, nowMs, m)}
      on={on}
      disabled={!canChange}
      onSwitch={(next) => void setOn(next)}
      onPress={edit}
      menu={
        <EllipsisMenu
          accessibilityTitle={m(msg`Actions for ${{ title: task.title }}`)}
          items={[
            ...(task.schedule.type === "webhook"
              ? []
              : [{ id: "run", title: m(msg("Run now")), disabled: !canChange }]),
            { id: "edit", title: m(msg("Edit")) },
            { id: "delete", title: deleteLabel, destructive: true, disabled: !canChange },
          ]}
          onSelect={(id) => {
            if (id === "run") void run();
            else if (id === "edit") edit();
            else if (id === "delete") void remove();
          }}
        />
      }
    />
  );
  if (!canChange) return row;
  return (
    <SwipeActions
      actions={[
        {
          id: "delete",
          title: deleteLabel,
          accessibilityLabel: deleteLabel,
          systemImage: "trash",
          tone: "danger",
        },
      ]}
      resetKey={task.id}
      background={theme.groupedCard}
      onAction={remove}
    >
      {row}
    </SwipeActions>
  );
}
