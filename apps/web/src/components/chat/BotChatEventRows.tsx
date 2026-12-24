import { useAtomValue } from "@effect/atom-react";
import type { BotChatExtra, BotStarter } from "@t3tools/client-runtime/bot-chat";
import { botReplyFailure, botRetryMessage } from "@t3tools/client-runtime/bot-chat";
import { scopedThreadKey } from "@t3tools/client-runtime/environment";
import { formatWorkingDurationLabel } from "@t3tools/client-runtime/state/models";
import { resolveProviderInstanceDisplayName } from "@t3tools/client-runtime/state/provider-instance-display";
import type { ThreadStructure } from "@t3tools/client-runtime/state/shell";
import type { RunId } from "@t3tools/contracts/baseSchemas";
import type { BotRunFailure } from "@t3tools/contracts/bot";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import { type BotStep, sameBotStep } from "@t3tools/shared/botChatActivity";
import { botRunFailureText } from "@t3tools/shared/botNotificationsCopy";
import { Link, useNavigate } from "@tanstack/react-router";
import { useGT, useMessages } from "gt-react";
import { type ReactNode, use, useId, useState } from "react";

import { useDeadlinePassed } from "../../hooks/useDeadline";
import { useComposerDraftStore } from "../../composerDraftStore";
import { draftModelSelectionApplies } from "../../lib/chatThreadActions";
import { openBotDialog, useBotForThread, useBotReaction } from "../../state/bots";
import {
  useAssistantMessageText,
  useQuietThreadShell,
  useThreadStructureValue,
} from "../../state/entities";
import { useEnvironmentLabel } from "../../state/environments";
import { EMPTY_SERVER_PROVIDERS, serverEnvironment } from "../../state/server";
import { threadEnvironment } from "../../state/threads";
import { useAtomCommand } from "../../state/use-atom-command";
import { buildThreadRouteParams } from "../../threadRoutes";
import { formatShortTimestamp, formatUpcomingTimestamp } from "../../timestampFormat";
import type { ChatMessage } from "../../types";
import { CheckIcon, RotateCcwIcon, SquareIcon, XIcon } from "~/lib/icons";
import { cn } from "~/lib/utils";
import { textDirection } from "~/textDirection";
import { useBotShowWork } from "../bots/botShowWork";
import { BotChatWords } from "../bots/BotSessionPill";
import { BotPetAvatar } from "../bots/BotPetAvatar";
import { toastBotFailure } from "../bots/botFailureToast";
import { useBotStepLabel, useWorkingMinutes } from "../bots/botStatusCopy";
import { useBotPet } from "../bots/petRegistry";
import { useStopTurn } from "../bots/useStopTurn";
import { Button } from "../ui/button";
import { Empty, EmptyContent, EmptyHeader, EmptyMedia, EmptyTitle } from "../ui/empty";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import { BotChatCtx } from "./botChatContext";
import { type TimelineRow, TimelineRowCtx } from "./timelineRowContext";

const PILL_CLASS =
  "flex min-h-8 w-fit max-w-full items-center gap-1.5 rounded-full border border-border ps-1.5 pe-3 text-muted-foreground text-sm";

const THINKING: BotStep = { kind: "thinking" };

function petStateOf(step: BotStep["kind"]) {
  switch (step) {
    case "reading":
    case "searching":
    case "browsing":
      return "searching";
    case "thinking":
    case "waiting":
      return "thinking";
    case "editing":
    case "running":
    case "writing":
      return "working";
  }
}

