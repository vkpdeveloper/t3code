import { useAtomValue } from "@effect/atom-react";
import { type BotChatExtra, botReplyFailure } from "@t3tools/client-runtime/bot-chat";
import { botWorkingMinutes } from "@t3tools/client-runtime/bot-status";
import {
  type EnvironmentThreadStructure,
  formatWorkingDurationLabel,
} from "@t3tools/client-runtime/state/models";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import { threadLimitNoticeResetAt } from "@t3tools/client-runtime/state/thread-execution";
import type { RunId } from "@t3tools/contracts/baseSchemas";
import type { BotRunFailure } from "@t3tools/contracts/bot";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import { botRunFailureText } from "@t3tools/shared/botNotificationsCopy";
import { modelSelectionsEqual } from "@t3tools/shared/model";
import {
  CHATGPT_USAGE_LIMIT_CODE,
  CHATGPT_WORKSPACE_USAGE_LIMIT_CODE,
} from "@t3tools/shared/usageLimits";
import { msg } from "gt-i18n";
import { useCallback, useState } from "react";
import { Text, View } from "nitro-ui-renderer";

import { useFormattingLocale, useMessages } from "../../i18n/messages.ts";
import { openAppLink } from "../../navigation/rootNavigation.ts";
import { environmentBotKey, environmentBots } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { useDeadlinePassed, useNowAfter } from "../../state/threadList.ts";
import {
  composerSettingsAtom,
  environmentThreadDetails,
  environmentThreadShells,
  threadEnvironment,
} from "../../state/threads.ts";
import { Button } from "../../ui/Button.tsx";
import { EnterView } from "../../ui/enterMotion.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { alert, dismissKeyboard } from "../../ui/uikit.ts";
import { openModelPicker, openModelPickerForDraft } from "../modelPicker/ModelPicker.tsx";
import { UsageLimitRecoveryCard } from "../thread/UsageLimitRecoveryCard.tsx";
import { useTimelineActions } from "../thread/Timeline.tsx";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import {
  always,
  type BotChatMessage,
  GUTTER,
  NOTICE_ENTERS,
  NOTICE_ROW_LAYOUT,
  REPLY_ROW_LAYOUT,
  useBotChat,
} from "./botChatContext.ts";
import { BOT_RUN_TRIGGER_LABELS } from "./botCopy.ts";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { useBotScreenActive, useMachineLabel } from "./botPresence.ts";
import { usePushBotThread } from "./botRoutes.ts";
import { setBotShowWork } from "./botShowWork.ts";
import { STEP_PET_STATES, useBotStep, useBotStepLabel } from "./botStep.ts";
import { clockTime, upcomingTime } from "./chatTime.ts";
import { useBotPet } from "./petSprites.ts";

const PILL_RADIUS = MIN_TOUCH_TARGET / 2;
const PILL_LAYOUT = {
  minHeight: MIN_TOUCH_TARGET,
  flexDirection: "row",
  alignItems: "center",
  alignSelf: "flex-start",
  maxWidth: "100%",
  borderWidth: 1,
} as const;

/**
 * One line for as long as the bot works: its pet, what it does, for how long, and Stop. It alone
 * reads the live thread and draws again only when the step changes, so streamed text costs nothing.
 */
