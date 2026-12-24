import { useAtomValue } from "@effect/atom-react";
import { formatCompactRelativeTime } from "@t3tools/client-runtime/relative-time";
import type { BotSessionState } from "@t3tools/client-runtime/state/bot-status";
import { formatWorkingDurationLabel } from "@t3tools/client-runtime/state/models";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type { OrchestrationV2Subagent } from "@t3tools/contracts/orchestrationV2";
import * as DateTime from "effect/DateTime";
import { msg, part, plural } from "gt-i18n";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams, DetailRoutes } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { botStatuses } from "../../state/botStatus.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment, useEnvironmentScope } from "../../state/server.ts";
import {
  environmentProjects,
  environmentThreadDetails,
  environmentThreadShells,
  threadEnvironment,
} from "../../state/threads.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { type Theme, useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { confirm } from "../../ui/uikit.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { appendToComposer } from "../thread/Composer.tsx";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotPage } from "./BotPage.tsx";
import { botEntryKey, botThreadRef } from "./botPresence.ts";
import { botChatTarget, usePushBotThread } from "./botRoutes.ts";

export function BotSessionsScreen() {
  const m = useMessages();
  return (
    <BotPage params={useRoute().params as BotRouteParams} title={() => m(msg("Sessions"))}>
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
  const m = useMessages();
  const { entry } = props;
  const openThread = usePushBotThread();
  const sessions = useAtomValue(botStatuses.sessionStatesAtom(botEntryKey(entry)));
  const projects = useAtomValue(environmentProjects.projectsAtom);
  const nowMs = useNowMinuteMs();
  const threadRef = botThreadRef(entry);
  const subagents = useAtomValue(
    environmentThreadDetails.quietThreadAtom(threadRef),
    (thread) => thread?.projection.subagents,
  );
  const helpers = [...(subagents ?? [])]
    .sort((left, right) => right.updatedAt.epochMilliseconds - left.updatedAt.epochMilliseconds)
    .slice(0, HELPERS_LISTED)
    .map((helper) => ({ helper, status: helperStatus(helper) }))
    .sort(byStatus);
  const watchAll = entry.bot.watchAll !== "off";
  if (sessions.length === 0 && helpers.length === 0 && !watchAll) {
    return (
      <ListMessage
        icon="text.bubble"
        title={m(msg("No sessions yet"))}
        actionLabel={m(msg("Start a session"))}
        onAction={() => {
          appendToComposer(
            threadRef,
            m(
              msg({
                context: "start of a message to a bot; a project's name follows",
              })`Start a session in `,
            ),
          );
          openThread(botChatTarget(entry));
        }}
      />
    );
  }
  return (
    <GroupedSection>
      {watchAll ? <WatchAllRow entry={entry} /> : null}
      {[...sessions].sort(byStatus).map((state) => (
        <SessionRow
          key={state.session.threadId}
          entry={entry}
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
        <HelperRow key={helper.id} entry={entry} helper={helper} status={status} nowMs={nowMs} />
      ))}
    </GroupedSection>
  );
}

/** Shown while the bot is woken by every session on its machine, with the way to turn it off. */
function WatchAllRow(props: { readonly entry: EnvironmentBot }) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const { entry } = props;
  const canUpdate = useAtomValue(serverEnvironment.updateBot.permissionAtom(entry.environmentId));
  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: rem(0.75),
        minHeight: rem(3.5),
        paddingLeft: rem(1),
        paddingRight: rem(0.75),
        paddingTop: rem(0.75),
        paddingBottom: rem(0.75),
      }}
    >
      <Text
        fontSize={size("body")}
        color={theme.foreground}
        numberOfLines={2}
        layout={{ flex: 1, minWidth: 0 }}
      >
        {m(msg("Follows every session on this machine"))}
      </Text>
      <Button
        label={m(msg({ context: "verb, stops a bot watching every session" })`Turn off`)}
        tone="secondary"
        compact
        disabled={!canUpdate}
        onPress={() =>
          void runAtomCommand(appAtomRegistry, serverEnvironment.updateBot, {
            environmentId: entry.environmentId,
            input: { botId: entry.bot.id, watchAll: "off" },
          }).then((result) => alertBotFailure(m(msg("Could not stop watching")), result, m))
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
  const m = useMessages();
  const theme = useTheme();
  const { watch } = props;
  return (
    <View layout={{ width: 48, height: 48, alignItems: "center", justifyContent: "center" }}>
      <Icon name="ellipsis" size={18} color={theme.muted} />
      <MenuOverlay
        accessibilityTitle={m(msg`More for ${{ name: props.title }}`)}
        items={[
          {
            id: "edit-goal",
            title: m(msg("Edit goal")),
            systemImage: "pencil",
            group: "watch",
            on: false,
            disabled: watch.editDisabled,
          },
          {
            id: "stop-watching",
            title: m(msg("Stop watching")),
            systemImage: "eye.slash",
            group: "watch",
            on: false,
            disabled: watch.disabled,
          },
        ]}
        onSelect={(id) => {
          if (id === "edit-goal") watch.onEditGoal();
          else if (id === "stop-watching") watch.onStop();
        }}
      />
    </View>
  );
}

