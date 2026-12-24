import { useAtomValue } from "@effect/atom-react";
import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import { formatCompactRelativeTime } from "@t3tools/client-runtime/relative-time";
import type { BotSessionState } from "@t3tools/client-runtime/state/bot-status";
import { formatWorkingDurationLabel } from "@t3tools/client-runtime/state/models";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type { OrchestrationV2Subagent } from "@t3tools/contracts/orchestrationV2";
import * as DateTime from "effect/DateTime";
import { plural, part, useGT, useMessages } from "gt-react-native";
import { Pressable, View } from "react-native";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import * as Dialog from "../../components/ui/Dialog";
import { EmptyState } from "../../components/ui/EmptyState";
import { ListSection } from "../../components/ui/ListSection";
import { Menu } from "../../components/ui/Menu";
import { useNowMinuteMs } from "../../lib/clock";
import { cn } from "../../lib/cn";
import { scopedThreadKey } from "../../lib/scopedEntities";
import { appAtomRegistry } from "../../state/atom-registry";
import { environmentBotKey, type EnvironmentBot } from "../../state/bots";
import { botStatuses } from "../../state/botStatus";
import { useProjects } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { useEnvironmentScope } from "../../state/session";
import { environmentThreadShells, threadEnvironment } from "../../state/threads";
import { useAtomCommand } from "../../state/use-atom-command";
import { appendComposerDraftText } from "../../state/use-composer-drafts";
import { useQuietThreadStructure } from "../../state/use-thread-detail";
import { alertBotFailure } from "./botFailureAlert";
import { BotPage } from "./BotPage";
import { useDrillIntoBotThread, useOpenBotThread, type BotRouteParams } from "./botRoutes";