export function BotWorkingRow(props: { readonly runId: RunId; readonly startedAt: string | null }) {
  const { runId, startedAt } = props;
  const { entry, onStop } = useBotChat();
  const { threadRef } = useTimelineActions();
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const step = useBotStep(threadRef, runId);
  const label = useBotStepLabel(entry.environmentId, step);
  const minutes = botWorkingMinutes(
    startedAt === null ? null : Date.parse(startedAt),
    useNowMinuteMs(),
  );
  const pet = useBotPet(entry.environmentId, entry.bot.pet);
  const active = useBotScreenActive();
  const reaction = useAtomValue(
    environmentBots.botReactionAtom(environmentBotKey(entry.environmentId, entry.bot.id)),
  );
  const [stopping, setStopping] = useState<RunId | null>(null);
  const isStopping = stopping === runId;
  return (
    <EnterView motion={always(NOTICE_ENTERS)} motionKey={runId} layout={NOTICE_ROW_LAYOUT}>
      <View layout={PILL_LAYOUT} style={{ borderColor: theme.border, cornerRadius: PILL_RADIUS }}>
        <Pressable
          onPress={() => setBotShowWork(entry, true)}
          layout={{
            minHeight: MIN_TOUCH_TARGET,
            flexDirection: "row",
            alignItems: "center",
            flexShrink: 1,
            minWidth: 0,
            gap: 6,
            paddingLeft: 8,
            paddingRight: 14,
          }}
        >
          <BotPetAvatar
            pet={pet}
            state={reaction ?? (step === null ? "working" : STEP_PET_STATES[step.kind])}
            size={26}
            motion={active ? "auto" : "still"}
            loop={reaction !== null}
          />
          <EnterView
            motion={always({ duration: 0.16 })}
            motionKey={label}
            layout={{ flexShrink: 1, minWidth: 0 }}
          >
            <Text fontSize={size("footnote")} color={theme.secondary} numberOfLines={2}>
              {minutes === null
                ? label
                : `${label} · ${formatWorkingDurationLabel(minutes * 60_000, m)}`}
            </Text>
          </EnterView>
        </Pressable>
        {onStop === undefined ? null : (
          <>
            <View layout={{ width: 1, height: 20 }} style={{ background: theme.border }} />
            <Pressable
              accessibilityTitle={m(msg`Stop ${{ name: entry.bot.name }}`)}
              disabled={isStopping}
              onPress={() => {
                setStopping(runId);
                void onStop().finally(() => setStopping(null));
              }}
              layout={{
                minHeight: MIN_TOUCH_TARGET,
                flexDirection: "row",
                alignItems: "center",
                flexShrink: 0,
                gap: 6,
                paddingLeft: 14,
                paddingRight: 16,
              }}
            >
              <Icon
                name="stop.fill"
                size={12}
                color={isStopping ? theme.muted : theme.foreground}
              />
              <Text
                fontSize={size("footnote")}
                fontWeight="medium"
                color={isStopping ? theme.muted : theme.foreground}
              >
                {m(msg({ context: "verb, button" })`Stop`)}
              </Text>
            </Pressable>
          </>
        )}
      </View>
    </EnterView>
  );
}

interface FailedRun {
  readonly rowId: string;
  readonly runId: RunId;
  /** Null when nothing says why. */
  readonly failure: BotRunFailure | null;
  /** What it was doing, for a run nobody watched. */
  readonly about: string | null;
  readonly again: { readonly label: string; readonly run: () => Promise<unknown> } | null;
  /** The model another try would use, and how to choose one. */
  readonly model: ModelSelection | null;
  readonly onPickModel: (() => void) | null;
}

/** Offers to continue the run by itself once the limit resets; only the latest run can. */
function TryAtReset(props: { readonly resetsAt: string; readonly time: string }) {
  const m = useMessages();
  const { threadRef } = useTimelineActions();
  const shell = useAtomValue(environmentThreadShells.quietThreadShellAtom(threadRef));
  const [pending, setPending] = useState(false);
  const runId = shell?.latestRun?.runId;
  if (shell === null || runId === undefined || shell.settledOverride === "settled") return null;
  const recovery = shell.limitRecovery;
  const scheduled =
    recovery?.runId === runId &&
    recovery.resetAt === props.resetsAt &&
    recovery.autoResume === true;
  return (
    <Button
      label={
        scheduled
          ? m(msg`Will try at ${{ time: props.time }}`)
          : m(msg`Try at ${{ time: props.time }}`)
      }
      icon={scheduled ? "checkmark" : "clock"}
      loading={pending}
      onPress={() => {
        setPending(true);
        void runAtomCommand(appAtomRegistry, threadEnvironment.updateMetadata, {
          environmentId: threadRef.environmentId,
          input: {
            threadId: threadRef.threadId,
            limitRecovery: { runId, resetAt: props.resetsAt, autoResume: !scheduled },
          },
        }).then((result) => {
          setPending(false);
          alertBotFailure(m(msg("Could not change limit recovery.")), result, m);
        });
      }}
    />
  );
}