/** One line while the bot works: its pet, what it does and for how long. It opens the work. */
export function BotChatStatus({
  step,
  streamingReply,
}: {
  readonly step: BotStep | null;
  readonly streamingReply: Extract<TimelineRow, { kind: "bot-status" }>["streamingReply"];
}) {
  const ctx = use(TimelineRowCtx);
  const bot = use(BotChatCtx)!;
  const gt = useGT();
  // Once the bot stops, the line fades out what it last said, in the place it keeps.
  const [said, setSaid] = useState(step);
  if (step !== null && !sameBotStep(step, said)) setSaid(step);
  const line = step ?? said;
  // Reads the reply's text as its bubble does, so the two swap in one render.
  const liveText = useAssistantMessageText(
    streamingReply === undefined ? null : ctx.threadRef,
    streamingReply?.itemId,
  );
  const pet = useBotPet(bot.environmentId, bot.petId);
  const label = useBotStepLabel(bot.environmentId, line ?? THINKING);
  const startedAt = useQuietThreadShell(ctx.threadRef)?.runtime?.activityStartedAt ?? null;
  const minutes = useWorkingMinutes(
    step === null || startedAt === null ? null : Date.parse(startedAt),
  );
  const [, setShowWork] = useBotShowWork(ctx.threadRef);
  const { stop, disabled } = useStopTurn(bot.environmentId);
  const reaction = useBotReaction(bot.environmentId, bot.botId);
  const state = reaction ?? petStateOf((line ?? THINKING).kind);
  if (streamingReply !== undefined && (liveText ?? streamingReply.text).trim() !== "") return null;
  if (line === null) return <div className="h-11" />;
  const content = (
    <>
      <BotPetAvatar pet={pet} state={state} size={22} animate={reaction !== null} />
      <BotChatWords text={label} />
      {minutes === null ? null : <span className="tabular-nums">· {minutes}</span>}
    </>
  );
  const { threadRef } = ctx;
  if (step === null || threadRef === null) {
    return (
      <div className="pb-3" aria-hidden={step === null || undefined}>
        <div className={cn(PILL_CLASS, "t3-bot-pill-in", step === null && "t3-bot-pill-out")}>
          {content}
        </div>
      </div>
    );
  }
  const stopLabel = gt`Stop ${{ name: bot.botName }}`;
  return (
    <div className="flex items-center gap-1 pb-3" data-bot-chat-status="">
      <span role="status" className="sr-only">
        {label}
      </span>
      <SharedTooltipTrigger
        render={
          <button
            type="button"
            className={cn(
              PILL_CLASS,
              "t3-bot-pill-in cursor-pointer outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring pointer-coarse:min-h-11",
            )}
            onClick={() => setShowWork(true)}
          />
        }
        label={gt`Show work`}
      >
        {content}
      </SharedTooltipTrigger>
      <SharedTooltipTrigger
        render={
          <Button
            type="button"
            size="icon-sm-pill"
            variant="ghost-muted"
            aria-label={stopLabel}
            disabled={disabled}
            onClick={() => void stop({ threadId: threadRef.threadId })}
          />
        }
        label={stopLabel}
      >
        <SquareIcon />
      </SharedTooltipTrigger>
    </div>
  );
}

/** A failure in the chat: what went wrong, the ways on from it, and the provider's own words. */
function BotFailureRow({
  title,
  details,
  children,
}: {
  readonly title: string;
  readonly details: string | null;
  readonly children?: ReactNode;
}) {
  const gt = useGT();
  const bot = use(BotChatCtx)!;
  const pet = useBotPet(bot.environmentId, bot.petId);
  const detailsId = useId();
  const [open, setOpen] = useState(false);
  return (
    <div className="flex flex-col items-start gap-2 pb-5" data-bot-failure="">
      <div className={cn(PILL_CLASS, "t3-bot-pill-in rounded-2xl py-1")}>
        <BotPetAvatar pet={pet} state="oops" size={22} animate={false} />
        <span className="min-w-0 wrap-anywhere" dir={textDirection(title)}>
          {title}
        </span>
      </div>
      <div className="flex flex-wrap items-center gap-1.5 empty:hidden">
        {children}
        {details === null ? null : (
          <Button
            type="button"
            size="sm"
            variant="ghost-muted"
            aria-expanded={open}
            aria-controls={detailsId}
            onClick={() => setOpen(!open)}
          >
            {gt({ context: "what a provider said when a bot's run failed" })`Details`}
          </Button>
        )}
      </div>
      {open && details !== null ? (
        <p
          id={detailsId}
          className="max-w-[85%] whitespace-pre-wrap wrap-anywhere px-1 text-muted-foreground text-xs"
        >
          {details}
        </p>
      ) : null}
    </div>
  );
}

