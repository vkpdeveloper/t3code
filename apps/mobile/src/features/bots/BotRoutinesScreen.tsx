import { useAtomValue } from "@effect/atom-react";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import type { ScheduledTask } from "@t3tools/contracts";
import { useGT } from "gt-react-native";
import { View } from "react-native";

import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListSection } from "../../components/ui/ListSection";
import { NavigationRow } from "../../components/ui/NavigationRow";
import type { EnvironmentBot } from "../../state/bots";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { startScheduledTaskEditor } from "../settings/scheduled-task-editor-state";
import { createDraft, editDraft, moveDraftToThread } from "../settings/scheduledTaskDraft";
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
  const environmentLabel =
    environments.find((environment) => environment.environmentId === entry.environmentId)?.label ??
    String(entry.environmentId);
  const tasks = useEnvironmentQuery(
    serverEnvironment.scheduledTasksLive({ environmentId: entry.environmentId, input: {} }),
  );
  const canAdd = useAtomValue(
    serverEnvironment.upsertScheduledTask.permissionAtom(entry.environmentId),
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
      draft: moveDraftToThread(createDraft(entry.bot.projectId, entry.bot.modelSelection), {
        id: entry.bot.threadId,
        projectId: entry.bot.projectId,
      }),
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
      {routines.length > 0 ? (
        <ListSection>
          {routines.map((task, index) => (
            <NavigationRow
              key={task.id}
              title={task.title}
              subtitle={task.enabled ? null : gt({ context: "status of a routine" })`Paused`}
              className={index === 0 ? undefined : "border-t border-border-subtle"}
              onPress={() => open(task)}
            />
          ))}
        </ListSection>
      ) : null}
      <View className="items-start">
        <Button
          label={gt`Add a routine`}
          icon="plus"
          tone="secondary"
          disabled={!canAdd}
          onPress={add}
        />
      </View>
    </>
  );
}