/** Why a run ended without an answer, and what gets the user one. */
function FailedRow(props: { readonly failed: FailedRun }) {
  const { failed } = props;
  const { entry } = useBotChat();
  const { threadRef } = useTimelineActions();
  const { environmentId } = entry;
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const locale = useFormattingLocale();
  const pet = useBotPet(environmentId, entry.bot.pet);
  const machine = useMachineLabel(environmentId);
  const readModel = useCallback(
    (thread: EnvironmentThreadStructure | null) =>
      thread?.projection.runs.find((run) => run.id === failed.runId)?.modelSelection ?? null,
    [failed.runId],
  );
  const failedModel = useAtomValue(environmentThreadDetails.quietThreadAtom(threadRef), readModel);
  const instanceId = failedModel?.instanceId ?? failed.model?.instanceId;
  const provider = useAtomValue(serverEnvironment.providersValueAtom(environmentId))?.find(
    (candidate) => candidate.instanceId === instanceId,
  );
  const shell = useAtomValue(environmentThreadShells.quietThreadShellAtom(threadRef));
  const isLatest = shell?.latestRun?.runId === failed.runId;
  const { failure } = failed;
  const limited = failure?.reason === "usage_limit";
  const resetsAt = limited ? (failure.resetsAt ?? null) : null;
  const resetPassed = useDeadlinePassed(resetsAt === null ? null : Date.parse(resetsAt));
  const nowMs = useNowAfter(resetsAt === null ? null : Date.parse(resetsAt));
  const [retrying, setRetrying] = useState(false);
  const waiting = resetsAt !== null && !resetPassed;
  const time = waiting ? upcomingTime(locale, new Date(resetsAt), nowMs) : undefined;
  const otherModel =
    failedModel !== null &&
    failed.model !== null &&
    !modelSelectionsEqual(failed.model, failedModel);
  // The same model fails the same way until its limit resets.
  const again = waiting && !otherModel ? null : failed.again;
  const title =
    failure === null
      ? m(msg("Something broke"))
      : botRunFailureText(
          failure,
          {
            ...(time === undefined ? {} : { time }),
            ...(provider?.displayName === undefined ? {} : { provider: provider.displayName }),
            ...(machine === null ? {} : { machine }),
          },
          m,
        );
  const code = shell?.runtime?.lastErrorCode;
  // OpenAI asks for its own notice where a ChatGPT plan's limit shows.
  const chatGptNotice =
    isLatest && (code === CHATGPT_USAGE_LIMIT_CODE || code === CHATGPT_WORKSPACE_USAGE_LIMIT_CODE);
  const buttons = [
    limited && failed.onPickModel !== null ? (
      <Button key="model" label={m(msg("Use another model"))} onPress={failed.onPickModel} />
    ) : null,
    waiting && isLatest && !otherModel && !chatGptNotice && time !== undefined ? (
      <TryAtReset
        key="later"
        resetsAt={threadLimitNoticeResetAt(shell, nowMs) ?? resetsAt}
        time={time}
      />
    ) : null,
    failure?.reason === "sign_in" ? (
      <Button
        key="sign-in"
        label={m(msg("Sign in"))}
        onPress={() => openAppLink({ kind: "settings", screen: { name: "Providers" } })}
      />
    ) : null,
    again === null ? null : (
      <Button
        key="again"
        label={again.label}
        icon="arrow.clockwise"
        loading={retrying}
        onPress={() => {
          setRetrying(true);
          void again.run().finally(() => setRetrying(false));
        }}
      />
    ),
    failure?.reason === "provider" && failure.message.trim() !== "" ? (
      <Button
        key="details"
        label={m(msg("Details"))}
        tone="text"
        onPress={() => alert(title, failure.message)}
      />
    ) : null,
  ].filter((button) => button !== null);
  return (
    <EnterView motion={always(NOTICE_ENTERS)} motionKey={failed.rowId} layout={NOTICE_ROW_LAYOUT}>
      {chatGptNotice ? (
        <UsageLimitRecoveryCard thread={shell} environmentId={environmentId} />
      ) : (
        <View
          layout={{
            ...PILL_LAYOUT,
            gap: 8,
            paddingLeft: 8,
            paddingRight: 16,
            paddingTop: 6,
            paddingBottom: 6,
          }}
          style={{ borderColor: theme.border, cornerRadius: PILL_RADIUS }}
        >
          <BotPetAvatar pet={pet} state="oops" size={26} />
          <View layout={{ flexShrink: 1, minWidth: 0 }}>
            {failed.about === null ? null : (
              <Text fontSize={size("caption")} color={theme.muted} numberOfLines={2}>
                {failed.about}
              </Text>
            )}
            <Text fontSize={size("footnote")} color={theme.foreground} numberOfLines={0}>
              {title}
            </Text>
          </View>
        </View>
      )}
      {buttons.length === 0 ? null : (
        <View layout={{ flexDirection: "row", flexWrap: "wrap", gap: 8 }}>{buttons}</View>
      )}
    </EnterView>
  );
}