const selectRuns = (structure: ThreadStructure | null) => structure?.runs;

/**
 * Why a run failed in words, and whether what it waits for has passed. `usualModel` stands in for
 * a run the chat has not loaded.
 */
function useFailureText(
  failure: BotRunFailure | null,
  runId: RunId,
  usualModel: ModelSelection | undefined,
) {
  const m = useMessages();
  const ctx = use(TimelineRowCtx);
  const bot = use(BotChatCtx)!;
  const machine = useEnvironmentLabel(bot.environmentId);
  const failedModel = useThreadStructureValue(ctx.threadRef, selectRuns)?.find(
    (run) => run.id === runId,
  )?.modelSelection;
  const instanceId = (failedModel ?? usualModel)?.instanceId;
  const providers =
    useAtomValue(serverEnvironment.providersValueAtom(bot.environmentId)) ?? EMPTY_SERVER_PROVIDERS;
  const provider = providers.find((candidate) => candidate.instanceId === instanceId);
  const resetsAt = failure?.resetsAt ?? null;
  const resetPassed = useDeadlinePassed(resetsAt === null ? null : Date.parse(resetsAt));
  const text = botRunFailureText(
    failure ?? { reason: "provider", message: "", retryable: false },
    {
      time:
        resetsAt === null || resetPassed
          ? undefined
          : formatUpcomingTimestamp(resetsAt, ctx.timestampFormat, undefined, undefined, m),
      provider: provider === undefined ? undefined : resolveProviderInstanceDisplayName(provider),
      machine: machine ?? undefined,
    },
    m,
  );
  const details = failure?.message.trim() ?? "";
  return {
    text,
    details: failure?.reason === "provider" && details !== "" ? details : null,
    instanceId,
    failedModel,
    resetPassed,
  };
}

/** Where the status line was when the reply to the user's own message failed. */
export function BotReplyFailed({
  runId,
  message,
}: {
  readonly runId: RunId;
  readonly message: ChatMessage;
}) {
  const gt = useGT();
  const m = useMessages();
  const navigate = useNavigate();
  const ctx = use(TimelineRowCtx);
  const bot = use(BotChatCtx)!;
  const shell = useQuietThreadShell(ctx.threadRef);
  const failure = botReplyFailure(shell?.runtime ?? null);
  const { text, details, instanceId, failedModel, resetPassed } = useFailureText(
    failure,
    runId,
    shell?.modelSelection,
  );
  // Another provider picked in the composer waits there for the next message.
  const picked = useComposerDraftStore(({ draftsByThreadKey }) => {
    const draft =
      ctx.threadRef === null ? undefined : draftsByThreadKey[scopedThreadKey(ctx.threadRef)];
    return draft?.activeProvider && draftModelSelectionApplies(draft, true)
      ? draft.modelSelectionByProvider[draft.activeProvider]
      : undefined;
  });
  const nextModel = picked ?? shell?.modelSelection;
  const updateMetadata = useAtomCommand(threadEnvironment.updateMetadata);
  const [busy, setBusy] = useState(false);
  const send = bot.onSendReply;
  const retryMessage = botRetryMessage(message);
  const reason = failure?.reason ?? "provider";
  const resetsAt = failure?.resetsAt ?? null;
  const waitsForReset = reason === "usage_limit" && resetsAt !== null && !resetPassed;
  // The same model fails the same way until its limit resets.
  const otherModel =
    failedModel !== undefined &&
    nextModel !== undefined &&
    (nextModel.instanceId !== failedModel.instanceId || nextModel.model !== failedModel.model);
  const recovery = shell?.limitRecovery;
  const scheduled =
    waitsForReset &&
    recovery?.runId === runId &&
    recovery.resetAt === resetsAt &&
    recovery.autoResume;
  const time = resetsAt === null ? "" : formatShortTimestamp(resetsAt, ctx.timestampFormat);
  const retry = async () => {
    if (send === undefined || retryMessage === null) return;
    setBusy(true);
    await send(retryMessage);
    setBusy(false);
  };
  const setAutoResume = async (autoResume: boolean) => {
    if (ctx.threadRef === null || resetsAt === null) return;
    setBusy(true);
    const result = await updateMetadata({
      environmentId: bot.environmentId,
      input: {
        threadId: ctx.threadRef.threadId,
        limitRecovery: { runId, resetAt: resetsAt, autoResume },
      },
    });
    setBusy(false);
    toastBotFailure(gt`Could not change auto-resume`, result, m);
  };
  return (
    <BotFailureRow title={text} details={details}>
      {!ctx.canOperateThread ? null : (
        <>
          {reason === "usage_limit" ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() =>
                openBotDialog({
                  kind: "settings",
                  environmentId: bot.environmentId,
                  botId: bot.botId,
                })
              }
            >
              {gt`Use another model`}
            </Button>
          ) : null}
          {reason === "sign_in" && instanceId !== undefined ? (
            <Button
              type="button"
              size="sm"
              onClick={() =>
                void navigate({
                  to: "/settings/providers",
                  search: { environmentId: bot.environmentId, instanceId },
                })
              }
            >
              {gt`Sign in`}
            </Button>
          ) : null}
          {scheduled ? (
            <>
              <span className="px-1 text-muted-foreground text-sm tabular-nums">
                {gt`Resumes ${{ time }}`}
              </span>
              <Button
                type="button"
                size="sm"
                variant="ghost-muted"
                disabled={busy}
                onClick={() => void setAutoResume(false)}
              >
                {gt`Cancel`}
              </Button>
            </>
          ) : waitsForReset && !otherModel ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => void setAutoResume(true)}
            >
              {gt`Try at ${{ time }}`}
            </Button>
          ) : null}
          {(!waitsForReset || otherModel) && send !== undefined && retryMessage !== null ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() => void retry()}
            >
              <RotateCcwIcon />
              {gt`Try again`}
            </Button>
          ) : null}
        </>
      )}
    </BotFailureRow>
  );
}