export function BotSessionsScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Sessions`}>
      {(entry) => <BotSessionsBody entry={entry} />}
    </BotPage>
  );
}

// The newest few; the bot's chat shows every one.
const HELPERS_LISTED = 10;
const ACTIVE_HELPER_STATUSES: ReadonlySet<string> = new Set(["pending", "running", "waiting"]);

type WorkStatus = NonNullable<BotSessionState["status"]>;

const STATUS_ORDER: ReadonlyArray<WorkStatus | null> = [
  "needs-input",
  "working",
  "failed",
  "done",
  "stopped",
  null,
];
/** What needs the user first; the newest first among equals, as they come. */
const byStatus = (
  left: { readonly status: WorkStatus | null },
  right: { readonly status: WorkStatus | null },
) => STATUS_ORDER.indexOf(left.status) - STATUS_ORDER.indexOf(right.status);

function BotSessionsBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { bot, environmentId } = props.entry;
  const openThread = useOpenBotThread();
  const sessions = useAtomValue(
    botStatuses.sessionStatesAtom(environmentBotKey(environmentId, bot.id)),
  );
  const projects = useProjects();
  const nowMs = useNowMinuteMs();
  const structure = useQuietThreadStructure({ environmentId, threadId: bot.threadId });
  const helpers = [...(structure?.projection.subagents ?? [])]
    .sort((left, right) => right.updatedAt.epochMilliseconds - left.updatedAt.epochMilliseconds)
    .slice(0, HELPERS_LISTED)
    .map((helper) => ({ helper, status: helperStatus(helper) }))
    .sort(byStatus);
  const watchAll = bot.watchAll !== "off";
  if (sessions.length === 0 && helpers.length === 0 && !watchAll) {
    return (
      <EmptyState
        variant="plain"
        title={gt`No sessions yet`}
        actionLabel={gt`Start a session`}
        onAction={() => {
          appendComposerDraftText(
            scopedThreadKey(environmentId, bot.threadId),
            gt({
              context: "start of a message to a bot; a project's name follows",
            })`Start a session in `,
          );
          openThread({ environmentId, threadId: bot.threadId });
        }}
      />
    );
  }
  return (
    <ListSection separated>
      {watchAll ? <WatchAllRow entry={props.entry} /> : null}
      {[...sessions].sort(byStatus).map((state) => (
        <SessionRow
          key={state.session.threadId}
          entry={props.entry}
          state={state}
          nowMs={nowMs}
          project={
            projects.find(
              (project) =>
                project.environmentId === state.ref.environmentId &&
                project.id === state.session.projectId,
            )?.title ?? null
          }
        />
      ))}
      {helpers.map(({ helper, status }) => (
        <HelperRow
          key={helper.id}
          entry={props.entry}
          helper={helper}
          status={status}
          nowMs={nowMs}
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
        {gt`Follows every session on this machine`}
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

interface SessionWatch {
  readonly onStop: () => void;
  readonly onEditGoal: () => void;
  readonly disabled: boolean;
  readonly editDisabled: boolean;
}

/** A watched session's moves behind one button, so the title keeps the row's width. */
function WatchMenu(props: { readonly title: string; readonly watch: SessionWatch }) {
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

function useWorkStatusLabel(status: WorkStatus | null): string | null {
  const gt = useGT();
  switch (status) {
    case "needs-input":
      return gt({ context: "status of a session a bot started" })`Needs you`;
    case "working":
      return gt({ context: "status of a session a bot started" })`Working`;
    case "done":
      return gt({ context: "status of a session a bot started" })`Done`;
    case "failed":
      return gt({ context: "status of a session a bot started" })`Failed`;
    case "stopped":
      return gt({ context: "status of a session a bot started" })`Stopped`;
    case null:
      return null;
  }
}

function SessionRow(props: {
  readonly entry: EnvironmentBot;
  readonly state: BotSessionState;
  readonly project: string | null;
  readonly nowMs: number;
}) {
  const gt = useGT();
  const m = useMessages();
  const { entry, project, state } = props;
  const { ref, session, title } = state;
  const openThread = useDrillIntoBotThread();
  const navigation = useNavigation();
  const interrupt = useAtomCommand(threadEnvironment.interruptTurn, "bot session stop");
  const stopWatching = useAtomCommand(serverEnvironment.stopBotWatching, "bot stop watching");
  const canStop = useEnvironmentScope(ref.environmentId, AuthOrchestrationOperateScope);
  const canStopWatching = useAtomValue(
    serverEnvironment.stopBotWatching.permissionAtom(entry.environmentId),
  );
  const canEditGoal = useAtomValue(
    serverEnvironment.watchBotThread.permissionAtom(entry.environmentId),
  );
  const machine = session.machine ?? null;
  // Without that machine here, only the bot's own machine says that the session is at work.
  const outOfReach = state.status === null && session.activity != null && machine !== null;
  const watch = session.watching
    ? [
        gt({ context: "a bot is woken when this session changes" })`Watching`,
        session.goal,
        session.followUpsToday > 0
          ? gt`${plural({ count: session.followUpsToday }, { one: part`${{ count: session.followUpsToday }} follow-up today`, other: part`${{ count: session.followUpsToday }} follow-ups today` })}`
          : null,
      ]
        .filter((line) => line !== null)
        .join(" · ")
    : null;
  const stop = async () => {
    const runId = appAtomRegistry.get(environmentThreadShells.threadShellAtom(ref))?.runtime
      ?.activeRunId;
    if (runId == null) return;
    const result = await interrupt({
      environmentId: ref.environmentId,
      input: { threadId: ref.threadId, runId },
    });
    alertBotFailure(gt`Could not stop it`, result, m);
  };
  return (
    <WorkRow
      title={title}
      status={outOfReach ? "working" : state.status}
      since={state.status === "working" ? state.runStartedAt : state.runEndedAt}
      nowMs={props.nowMs}
      place={
        project !== null && machine !== null
          ? gt`${{ project }} on ${{ machine }}`
          : (project ?? machine)
      }
      watchLine={outOfReach ? gt`Stop it on ${{ machine }}` : watch}
      onOpen={() => openThread(ref)}
      onStop={state.status === "working" && canStop ? () => void stop() : null}
      watch={
        session.watching
          ? {
              disabled: !canStopWatching,
              editDisabled: !canEditGoal,
              onEditGoal: () =>
                navigation.navigate("BotWatch", {
                  environmentId: ref.environmentId,
                  threadId: ref.threadId,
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

function helperStatus(helper: OrchestrationV2Subagent): WorkStatus | null {
  if (ACTIVE_HELPER_STATUSES.has(helper.status)) return "working";
  if (helper.status === "completed") return "done";
  if (helper.status === "failed") return "failed";
  return helper.status === "idle" ? null : "stopped";
}

function HelperRow(props: {
  readonly entry: EnvironmentBot;
  readonly helper: OrchestrationV2Subagent;
  readonly status: WorkStatus | null;
  readonly nowMs: number;
}) {
  const gt = useGT();
  const m = useMessages();
  const { helper, status } = props;
  const { environmentId } = props.entry;
  const openThread = useDrillIntoBotThread();
  const interrupt = useAtomCommand(threadEnvironment.interruptTurn, "bot helper stop");
  const canStop = useEnvironmentScope(environmentId, AuthOrchestrationOperateScope);
  // A provider's own helper lives inside the bot's chat, so its row does not open anything; a
  // delegate has a thread of its own.
  const childThreadId = helper.childThreadId;
  const kind = gt({ context: "a child agent a bot handed work to" })`Helper`;
  const title = helper.title ?? kind;
  const since = status === "working" ? helper.startedAt : helper.updatedAt;
  return (
    <WorkRow
      title={title}
      status={status}
      since={since === null ? null : DateTime.formatIso(since)}
      nowMs={props.nowMs}
      place={title === kind ? null : kind}
      watchLine={null}
      onOpen={
        childThreadId === null ? null : () => openThread({ environmentId, threadId: childThreadId })
      }
      onStop={
        status === "working" && canStop
          ? () =>
              void interrupt({
                environmentId,
                input: { threadId: helper.threadId, subagentId: helper.id },
              }).then((result) => alertBotFailure(gt`Could not stop it`, result, m))
          : null
      }
      watch={null}
    />
  );
}

function WorkRow(props: {
  readonly title: string;
  readonly status: WorkStatus | null;
  /** When its work started, or ended. */
  readonly since: string | null;
  readonly nowMs: number;
  readonly place: string | null;
  readonly watchLine: string | null;
  /** Null for work with no page of its own. */
  readonly onOpen: (() => void) | null;
  readonly onStop: (() => void) | null;
  readonly watch: SessionWatch | null;
}) {
  const gt = useGT();
  const m = useMessages();
  const statusLabel = useWorkStatusLabel(props.status);
  const { title, since, status, onOpen, onStop } = props;
  const workedMs = since === null ? 0 : props.nowMs - Date.parse(since);
  const time =
    since === null || status === "needs-input"
      ? null
      : status !== "working"
        ? formatCompactRelativeTime(since, m, props.nowMs)
        : workedMs >= 60_000
          ? formatWorkingDurationLabel(workedMs, m)
          : null;
  const statusLine = [statusLabel, time].filter((line) => line !== null).join(" · ");
  return (
    <View className="flex-row items-center">
      <Pressable
        accessibilityRole={onOpen === null ? undefined : "button"}
        accessibilityLabel={[title, statusLine, props.place, props.watchLine]
          .filter(Boolean)
          .join(", ")}
        disabled={onOpen === null}
        onPress={onOpen ?? undefined}
        className={cn("min-w-0 flex-1 gap-1 px-4 py-3", onOpen !== null && "active:opacity-70")}
      >
        <Text className="text-base text-foreground" numberOfLines={1}>
          {title}
        </Text>
        {statusLine === "" ? null : (
          <Text
            className={cn(
              "text-sm",
              status === "needs-input"
                ? "text-warning-foreground"
                : status === "working"
                  ? "text-primary-text"
                  : status === "failed"
                    ? "text-danger-foreground"
                    : "text-foreground-muted",
            )}
          >
            {statusLine}
          </Text>
        )}
        {props.place === null ? null : (
          <Text className="text-xs text-foreground-muted" numberOfLines={1}>
            {props.place}
          </Text>
        )}
        {props.watchLine === null ? null : (
          <Text className="text-xs text-foreground-muted" numberOfLines={2}>
            {props.watchLine}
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