/** The user's last message got no answer. */
export function BotReplyFailedRow(props: {
  readonly rowId: string;
  readonly runId: RunId;
  readonly retry: BotChatMessage | null;
}) {
  const { retry, runId } = props;
  const { onSend } = useBotChat();
  const { threadRef } = useTimelineActions();
  const m = useMessages();
  const shell = useAtomValue(environmentThreadShells.quietThreadShellAtom(threadRef));
  const picked = useAtomValue(composerSettingsAtom(threadRef)).modelSelection;
  return (
    <FailedRow
      failed={{
        rowId: props.rowId,
        runId,
        failure: shell?.latestRun?.runId === runId ? botReplyFailure(shell.runtime) : null,
        about: null,
        again:
          onSend === undefined || retry === null
            ? null
            : { label: m(msg("Try again")), run: () => onSend(retry) },
        model: picked ?? shell?.modelSelection ?? null,
        onPickModel: onSend === undefined ? null : () => openModelPicker(threadRef),
      }}
    />
  );
}

/** A run the bot took on its own failed. */
function OwnRunFailedRow(props: {
  readonly extra: Extract<BotChatExtra, { readonly kind: "run-failed" }>;
}) {
  const { extra } = props;
  const { failure, runId, trigger } = extra;
  const { entry } = useBotChat();
  const { bot, environmentId } = entry;
  const m = useMessages();
  const canUpdate = useAtomValue(serverEnvironment.updateBot.permissionAtom(environmentId));
  const model = bot.routineModelSelection ?? bot.modelSelection;
  return (
    <FailedRow
      failed={{
        rowId: extra.id,
        runId,
        failure,
        // A missed routine's title is in the sentence itself.
        about:
          failure?.reason === "missed"
            ? null
            : (failure?.about ?? (trigger == null ? null : m(BOT_RUN_TRIGGER_LABELS[trigger]))),
        again: extra.canRetry
          ? {
              label: m(msg("Run again")),
              run: () =>
                runAtomCommand(appAtomRegistry, serverEnvironment.retryBotRun, {
                  environmentId,
                  input: { botId: bot.id, runId },
                }).then((result) => alertBotFailure(m(msg("Could not run it again")), result, m)),
            }
          : null,
        model,
        onPickModel: canUpdate
          ? () =>
              openModelPickerForDraft({
                environmentId,
                projectId: bot.projectId,
                selection: model,
                runtimeMode: "full-access",
                fixedRuntime: true,
                onUpdateRuntimeMode: () => {},
                onSelectModel: (selection) =>
                  void runAtomCommand(appAtomRegistry, serverEnvironment.updateBot, {
                    environmentId,
                    input: { botId: bot.id, routineModelSelection: selection },
                  }).then((result) =>
                    alertBotFailure(m(msg("Could not change the model")), result, m),
                  ),
              })
          : null,
      }}
    />
  );
}

