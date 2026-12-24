import { useAtomValue } from "@effect/atom-react";
import { botSessionStatus } from "@t3tools/client-runtime/bots";
import { resolveModelShortName } from "@t3tools/client-runtime/provider-clients";
import { formatCompactRelativeTime } from "@t3tools/client-runtime/relative-time";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotSession } from "@t3tools/contracts/bot";
import type { OrchestrationV2Subagent } from "@t3tools/contracts/orchestrationV2";
import * as DateTime from "effect/DateTime";
import { msg, part, plural } from "gt-i18n";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams, DetailRoutes } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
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
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotPage } from "./BotPage.tsx";
import { botThreadRef } from "./botPresence.ts";
import { usePushBotThread } from "./botRoutes.ts";

export function BotSessionsScreen() {
  const m = useMessages();
  return (
    <BotPage params={useRoute().params as BotRouteParams} title={() => m(msg("Sessions"))}>
      {(entry) => <BotSessionsBody entry={entry} />}
    </BotPage>
  );
}

// The newest few; the bot's chat shows every one.
const SUBAGENTS_LISTED = 10;
const ACTIVE_SUBAGENT_STATUSES: ReadonlySet<string> = new Set(["pending", "running", "waiting"]);

function BotSessionsBody(props: { readonly entry: EnvironmentBot }) {
  const m = useMessages();
  const { entry } = props;
  const sessions = entry.bot.sessions ?? [];
  const thread = useAtomValue(environmentThreadDetails.quietThreadAtom(botThreadRef(entry)));
  const subagents = [...(thread?.projection.subagents ?? [])]
    .sort((left, right) => right.updatedAt.epochMilliseconds - left.updatedAt.epochMilliseconds)
    .slice(0, SUBAGENTS_LISTED);
  const watchAll = entry.bot.watchAll !== "off";
  if (sessions.length === 0 && subagents.length === 0 && !watchAll) {
    return (
      <ListMessage
        icon="text.bubble"
        title={m(msg("No sessions yet"))}
        detail={m(msg("Ask the bot to start one in a project, and it shows up here."))}
      />
    );
  }
  return (
    <GroupedSection>
      {watchAll ? <WatchAllRow entry={entry} /> : null}
      {sessions.map((session) => (
        <SessionRow key={session.threadId} entry={entry} session={session} />
      ))}
      {subagents.map((subagent) => (
        <SubagentRow key={subagent.id} entry={entry} subagent={subagent} />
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
        {m(msg("Watching all sessions on this machine"))}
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

type WorkStatus = "needs-input" | "working" | "done" | "failed" | "stopped";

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

function SessionRow(props: { readonly entry: EnvironmentBot; readonly session: BotSession }) {
  const m = useMessages();
  const { entry, session } = props;
  // A session on a linked machine opens there, when this app is connected to it.
  const sessionEnvironmentId = session.environmentId ?? entry.environmentId;
  const ref = { environmentId: sessionEnvironmentId, threadId: session.threadId };
  const shell = useAtomValue(environmentThreadShells.quietThreadShellAtom(ref));
  const projects = useAtomValue(environmentProjects.projectsAtom);
  const openThread = usePushBotThread();
  const canStopWatching = useAtomValue(
    serverEnvironment.stopBotWatching.permissionAtom(entry.environmentId),
  );
  const canEditGoal = useAtomValue(
    serverEnvironment.watchBotThread.permissionAtom(entry.environmentId),
  );
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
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
  const title = shell?.title ?? session.title;
  return (
    <WorkRow
      entry={entry}
      kind={m(msg({ context: "a thread a bot started in a project" })`Session`)}
      title={title}
      status={status}
      details={[
        session.machine,
        project?.title,
        model,
        helpers > 0
          ? m(
              msg`${plural({ count: helpers }, { one: part`${{ count: helpers }} helper`, other: part`${{ count: helpers }} helpers` })}`,
            )
          : null,
      ]}
      goalLine={
        session.watching
          ? [
              session.goal,
              session.followUpsToday > 0
                ? m(
                    msg`${plural({ count: session.followUpsToday }, { one: part`${{ count: session.followUpsToday }} follow-up today`, other: part`${{ count: session.followUpsToday }} follow-ups today` })}`,
                  )
                : null,
            ]
              .filter((line): line is string => typeof line === "string" && line.length > 0)
              .join(" · ")
          : ""
      }
      startedAt={session.startedAt}
      onOpen={() => openThread({ ...ref, title })}
      onStop={
        status === "working" && activeRunId !== null && session.environmentId === undefined
          ? () =>
              void runAtomCommand(appAtomRegistry, threadEnvironment.interruptTurn, {
                environmentId: entry.environmentId,
                input: { threadId: session.threadId, runId: activeRunId },
              }).then((result) => alertBotFailure(m(msg("Could not stop it")), result, m))
          : null
      }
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

/** A model as the model picker names it; its id when its provider does not list it. */
function useModelLabel(
  environmentId: EnvironmentId,
  model: { readonly slug: string; readonly instanceId: string } | null,
) {
  const providers = useAtomValue(serverEnvironment.providersValueAtom(environmentId)) ?? [];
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
}) {
  const m = useMessages();
  const { entry, subagent } = props;
  const openThread = usePushBotThread();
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
  const title = subagent.title ?? m(msg({ context: "a child agent with no title" })`Subagent`);
  return (
    <WorkRow
      entry={entry}
      kind={m(msg({ context: "a child agent a bot handed work to" })`Subagent`)}
      title={title}
      status={status}
      details={[model]}
      goalLine=""
      startedAt={subagent.startedAt === null ? null : DateTime.formatIso(subagent.startedAt)}
      onOpen={
        childThreadId === null
          ? null
          : () => openThread({ environmentId: entry.environmentId, threadId: childThreadId, title })
      }
      onStop={
        active
          ? () =>
              void runAtomCommand(appAtomRegistry, threadEnvironment.interruptTurn, {
                environmentId: entry.environmentId,
                input: { threadId: subagent.threadId, subagentId: subagent.id },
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
  readonly entry: EnvironmentBot;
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
  readonly watch: SessionWatch | null;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const nowMs = useNowMinuteMs();
  const statusLabel = useWorkStatusLabel(props.status);
  const canStop = useEnvironmentScope(props.entry.environmentId, AuthOrchestrationOperateScope);
  const { title, onOpen, onStop } = props;
  const details = [
    props.kind,
    props.watch === null
      ? null
      : m(msg({ context: "a bot is woken when this session changes" })`Watching`),
    ...props.details,
    props.startedAt === null ? null : formatCompactRelativeTime(props.startedAt, m, nowMs),
  ].filter((detail): detail is string => typeof detail === "string" && detail.length > 0);
  const text = (
    <>
      <View layout={{ flexDirection: "row", alignItems: "center", gap: 8 }}>
        <Text
          fontSize={size("body")}
          color={theme.foreground}
          numberOfLines={1}
          ellipsizeMode="tail"
          iosRenderer="core-text"
          layout={{ flex: 1, minWidth: 0 }}
        >
          {title}
        </Text>
        {statusLabel === null ? null : (
          <Text
            fontSize={size("caption")}
            fontWeight="medium"
            color={workStatusColor(theme, props.status)}
            layout={{ flexShrink: 0 }}
          >
            {statusLabel}
          </Text>
        )}
      </View>
      <Text
        fontSize={size("caption")}
        color={theme.muted}
        numberOfLines={1}
        ellipsizeMode="tail"
        iosRenderer="core-text"
      >
        {details.join(" · ")}
      </Text>
      {props.goalLine === "" ? null : (
        <Text
          fontSize={size("caption")}
          color={theme.muted}
          numberOfLines={1}
          ellipsizeMode="tail"
          iosRenderer="core-text"
        >
          {props.goalLine}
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
            disabled={!canStop}
            onPress={() => void stop()}
          />
        </View>
      )}
    </View>
  );
}
