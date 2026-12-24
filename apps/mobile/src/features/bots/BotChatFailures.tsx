import { StackActions, useNavigation } from "@react-navigation/native";
import { useAtomValue } from "@effect/atom-react";
import { type BotChatExtra, botReplyFailure } from "@t3tools/client-runtime/bot-chat";
import { threadLimitNoticeResetAt } from "@t3tools/client-runtime/state/thread-execution";
import type { ThreadStructure } from "@t3tools/client-runtime/state/models";
import type { RunId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { BotRunFailure } from "@t3tools/contracts/bot";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import { botRunFailureText } from "@t3tools/shared/botNotificationsCopy";
import { modelSelectionsEqual } from "@t3tools/shared/model";
import { useGT, useMessages } from "gt-react-native";
import { useCallback, useState } from "react";
import { Keyboard, View } from "react-native";
import Animated from "react-native-reanimated";

import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import * as Dialog from "../../components/ui/Dialog";
import { useDeadlinePassed, useNowAfter } from "../../lib/clock";
import { scopedThreadKey } from "../../lib/scopedEntities";
import { environmentBotKey, useBot } from "../../state/bots";
import { useEnvironmentServerConfig, useQuietThreadShell } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { threadEnvironment } from "../../state/threads";
import { useAtomCommand } from "../../state/use-atom-command";
import { useComposerDraftSettings } from "../../state/use-composer-drafts";
import { useThreadStructureValue } from "../../state/use-thread-detail";
import { pushSettingsPage } from "../settings/settings-navigation";
import type { BotRetryMessage } from "../threads/pending-thread-feed";
import type { ExistingThreadSettingsRouteParams } from "../threads/ThreadSettingsSheet";
import { isChatGptLimit, UsageLimitRecoveryCard } from "../threads/UsageLimitRecoveryCard";
import { BOT_PILL_ENTERING, type BotChatOptions, LEFT_CENTER_ORIGIN } from "./botChat";
import { BOT_RUN_TRIGGER_LABELS } from "./botCopy";
import { alertBotFailure } from "./botFailureAlert";
import { BotPetAvatar } from "./BotPetAvatar";
import { useEnvironmentLabel } from "./botPresence";
import { useBotTimeLabel } from "./botTime";
import { useBotPet } from "./petSprites";

interface FailedRun {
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
function TryAtReset(props: {
  readonly chat: BotChatOptions;
  readonly threadId: ThreadId;
  readonly resetsAt: string;
  readonly time: string;
}) {
  const { time, resetsAt, threadId } = props;
  const { environmentId } = props.chat;
  const gt = useGT();
  const m = useMessages();
  const thread = useQuietThreadShell({ environmentId, threadId });
  const updateMetadata = useAtomCommand(threadEnvironment.updateMetadata, "bot limit wait");
  const [pending, setPending] = useState(false);
  const runId = thread?.latestRun?.runId;
  if (thread === null || runId === undefined || thread.settledOverride === "settled") return null;
  const recovery = thread.limitRecovery;
  const scheduled =
    recovery?.runId === runId && recovery.resetAt === resetsAt && recovery.autoResume === true;
  const toggle = async () => {
    setPending(true);
    const result = await updateMetadata({
      environmentId,
      input: {
        threadId,
        limitRecovery: { runId, resetAt: resetsAt, autoResume: !scheduled },
      },
    });
    setPending(false);
    alertBotFailure(gt`Could not change limit recovery.`, result, m);
  };
  return (
    <Button
      label={scheduled ? gt`Will try at ${{ time }}` : gt`Try at ${{ time }}`}
      icon={scheduled ? "checkmark" : "clock"}
      loading={pending}
      onPress={() => void toggle()}
    />
  );
}

/** Why a run ended without an answer, and what gets the user one. */
function FailedRow(props: {
  readonly chat: BotChatOptions;
  readonly threadId: ThreadId;
  readonly failed: FailedRun;
}) {
  const { chat, failed, threadId } = props;
  const { environmentId } = chat;
  const { failure } = failed;
  const gt = useGT();
  const m = useMessages();
  const navigation = useNavigation();
  const timeLabel = useBotTimeLabel();
  const ref = { environmentId, threadId };
  const pet = useBotPet(environmentId, chat.petId);
  const machine = useEnvironmentLabel(environmentId);
  const thread = useQuietThreadShell(ref);
  const readModel = useCallback(
    (structure: ThreadStructure | null) =>
      structure?.runs.find((run) => run.id === failed.runId)?.modelSelection ?? null,
    [failed.runId],
  );
  const failedModel = useThreadStructureValue(ref, readModel);
  const instanceId = failedModel?.instanceId ?? failed.model?.instanceId;
  const provider = useEnvironmentServerConfig(environmentId)?.providers.find(
    (candidate) => candidate.instanceId === instanceId,
  );
  const [retrying, setRetrying] = useState(false);
  const isLatest = thread?.latestRun?.runId === failed.runId;
  const limited = failure?.reason === "usage_limit";
  const resetsAt = limited ? (failure.resetsAt ?? null) : null;
  const resetsAtMs = resetsAt === null ? null : Date.parse(resetsAt);
  const resetPassed = useDeadlinePassed(resetsAtMs);
  const nowMs = useNowAfter(resetsAtMs);
  const waiting = resetsAt !== null && !resetPassed;
  const time = waiting ? timeLabel(resetsAt) : undefined;
  const otherModel =
    failedModel !== null &&
    failed.model !== null &&
    !modelSelectionsEqual(failed.model, failedModel);
  // The same model fails the same way until its limit resets.
  const again = waiting && !otherModel ? null : failed.again;
  const title =
    failure === null
      ? gt`Something broke`
      : botRunFailureText(
          failure,
          { time, provider: provider?.displayName, machine: machine ?? undefined },
          m,
        );
  // OpenAI asks for its own notice where a ChatGPT plan's limit shows.
  const chatGptNotice = isLatest && isChatGptLimit(thread.runtime?.lastErrorCode);
  const buttons = [
    limited && failed.onPickModel !== null ? (
      <Button key="model" label={gt`Use another model`} onPress={failed.onPickModel} />
    ) : null,
    waiting && isLatest && !otherModel && !chatGptNotice && time !== undefined ? (
      <TryAtReset
        key="later"
        chat={chat}
        threadId={threadId}
        resetsAt={threadLimitNoticeResetAt(thread, nowMs) ?? resetsAt}
        time={time}
      />
    ) : null,
    failure?.reason === "sign_in" ? (
      <Button
        key="sign-in"
        label={gt`Sign in`}
        onPress={() => {
          Keyboard.dismiss();
          pushSettingsPage(navigation, "SettingsProviderAccounts");
        }}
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
        label={gt`Details`}
        tone="text"
        onPress={() => Dialog.alert(title, failure.message)}
      />
    ) : null,
  ].filter((button) => button !== null);
  return (
    <Animated.View
      entering={BOT_PILL_ENTERING}
      style={LEFT_CENTER_ORIGIN}
      className="mb-4 items-start gap-2"
    >
      {chatGptNotice ? (
        <View className="-mx-3 self-stretch">
          <UsageLimitRecoveryCard thread={thread} environmentId={environmentId} />
        </View>
      ) : (
        <View className="min-h-11 max-w-full flex-row items-center gap-2 rounded-[22px] border border-border py-1.5 ps-1.5 pe-4">
          <BotPetAvatar pet={pet} state="oops" size={26} motion="still" />
          <View className="min-w-0 shrink">
            {failed.about === null ? null : (
              <Text className="text-xs text-foreground-muted" numberOfLines={2}>
                {failed.about}
              </Text>
            )}
            <Text className="text-sm text-foreground">{title}</Text>
          </View>
        </View>
      )}
      {buttons.length === 0 ? null : (
        <View className="flex-row flex-wrap items-center gap-2">{buttons}</View>
      )}
    </Animated.View>
  );
}

/** The user's last message got no answer. */
export function BotReplyFailedRow(props: {
  readonly chat: BotChatOptions;
  readonly threadId: ThreadId;
  readonly runId: RunId;
  readonly retry: BotRetryMessage | null;
}) {
  const { chat, retry, runId, threadId } = props;
  const { environmentId, onSend } = chat;
  const gt = useGT();
  const navigation = useNavigation();
  const thread = useQuietThreadShell({ environmentId, threadId });
  const draftKey = scopedThreadKey(environmentId, threadId);
  const picked = useComposerDraftSettings(draftKey).modelSelection;
  return (
    <FailedRow
      chat={chat}
      threadId={threadId}
      failed={{
        runId,
        failure: thread?.latestRun?.runId === runId ? botReplyFailure(thread.runtime) : null,
        about: null,
        again:
          onSend === undefined || retry === null
            ? null
            : { label: gt`Try again`, run: () => onSend(retry) },
        model: picked ?? thread?.modelSelection ?? null,
        onPickModel:
          onSend === undefined
            ? null
            : () => {
                Keyboard.dismiss();
                navigation.dispatch(
                  StackActions.push("ThreadSettingsSheet", {
                    environmentId,
                    threadId,
                    draftKey,
                  } satisfies ExistingThreadSettingsRouteParams),
                );
              },
      }}
    />
  );
}

/** A run the bot took on its own failed. */
export function BotOwnRunFailedRow(props: {
  readonly chat: BotChatOptions;
  readonly threadId: ThreadId;
  readonly extra: Extract<BotChatExtra, { readonly kind: "run-failed" }>;
}) {
  const { chat } = props;
  const { failure, runId, trigger, canRetry } = props.extra;
  const { environmentId, botId } = chat;
  const gt = useGT();
  const m = useMessages();
  const navigation = useNavigation();
  const bot = useBot(environmentBotKey(environmentId, botId))?.bot;
  const canUpdate = useAtomValue(serverEnvironment.updateBot.permissionAtom(environmentId));
  const retryRun = useAtomCommand(serverEnvironment.retryBotRun, "bot retry run");
  return (
    <FailedRow
      chat={chat}
      threadId={props.threadId}
      failed={{
        runId,
        failure,
        // A missed routine's title is in the sentence itself.
        about:
          failure?.reason === "missed"
            ? null
            : (failure?.about ?? (trigger == null ? null : m(BOT_RUN_TRIGGER_LABELS[trigger]))),
        again: canRetry
          ? {
              label: gt`Run again`,
              run: () =>
                retryRun({ environmentId, input: { botId, runId } }).then((result) =>
                  alertBotFailure(gt`Could not run it again`, result, m),
                ),
            }
          : null,
        model: bot?.routineModelSelection ?? bot?.modelSelection ?? null,
        onPickModel: canUpdate
          ? () => {
              Keyboard.dismiss();
              navigation.navigate("BotModel", { environmentId, botId });
            }
          : null,
      }}
    />
  );
}