function useWorkStatusLabel(status: WorkStatus | null): string | null {
  const m = useMessages();
  switch (status) {
    case "needs-input":
      return m(msg({ context: "status of a session a bot started" })`Needs you`);
    case "working":
      return m(msg({ context: "status of a session a bot started" })`Working`);
    case "done":
      return m(msg({ context: "status of a session a bot started" })`Done`);
    case "failed":
      return m(msg({ context: "status of a session a bot started" })`Failed`);
    case "stopped":
      return m(msg({ context: "status of a session a bot started" })`Stopped`);
    case null:
      return null;
  }
}

function workStatusColor(theme: Theme, status: WorkStatus | null): string {
  switch (status) {
    case "needs-input":
      return theme.warningForeground;
    case "working":
      return theme.primaryText;
    case "failed":
      return theme.danger;
    default:
      return theme.muted;
  }
}

function SessionRow(props: {
  readonly entry: EnvironmentBot;
  readonly state: BotSessionState;
  readonly project: string | null;
  readonly nowMs: number;
}) {
  const m = useMessages();
  const { entry, project, state } = props;
  const { ref, session, title } = state;
  const openThread = usePushBotThread();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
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
        m(msg({ context: "a bot is woken when this session changes" })`Watching`),
        session.goal,
        session.followUpsToday > 0
          ? m(
              msg`${plural({ count: session.followUpsToday }, { one: part`${{ count: session.followUpsToday }} follow-up today`, other: part`${{ count: session.followUpsToday }} follow-ups today` })}`,
            )
          : null,
      ]
        .filter((part) => part !== null)
        .join(" · ")
    : null;
  const stop = async () => {
    const runId = appAtomRegistry.get(environmentThreadShells.threadShellAtom(ref))?.runtime
      ?.activeRunId;
    if (runId == null) return;
    const result = await runAtomCommand(appAtomRegistry, threadEnvironment.interruptTurn, {
      environmentId: ref.environmentId,
      input: { threadId: ref.threadId, runId },
    });
    alertBotFailure(m(msg("Could not stop it")), result, m);
  };
  return (
    <WorkRow
      title={title}
      status={outOfReach ? "working" : state.status}
      since={state.status === "working" ? state.runStartedAt : state.runEndedAt}
      nowMs={props.nowMs}
      place={
        project !== null && machine !== null
          ? m(msg`${{ project }} on ${{ machine }}`)
          : (project ?? machine)
      }
      watchLine={outOfReach ? m(msg`Stop it on ${{ machine }}`) : watch}
      onOpen={() => openThread({ ...ref, title })}
      onStop={state.status === "working" && canStop ? () => void stop() : null}
      watch={
        session.watching
          ? {
              disabled: !canStopWatching,
              editDisabled: !canEditGoal,
              onEditGoal: () => navigation.push("BotWatch", { ...ref, botId: entry.bot.id }),
              onStop: () =>
                void runAtomCommand(appAtomRegistry, serverEnvironment.stopBotWatching, {
                  environmentId: entry.environmentId,
                  input: { botId: entry.bot.id, threadId: session.threadId },
                }).then((result) => alertBotFailure(m(msg("Could not stop watching")), result, m)),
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
  const m = useMessages();
  const { helper, status } = props;
  const { environmentId } = props.entry;
  const openThread = usePushBotThread();
  const canStop = useEnvironmentScope(environmentId, AuthOrchestrationOperateScope);
  // A provider's own helper lives inside the bot's chat, so its row does not open anything; a
  // delegate has a thread of its own.
  const childThreadId = helper.childThreadId;
  const kind = m(msg({ context: "a child agent a bot handed work to" })`Helper`);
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
        childThreadId === null
          ? null
          : () => openThread({ environmentId, threadId: childThreadId, title })
      }
      onStop={
        status === "working" && canStop
          ? () =>
              void runAtomCommand(appAtomRegistry, threadEnvironment.interruptTurn, {
                environmentId,
                input: { threadId: helper.threadId, subagentId: helper.id },
              }).then((result) => alertBotFailure(m(msg("Could not stop it")), result, m))
          : null
      }
      watch={null}
    />
  );
}