/** A run the bot took on its own that failed, such as a routine at night. */
function BotRunFailed({
  extra,
}: {
  readonly extra: Extract<BotChatExtra, { kind: "run-failed" }>;
}) {
  const gt = useGT();
  const m = useMessages();
  const bot = use(BotChatCtx)!;
  const { failure } = extra;
  const own = useBotForThread(use(TimelineRowCtx).threadRef)?.bot;
  const { text, details } = useFailureText(
    failure,
    extra.runId,
    own?.routineModelSelection ?? own?.modelSelection,
  );
  const retryRun = useAtomCommand(serverEnvironment.retryBotRun);
  const [running, setRunning] = useState(false);
  const runAgain = async () => {
    setRunning(true);
    const result = await retryRun({
      environmentId: bot.environmentId,
      input: { botId: bot.botId, runId: extra.runId },
    });
    setRunning(false);
    toastBotFailure(gt`Could not run it again`, result, m);
  };
  // A missed routine's own sentence names it.
  const about = failure?.reason === "missed" ? undefined : failure?.about;
  return (
    <BotFailureRow
      title={about === undefined ? text : gt`${{ about }} failed: ${{ reason: text }}`}
      details={details}
    >
      {extra.canRetry ? (
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={running}
          onClick={() => void runAgain()}
        >
          <RotateCcwIcon />
          {gt`Run again`}
        </Button>
      ) : null}
    </BotFailureRow>
  );
}