/** One of its sessions is over; the row opens it. */
function SessionEndedRow(props: {
  readonly extra: Extract<BotChatExtra, { readonly kind: "session-ended" }>;
}) {
  const { extra } = props;
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const openThread = usePushBotThread();
  const failed = extra.outcome === "failed";
  const { title } = extra;
  const duration =
    extra.tookMs !== null && extra.tookMs >= 60_000
      ? formatWorkingDurationLabel(extra.tookMs, m)
      : null;
  return (
    <View layout={NOTICE_ROW_LAYOUT}>
      <Pressable
        onPress={() => {
          // The bot's chat keeps its keyboard up, which would otherwise stay over the session.
          dismissKeyboard();
          openThread({ ...extra.ref, title });
        }}
        layout={{
          ...PILL_LAYOUT,
          gap: 10,
          paddingLeft: 14,
          paddingRight: 14,
          paddingTop: 6,
          paddingBottom: 6,
        }}
        style={{ borderColor: theme.border, cornerRadius: PILL_RADIUS }}
      >
        <Icon
          name={failed ? "exclamationmark.circle" : "checkmark.circle"}
          size={16}
          color={failed ? theme.danger : theme.done}
        />
        <Text
          fontSize={size("footnote")}
          color={theme.foreground}
          numberOfLines={2}
          layout={{ flexShrink: 1, minWidth: 0 }}
        >
          {failed
            ? m(msg({ context: "a session a bot started" })`${{ title }} · failed`)
            : duration === null
              ? m(msg({ context: "a session a bot started" })`${{ title }} · done`)
              : m(
                  msg({
                    context: "a session a bot started",
                  })`${{ title }} · done in ${{ duration }}`,
                )}
        </Text>
        <Text
          fontSize={size("footnote")}
          fontWeight="medium"
          color={theme.primaryText}
          layout={{ flexShrink: 0 }}
        >
          {m(msg({ context: "verb, button" })`Open`)}
        </Text>
      </Pressable>
    </View>
  );
}

function StoppedRow(props: { readonly createdAt: string }) {
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const time = clockTime(useFormattingLocale(), new Date(props.createdAt));
  return (
    <View layout={{ ...REPLY_ROW_LAYOUT, alignItems: "center", paddingBottom: rem(0.75) }}>
      <Text fontSize={size("caption")} color={theme.muted} textAlign="center" numberOfLines={0}>
        {m(msg`You stopped this · ${{ time }}`)}
      </Text>
    </View>
  );
}

function NewDivider() {
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const line = (
    <View layout={{ flex: 1, height: 1 }} style={{ background: theme.primaryText, opacity: 0.4 }} />
  );
  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 10,
        paddingLeft: GUTTER,
        paddingRight: GUTTER,
        paddingTop: 8,
        paddingBottom: 12,
      }}
    >
      {line}
      <Text fontSize={size("caption")} fontWeight="medium" color={theme.primaryText}>
        {m(msg({ context: "divider above the messages you have not read" })`New`)}
      </Text>
      {line}
    </View>
  );
}

/** What a bot's chat tells between its messages. */
export function BotChatExtraNotice(props: { readonly extra: BotChatExtra }) {
  const { extra } = props;
  switch (extra.kind) {
    case "run-failed":
      return <OwnRunFailedRow extra={extra} />;
    case "session-ended":
      return <SessionEndedRow extra={extra} />;
    case "stopped-by-you":
      return <StoppedRow createdAt={extra.createdAt} />;
    case "new":
      return <NewDivider />;
  }
}

/** Buttons that each send their words as a message: the bot's answers to pick, or first things. */
export function BotSendButtons(props: {
  /** Names the set, so a tap in one does not lock the next. */
  readonly id: string;
  readonly texts: ReadonlyArray<string>;
  readonly centered?: boolean;
}) {
  const { id } = props;
  const { onSend } = useBotChat();
  const theme = useTheme();
  const size = useTextRoles();
  const [sent, setSent] = useState<{ readonly id: string; readonly text: string } | null>(null);
  if (onSend === undefined) return null;
  const locked = sent?.id === id;
  return (
    <View
      layout={{
        flexDirection: "row",
        flexWrap: "wrap",
        justifyContent: props.centered === true ? "center" : "flex-start",
        gap: 8,
      }}
    >
      {props.texts.map((text) => (
        <Pressable
          key={text}
          disabled={locked}
          onPress={() => {
            setSent({ id, text });
            void onSend({ text }).finally(() => setSent(null));
          }}
          layout={{
            minHeight: MIN_TOUCH_TARGET,
            maxWidth: "100%",
            justifyContent: "center",
            borderWidth: 1,
            paddingLeft: 16,
            paddingRight: 16,
            paddingTop: 8,
            paddingBottom: 8,
          }}
          style={{
            borderColor: theme.border,
            background: locked && sent.text === text ? theme.subtle : theme.screenClear,
            cornerRadius: PILL_RADIUS,
          }}
        >
          <Text
            fontSize={size("label")}
            fontWeight="medium"
            color={locked ? theme.muted : theme.primaryText}
            numberOfLines={0}
          >
            {text}
          </Text>
        </Pressable>
      ))}
    </View>
  );
}
