import { botSessionStatus } from "@t3tools/client-runtime/bots";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import type { StaticScreenProps } from "@react-navigation/native";
import { AuthOrchestrationOperateScope, type BotSession } from "@t3tools/contracts";
import { plural, part, useGT } from "gt-react-native";
import { Pressable, View } from "react-native";

import { RelativeTime } from "../../components/RelativeTime";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import * as Dialog from "../../components/ui/Dialog";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListSection } from "../../components/ui/ListSection";
import { cn } from "../../lib/cn";
import type { EnvironmentBot } from "../../state/bots";
import { useProjects, useQuietThreadShell } from "../../state/entities";
import { useEnvironmentScope } from "../../state/session";
import { threadEnvironment } from "../../state/threads";
import { useAtomCommand } from "../../state/use-atom-command";
import { BotPage } from "./BotPage";
import { useOpenBotThread, type BotRouteParams } from "./botRoutes";

export function BotSessionsScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Sessions`}>
      {(entry) => <BotSessionsBody entry={entry} />}
    </BotPage>
  );
}

function BotSessionsBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const sessions = props.entry.bot.sessions ?? [];
  if (sessions.length === 0) {
    return (
      <EmptyState
        variant="plain"
        title={gt`No sessions yet`}
        detail={gt`Ask the bot to start one in a project, and it shows up here.`}
      />
    );
  }
  return (
    <ListSection>
      {sessions.map((session, index) => (
        <SessionRow
          key={session.threadId}
          entry={props.entry}
          session={session}
          first={index === 0}
        />
      ))}
    </ListSection>
  );
}

function SessionRow(props: {
  readonly entry: EnvironmentBot;
  readonly session: BotSession;
  readonly first: boolean;
}) {
  const gt = useGT();
  const { entry, session } = props;
  const ref = scopeThreadRef(entry.environmentId, session.threadId);
  const shell = useQuietThreadShell(ref);
  const projects = useProjects();
  const openThread = useOpenBotThread();
  const interrupt = useAtomCommand(threadEnvironment.interruptTurn, "bot session stop");
  const canStop = useEnvironmentScope(entry.environmentId, AuthOrchestrationOperateScope);
  const project = projects.find(
    (candidate) =>
      candidate.environmentId === entry.environmentId && candidate.id === session.projectId,
  );
  const status = shell === null ? null : botSessionStatus(shell);
  const statusLabel =
    status === "needs-input"
      ? gt({ context: "status of a session a bot started" })`Needs you`
      : status === "working"
        ? gt({ context: "status of a session a bot started" })`Working`
        : status === "done"
          ? gt({ context: "status of a session a bot started" })`Done`
          : status === "stopped"
            ? gt({ context: "status of a session a bot started" })`Stopped`
            : null;
  const helpers = shell?.runningSubagentCount ?? 0;
  const title = shell?.title ?? session.title;
  const activeRunId = shell?.runtime?.activeRunId ?? null;
  const details = [
    project?.title,
    shell?.modelSelection.model,
    helpers > 0
      ? gt`${plural({ count: helpers }, { one: part`${{ count: helpers }} helper`, other: part`${{ count: helpers }} helpers` })}`
      : null,
  ].filter((part): part is string => typeof part === "string" && part.length > 0);
  return (
    <View className={cn("flex-row items-center", !props.first && "border-t border-border-subtle")}>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={[title, statusLabel].filter(Boolean).join(", ")}
        onPress={() =>
          openThread({ environmentId: entry.environmentId, threadId: session.threadId })
        }
        className="min-w-0 flex-1 gap-1 px-4 py-3 active:opacity-70"
      >
        <View className="flex-row items-baseline gap-2">
          <Text className="min-w-0 flex-1 text-base text-foreground" numberOfLines={1}>
            {title}
          </Text>
          {statusLabel === null ? null : (
            <Text
              className={cn(
                "text-xs font-t3-medium",
                status === "needs-input"
                  ? "text-warning-foreground"
                  : status === "working"
                    ? "text-primary"
                    : "text-foreground-muted",
              )}
            >
              {statusLabel}
            </Text>
          )}
        </View>
        <Text className="text-xs text-foreground-muted" numberOfLines={1}>
          {details.length > 0 ? `${details.join(" · ")} · ` : ""}
          <RelativeTime timestamp={session.startedAt} />
        </Text>
      </Pressable>
      {status === "working" && activeRunId !== null ? (
        <View className="pr-3">
          <Button
            label={gt({ context: "verb, stops a running session" })`Stop`}
            tone="secondary"
            size="compact"
            disabled={!canStop}
            onPress={() =>
              Dialog.confirm({
                title: gt`Stop this session?`,
                message: title,
                confirmText: gt({ context: "verb, confirm button" })`Stop`,
                destructive: true,
                onConfirm: () =>
                  void interrupt({
                    environmentId: entry.environmentId,
                    input: { threadId: session.threadId, runId: activeRunId },
                  }),
              })
            }
          />
        </View>
      ) : null}
    </View>
  );
}
