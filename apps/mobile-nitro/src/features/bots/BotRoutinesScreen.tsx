import { useAtomValue } from "@effect/atom-react";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { ScheduledTask } from "@t3tools/contracts/scheduledTask";
import { msg } from "gt-i18n";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams, TaskEditorRoutes } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { useEnvironmentQuery } from "../../state/query.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { ContextMenu } from "../../ui/ContextMenu.tsx";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { SwipeActions } from "../../ui/SwipeActions.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem } from "../../ui/typography.ts";
import { confirm, impactHaptic } from "../../ui/uikit.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { Note } from "../settings/controls.tsx";
import {
  createDraft,
  readScheduledTaskEditorSession,
  setScheduledTaskEditorSession,
} from "../settings/scheduledTaskDraft.ts";
import { formatNextScheduledTaskRun } from "../settings/scheduledTaskForm.ts";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotPage } from "./BotPage.tsx";
import { BotProfilePageList } from "./BotProfilePageList.tsx";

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
  navigation.push("ScheduledTask", { environmentId, taskId: null });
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
  const canDelete = useAtomValue(
    serverEnvironment.deleteScheduledTask.permissionAtom(entry.environmentId),
  );
  const routines = (tasks.data?.tasks ?? []).filter((task) => task.threadId === entry.bot.threadId);
  return (
    <BotProfilePageList query={null} gap={rem(1.25)}>
      {tasks.error === null ? null : (
        <Note key="error" tone="danger">
          {tasks.error}
        </Note>
      )}
      {tasks.data !== null && routines.length === 0 ? (
        <ListMessage
          key="empty"
          icon="alarm"
          title={m(msg("No routines yet"))}
          detail={m(msg("Ask the bot in chat, or add one here."))}
        />
      ) : null}
      <GroupedSection
        key="routines"
        {...(canDelete && routines.length > 0
          ? { footer: m(msg("Swipe a routine left to delete it.")) }
          : {})}
      >
        {routines.map((task) => (
          <RoutineRow key={task.id} entry={entry} task={task} canDelete={canDelete} />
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

/** A routine: when it runs next, opens its editor, and deletes from a swipe or a long press. */
function RoutineRow(props: {
  readonly entry: EnvironmentBot;
  readonly task: ScheduledTask;
  readonly canDelete: boolean;
}) {
  const { entry, task, canDelete } = props;
  const navigation = useNavigation<Navigation>();
  const m = useMessages();
  const theme = useTheme();
  const nowMs = useNowMinuteMs();
  const deleteLabel = m(msg("Delete"));
  const remove = async () => {
    const confirmed = await confirm({
      title: m(msg("Delete this routine?")),
      message: task.title,
      confirmText: m(msg({ context: "verb, confirm button" })`Delete`),
      destructive: true,
    });
    if (!confirmed) return false;
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.deleteScheduledTask, {
      environmentId: entry.environmentId,
      input: { id: task.id },
    });
    alertBotFailure(m(msg("Could not delete the routine")), result, m);
    return result._tag === "Success";
  };
  const subtitle = !task.enabled
    ? m(msg({ context: "status of a routine" })`Paused`)
    : task.nextRunAt === null
      ? null
      : formatNextScheduledTaskRun(task.nextRunAt, nowMs, m);
  const row = (
    <ContextMenu
      items={[
        {
          id: "delete",
          title: deleteLabel,
          systemImage: "trash",
          destructive: true,
          disabled: !canDelete,
        },
      ]}
      onSelect={() => void remove()}
    >
      <GroupedRow
        title={task.title}
        {...(subtitle === null ? {} : { subtitle })}
        chevron
        onPress={() =>
          navigation.push("ScheduledTask", { environmentId: entry.environmentId, taskId: task.id })
        }
      />
    </ContextMenu>
  );
  if (!canDelete) return row;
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
      onAction={() => {
        impactHaptic();
        return remove();
      }}
    >
      {row}
    </SwipeActions>
  );
}