function BotSessionEnded({
  extra,
}: {
  readonly extra: Extract<BotChatExtra, { kind: "session-ended" }>;
}) {
  const gt = useGT();
  const m = useMessages();
  const time = extra.tookMs === null ? null : formatWorkingDurationLabel(extra.tookMs, m);
  return (
    <div className="pb-5">
      <Link
        to="/$environmentId/$threadId"
        params={buildThreadRouteParams(extra.ref)}
        className="flex min-h-8 w-fit max-w-full items-center gap-2 rounded-full border border-border px-3 text-muted-foreground text-sm outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring pointer-coarse:min-h-11"
        data-bot-session-ended={extra.outcome}
      >
        {extra.outcome === "done" ? (
          <CheckIcon aria-hidden className="size-3.5 shrink-0 text-success" />
        ) : (
          <XIcon aria-hidden className="size-3.5 shrink-0 text-destructive" />
        )}
        <span className="min-w-0 truncate text-foreground">{extra.title}</span>
        <span className="shrink-0 tabular-nums">
          {extra.outcome === "failed"
            ? gt({ context: "what a session a bot started is doing" })`Failed`
            : time === null
              ? gt({ context: "what a session a bot started is doing" })`Done`
              : gt({ context: "a session a bot started finished" })`Done in ${{ time }}`}
        </span>
        <span className="shrink-0 font-medium text-foreground">
          {gt({ context: "verb, opens a thread" })`Open`}
        </span>
      </Link>
    </div>
  );
}

export function BotChatExtraRow({ extra }: { readonly extra: BotChatExtra }) {
  const gt = useGT();
  const ctx = use(TimelineRowCtx);
  switch (extra.kind) {
    case "run-failed":
      return <BotRunFailed extra={extra} />;
    case "session-ended":
      return <BotSessionEnded extra={extra} />;
    case "stopped-by-you":
      return (
        <p className="pt-1 pb-4 text-center text-muted-foreground text-xs tabular-nums">
          {gt`You stopped this · ${{
            time: formatShortTimestamp(extra.createdAt, ctx.timestampFormat),
          }}`}
        </p>
      );
    case "new": {
      const label = gt({ context: "marks where unread messages start" })`New`;
      return (
        <div
          role="separator"
          aria-label={label}
          className="flex items-center gap-3 pt-1 pb-4 font-medium text-muted-foreground text-xs before:h-px before:flex-1 before:bg-border after:h-px after:flex-1 after:bg-border"
        >
          {label}
        </div>
      );
    }
  }
}

/** Buttons that send their words as the user's message, once. */
function BotMessageButtons({
  messages,
  centered = false,
}: {
  readonly messages: ReadonlyArray<string>;
  readonly centered?: boolean;
}) {
  const send = use(BotChatCtx)!.onSendReply;
  const [sending, setSending] = useState(false);
  if (send === undefined) return null;
  const sendWords = async (text: string) => {
    setSending(true);
    await send({ text });
    setSending(false);
  };
  return (
    <div className={cn("flex flex-wrap gap-2", centered && "justify-center")}>
      {messages.map((text) => (
        <Button
          key={text}
          type="button"
          size="multiline"
          variant="outline"
          disabled={sending}
          dir={textDirection(text)}
          onClick={() => void sendWords(text)}
        >
          {text}
        </Button>
      ))}
    </div>
  );
}

export function BotChatChoices({ choices }: { readonly choices: ReadonlyArray<string> }) {
  return (
    <div className="pb-5" data-bot-reply-choices="">
      <BotMessageButtons messages={choices} />
    </div>
  );
}

/** An empty chat: its pet, and first messages to send with one press. */
export function BotChatGreeting({ starters }: { readonly starters: ReadonlyArray<BotStarter> }) {
  const gt = useGT();
  const bot = use(BotChatCtx)!;
  const pet = useBotPet(bot.environmentId, bot.petId);
  const messages = starters.map((starter) => {
    switch (starter.kind) {
      case "job":
        return starter.example;
      case "abilities":
        return gt`What can you do?`;
      case "every-morning":
        return gt`Do this every morning`;
    }
  });
  return (
    <Empty size="compact">
      <EmptyMedia>
        <BotPetAvatar pet={pet} state="idle" size={96} animate={false} />
      </EmptyMedia>
      <EmptyHeader>
        <EmptyTitle>{gt`Say hello to ${{ name: bot.botName }}`}</EmptyTitle>
      </EmptyHeader>
      <EmptyContent>
        <BotMessageButtons messages={messages} centered />
      </EmptyContent>
    </Empty>
  );
}
