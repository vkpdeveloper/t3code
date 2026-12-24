import { useAtomValue } from "@effect/atom-react";
import { botSessionStatus } from "@t3tools/client-runtime/bots";
import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import { resolveModelShortName } from "@t3tools/client-runtime/provider-clients";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotSession } from "@t3tools/contracts/bot";
import type { OrchestrationV2Subagent } from "@t3tools/contracts/orchestrationV2";
import * as DateTime from "effect/DateTime";
import { plural, part, useGT, useMessages } from "gt-react-native";
import { Pressable, View } from "react-native";

import { RelativeTime } from "../../components/RelativeTime";
import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import * as Dialog from "../../components/ui/Dialog";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListSection } from "../../components/ui/ListSection";
import { Menu } from "../../components/ui/Menu";
import { cn } from "../../lib/cn";
import type { EnvironmentBot } from "../../state/bots";
import { useEnvironmentServerConfig, useProjects, useQuietThreadShell } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { useEnvironmentScope } from "../../state/session";
import { threadEnvironment } from "../../state/threads";
import { useAtomCommand } from "../../state/use-atom-command";
import { useQuietThreadStructure } from "../../state/use-thread-detail";
import { alertBotFailure } from "./botFailureAlert";
import { BotPage } from "./BotPage";
import { useDrillIntoBotThread, type BotRouteParams } from "./botRoutes";