const WORK_ROW_TEXT_LAYOUT = {
  flex: 1,
  minWidth: 0,
  gap: 4,
  paddingLeft: rem(1),
  paddingRight: rem(1),
  paddingTop: rem(0.75),
  paddingBottom: rem(0.75),
} as const;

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
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const statusLabel = useWorkStatusLabel(props.status);
  const { title, since, onOpen, onStop } = props;
  const workedMs = since === null ? 0 : props.nowMs - Date.parse(since);
  const time =
    since === null || props.status === "needs-input"
      ? null
      : props.status !== "working"
        ? formatCompactRelativeTime(since, m, props.nowMs)
        : workedMs >= 60_000
          ? formatWorkingDurationLabel(workedMs, m)
          : null;
  const statusLine = [statusLabel, time].filter((part) => part !== null).join(" · ");
  const text = (
    <>
      <Text
        fontSize={size("body")}
        color={theme.foreground}
        numberOfLines={1}
        ellipsizeMode="tail"
        iosRenderer="core-text"
      >
        {title}
      </Text>
      {statusLine === "" ? null : (
        <Text fontSize={size("footnote")} color={workStatusColor(theme, props.status)}>
          {statusLine}
        </Text>
      )}
      {props.place === null ? null : (
        <Text
          fontSize={size("caption")}
          color={theme.muted}
          numberOfLines={1}
          ellipsizeMode="tail"
          iosRenderer="core-text"
        >
          {props.place}
        </Text>
      )}
      {props.watchLine === null ? null : (
        <Text fontSize={size("caption")} color={theme.muted} numberOfLines={2} ellipsizeMode="tail">
          {props.watchLine}
        </Text>
      )}
    </>
  );
  const stop = async () => {
    const confirmed = await confirm({
      title: m(msg("Stop this session?")),
      message: title,
      confirmText: m(msg({ context: "verb, confirm button" })`Stop`),
      destructive: true,
    });
    if (confirmed) onStop?.();
  };
  return (
    <View layout={{ flexDirection: "row", alignItems: "center" }}>
      {onOpen === null ? (
        <View layout={WORK_ROW_TEXT_LAYOUT}>{text}</View>
      ) : (
        <Pressable onPress={onOpen} layout={WORK_ROW_TEXT_LAYOUT}>
          {text}
        </Pressable>
      )}
      {props.watch === null ? null : <WatchMenu title={title} watch={props.watch} />}
      {onStop === null ? null : (
        <View layout={{ paddingRight: rem(0.75), flexShrink: 0 }}>
          <Button
            label={m(msg({ context: "verb, stops a running session" })`Stop`)}
            tone="secondary"
            compact
            onPress={() => void stop()}
          />
        </View>
      )}
    </View>
  );
}