export function BotSessionsScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Sessions`}>
      {(entry) => <BotSessionsBody entry={entry} />}
    </BotPage>
  );
}

// The newest few; the bot's chat shows every one.
const SUBAGENTS_LISTED = 10;
const ACTIVE_SUBAGENT_STATUSES: ReadonlySet<string> = new Set(["pending", "running", "waiting"]);

function BotSessionsBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { entry } = props;
  const sessions = entry.bot.sessions ?? [];
  const structure = useQuietThreadStructure(
    scopeThreadRef(entry.environmentId, entry.bot.threadId),
  );
  const subagents = [...(structure?.projection.subagents ?? [])]
    .sort((left, right) => right.updatedAt.epochMilliseconds - left.updatedAt.epochMilliseconds)
    .slice(0, SUBAGENTS_LISTED);
  const watchAll = entry.bot.watchAll !== "off";
  if (sessions.length === 0 && subagents.length === 0 && !watchAll) {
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
      {watchAll ? <WatchAllRow entry={entry} /> : null}
      {sessions.map((session, index) => (
        <SessionRow
          key={session.threadId}
          entry={entry}
          session={session}
          first={!watchAll && index === 0}
        />
      ))}
      {subagents.map((subagent, index) => (
        <SubagentRow
          key={subagent.id}
          entry={entry}
          subagent={subagent}
          first={!watchAll && sessions.length === 0 && index === 0}
        />
      ))}
    </ListSection>
  );
}

/** Shown while the bot is woken by every session on its machine, with the way to turn it off. */
function WatchAllRow(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const { entry } = props;
  const updateBot = useAtomCommand(serverEnvironment.updateBot, "bot watch all off");
  const canUpdate = useAtomValue(serverEnvironment.updateBot.permissionAtom(entry.environmentId));
  return (
    <View className="min-h-14 flex-row items-center gap-3 px-4 py-3">
      <Text className="min-w-0 flex-1 text-base text-foreground" numberOfLines={2}>
        {gt`Watching all sessions on this machine`}
      </Text>
      <Button
        label={gt({ context: "verb, stops a bot watching every session" })`Turn off`}
        tone="secondary"
        size="compact"
        disabled={!canUpdate}
        onPress={() =>
          void updateBot({
            environmentId: entry.environmentId,
            input: { botId: entry.bot.id, watchAll: "off" },
          }).then((result) => alertBotFailure(gt`Could not stop watching`, result, m))
        }
      />
    </View>
  );
}

/** A watched session's moves behind one button, so the title keeps the row's width. */
function WatchMenu(props: {
  readonly title: string;
  readonly watch: {
    readonly onStop: () => void;
    readonly onEditGoal: () => void;
    readonly disabled: boolean;
    readonly editDisabled: boolean;
  };
}) {
  const gt = useGT();
  const { watch } = props;
  return (
    <Menu
      actions={[
        {
          id: "edit-goal",
          title: gt`Edit goal`,
          image: "pencil",
          attributes: { disabled: watch.editDisabled },
        },
        {
          id: "stop-watching",
          title: gt`Stop watching`,
          image: "eye.slash",
          attributes: { disabled: watch.disabled },
        },
      ]}
      onPressAction={({ nativeEvent }) => {
        if (nativeEvent.event === "edit-goal") watch.onEditGoal();
        else if (nativeEvent.event === "stop-watching") watch.onStop();
      }}
    >
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={gt`More for ${{ name: props.title }}`}
        className="h-14 w-12 items-center justify-center active:opacity-60"
      >
        <SymbolView
          name="ellipsis"
          size={18}
          tintColorClassName="accent-foreground-muted"
          type="monochrome"
        />
      </Pressable>
    </Menu>
  );
}

type WorkStatus = "needs-input" | "working" | "done" | "failed" | "stopped";

function useWorkStatusLabel() {
  const gt = useGT();
  return (status: WorkStatus | null) =>
    status === "needs-input"
      ? gt({ context: "status of a session a bot started" })`Needs you`
      : status === "working"
        ? gt({ context: "status of a session a bot started" })`Working`
        : status === "done"
          ? gt({ context: "status of a session a bot started" })`Done`
          : status === "failed"
            ? gt({ context: "status of a session a bot started" })`Failed`
            : status === "stopped"
              ? gt({ context: "status of a session a bot started" })`Stopped`
              : null;
}

function SessionRow(props: {
  readonly entry: EnvironmentBot;
  readonly session: BotSession;
  readonly first: boolean;
}) {
  const gt = useGT();
  const { entry, session } = props;
  // A session on a linked machine opens there, when this app is connected to it.
  const sessionEnvironmentId = session.environmentId ?? entry.environmentId;
  const ref = scopeThreadRef(sessionEnvironmentId, session.threadId);
  const shell = useQuietThreadShell(ref);
  const projects = useProjects();
  const openThread = useDrillIntoBotThread();
  const m = useMessages();
  const interrupt = useAtomCommand(threadEnvironment.interruptTurn, "bot session stop");
  const stopWatching = useAtomCommand(serverEnvironment.stopBotWatching, "bot stop watching");
  const canStopWatching = useAtomValue(
    serverEnvironment.stopBotWatching.permissionAtom(entry.environmentId),
  );
  const canEditGoal = useAtomValue(
    serverEnvironment.watchBotThread.permissionAtom(entry.environmentId),
  );
  const navigation = useNavigation();
  const project = projects.find(
    (candidate) =>
      candidate.environmentId === entry.environmentId && candidate.id === session.projectId,
  );
  const baseStatus = shell === null ? null : botSessionStatus(shell);
  const status: WorkStatus | null =
    baseStatus === "stopped" && shell?.latestRun?.status === "failed" ? "failed" : baseStatus;
  const helpers = shell?.runningSubagentCount ?? 0;
  const model = useModelLabel(
    entry.environmentId,
    shell === null
      ? null
      : { slug: shell.modelSelection.model, instanceId: shell.modelSelection.instanceId },
  );
  const activeRunId = shell?.runtime?.activeRunId ?? null;
  return (
    <WorkRow
      entry={entry}
      first={props.first}
      kind={gt({ context: "a thread a bot started in a project" })`Session`}
      title={shell?.title ?? session.title}
      status={status}
      details={[
        session.machine,
        project?.title,
        model,
        helpers > 0
          ? gt`${plural({ count: helpers }, { one: part`${{ count: helpers }} helper`, other: part`${{ count: helpers }} helpers` })}`
          : null,
      ]}
      goalLine={
        session.watching
          ? [
              session.goal,
              session.followUpsToday > 0
                ? gt`${plural({ count: session.followUpsToday }, { one: part`${{ count: session.followUpsToday }} follow-up today`, other: part`${{ count: session.followUpsToday }} follow-ups today` })}`
                : null,
            ]
              .filter((line): line is string => typeof line === "string" && line.length > 0)
              .join(" · ")
          : ""
      }
      startedAt={session.startedAt}
      onOpen={() => openThread({ environmentId: sessionEnvironmentId, threadId: session.threadId })}
      onStop={
        status === "working" && activeRunId !== null && session.environmentId === undefined
          ? () =>
              void interrupt({
                environmentId: entry.environmentId,
                input: { threadId: session.threadId, runId: activeRunId },
              }).then((result) => alertBotFailure(gt`Could not stop it`, result, m))
          : null
      }
      watch={
        session.watching
          ? {
              disabled: !canStopWatching,
              editDisabled: !canEditGoal,
              onEditGoal: () =>
                navigation.navigate("BotWatch", {
                  environmentId: sessionEnvironmentId,
                  threadId: session.threadId,
                  botId: entry.bot.id,
                }),
              onStop: () =>
                void stopWatching({
                  environmentId: entry.environmentId,
                  input: { botId: entry.bot.id, threadId: session.threadId },
                }).then((result) => alertBotFailure(gt`Could not stop watching`, result, m)),
            }
          : null
      }
    />
  );
}

/** A model as the model picker names it; its id when its provider does not list it. */
function useModelLabel(
  environmentId: EnvironmentId,
  model: { readonly slug: string; readonly instanceId: string } | null,
) {
  const providers = useEnvironmentServerConfig(environmentId)?.providers ?? [];
  if (model === null) return null;
  const provider = providers.find((candidate) => candidate.instanceId === model.instanceId);
  const listed = provider?.models.find((candidate) => candidate.slug === model.slug);
  return listed === undefined
    ? model.slug
    : (resolveModelShortName(listed, provider?.driver) ?? listed.name);
}

function SubagentRow(props: {
  readonly entry: EnvironmentBot;
  readonly subagent: OrchestrationV2Subagent;
  readonly first: boolean;
}) {
  const gt = useGT();
  const { entry, subagent } = props;
  const openThread = useDrillIntoBotThread();
  const m = useMessages();
  const interrupt = useAtomCommand(threadEnvironment.interruptTurn, "bot subagent stop");
  const active = ACTIVE_SUBAGENT_STATUSES.has(subagent.status);
  const slug = subagent.executedModel ?? subagent.model;
  const model = useModelLabel(
    entry.environmentId,
    slug === null ? null : { slug, instanceId: subagent.providerInstanceId },
  );
  const status: WorkStatus | null = active
    ? "working"
    : subagent.status === "completed"
      ? "done"
      : subagent.status === "failed"
        ? "failed"
        : subagent.status === "idle"
          ? null
          : "stopped";
  // A provider's own subagent lives inside the bot's chat, so its row does not open anything; a
  // delegate has a thread of its own.
  const childThreadId = subagent.childThreadId;
  return (
    <WorkRow
      entry={entry}
      first={props.first}
      kind={gt({ context: "a child agent a bot handed work to" })`Subagent`}
      title={subagent.title ?? gt({ context: "a child agent with no title" })`Subagent`}
      status={status}
      details={[model]}
      goalLine=""
      startedAt={subagent.startedAt === null ? null : DateTime.formatIso(subagent.startedAt)}
      onOpen={
        childThreadId === null
          ? null
          : () => openThread({ environmentId: entry.environmentId, threadId: childThreadId })
      }
      onStop={
        active
          ? () =>
              void interrupt({
                environmentId: entry.environmentId,
                input: { threadId: subagent.threadId, subagentId: subagent.id },
              }).then((result) => alertBotFailure(gt`Could not stop it`, result, m))
          : null
      }
      watch={null}
    />
  );
}

function WorkRow(props: {
  readonly entry: EnvironmentBot;
  readonly first: boolean;
  readonly kind: string;
  readonly title: string;
  readonly status: WorkStatus | null;
  readonly details: ReadonlyArray<string | null | undefined>;
  /** A watch's goal and follow-ups; empty for none. */
  readonly goalLine: string;
  readonly startedAt: string | null;
  /** Null for work with no page of its own. */
  readonly onOpen: (() => void) | null;
  readonly onStop: (() => void) | null;
  readonly watch: {
    readonly onStop: () => void;
    readonly onEditGoal: () => void;
    readonly disabled: boolean;
    readonly editDisabled: boolean;
  } | null;
}) {
  const gt = useGT();
  const statusLabel = useWorkStatusLabel()(props.status);
  const canStop = useEnvironmentScope(props.entry.environmentId, AuthOrchestrationOperateScope);
  const { status, title, onStop } = props;
  const details = [
    props.kind,
    props.watch === null
      ? null
      : gt({ context: "a bot is woken when this session changes" })`Watching`,
    ...props.details,
  ].filter((part): part is string => typeof part === "string" && part.length > 0);
  return (
    <View className={cn("flex-row items-center", !props.first && "border-t border-border-subtle")}>
      <Pressable
        accessibilityRole={props.onOpen === null ? undefined : "button"}
        accessibilityLabel={[title, props.kind, statusLabel].filter(Boolean).join(", ")}
        onPress={props.onOpen ?? undefined}
        className={cn(
          "min-w-0 flex-1 gap-1 px-4 py-3",
          props.onOpen !== null && "active:opacity-70",
        )}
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
                    : status === "failed"
                      ? "text-danger-foreground"
                      : "text-foreground-muted",
              )}
            >
              {statusLabel}
            </Text>
          )}
        </View>
        <Text className="text-xs text-foreground-muted" numberOfLines={1}>
          {details.join(" · ")}
          {props.startedAt === null ? null : (
            <>
              {" · "}
              <RelativeTime timestamp={props.startedAt} />
            </>
          )}
        </Text>
        {props.goalLine === "" ? null : (
          <Text className="text-xs text-foreground-muted" numberOfLines={1}>
            {props.goalLine}
          </Text>
        )}
      </Pressable>
      {props.watch === null ? null : <WatchMenu title={title} watch={props.watch} />}
      {onStop === null ? null : (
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
                onConfirm: onStop,
              })
            }
          />
        </View>
      )}
    </View>
  );
}
