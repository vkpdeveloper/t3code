import { useAtomValue } from "@effect/atom-react";
import { isAtomCommandInterrupted, runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { RunId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { msg, part, plural } from "gt-i18n";
import { useState } from "react";
import { Text, View } from "nitro-ui-renderer";

import { m as mNow, useMessages } from "../../i18n/messages.ts";
import { orchestrationEnvironment } from "../../state/orchestration.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { environmentThreadDetails, environmentThreadShells } from "../../state/threads.ts";
import { ActivityIndicator } from "../../ui/ActivityIndicator.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { confirm, showAlert } from "../../ui/uikit.ts";

/** apps/mobile's runStop: a Stop the provider has not finished, or null. */
export function useThreadRunStop(threadRef: ScopedThreadRef) {
  const stop = useAtomValue(environmentThreadDetails.runStopAtom(threadRef));
  const backgroundPending = useAtomValue(
    environmentThreadShells.threadShellAtom(threadRef),
    (shell) => (shell?.pendingBackgroundTasks.length ?? 0) > 0,
  );
  // A background Stop matters only while that work is still pending.
  return stop?.background && !backgroundPending ? null : stop;
}

async function forceStop(threadRef: ScopedThreadRef, runId: RunId) {
  const result = await runAtomCommand(
    appAtomRegistry,
    orchestrationEnvironment.forceStopThread,
    { environmentId: threadRef.environmentId, input: { threadId: threadRef.threadId, runId } },
    { reportFailure: false },
  );
  if (result._tag === "Failure") {
    if (!isAtomCommandInterrupted(result)) {
      void showAlert(mNow(msg("Could not force stop the agent")), "");
    }
    return;
  }
  const others = result.value.sharedWithThreadIds.length;
  if (result.value.outcome === "releasing") {
    void showAlert(mNow(msg("Turn stopped; the agent is still shutting down")), "");
  }
  if (result.value.outcome === "shared") {
    void showAlert(
      mNow(msg("Turn stopped; the agent process kept running")),
      mNow(
        msg`${plural(
          { count: others },
          {
            "=0": "It is shared with other working threads. Stop those to free it.",
            one: part`It is shared with ${{ count: others }} working thread. Stop that thread to free it.`,
            other: part`It is shared with ${{ count: others }} working threads. Stop those to free it.`,
          },
        )}`,
      ),
    );
  }
}

/**
 * apps/mobile's stop status above the composer: Stopping while the provider winds the run (or its
 * background work) down, then Not responding with Force stop when it ignored the Stop.
 */
export function ThreadRunStopLine(props: { readonly threadRef: ScopedThreadRef }) {
  const theme = useTheme();
  const m = useMessages();
  const { environmentId } = props.threadRef;
  const runStop = useThreadRunStop(props.threadRef);
  const permitted = useAtomValue(
    orchestrationEnvironment.forceStopThread.permissionAtom(environmentId),
  );
  const supported = useAtomValue(
    serverEnvironment.configValueAtom(environmentId),
    (config) => config?.environment.capabilities.threadForceStop === true,
  );
  // The run whose force stop is in flight, so a newer run's line does not read as busy.
  const [forceStoppingRunId, setForceStoppingRunId] = useState<RunId | null>(null);
  if (runStop === null) return null;
  const unresponsive = runStop.state === "unresponsive";
  const forceStopping = forceStoppingRunId === runStop.runId;
  const offerForceStop = unresponsive && permitted && supported;

  const onForceStop = async () => {
    if (forceStopping) return;
    // The run that ignored Stop, so a confirmation left open cannot hit a newer run.
    const runId = runStop.runId;
    const confirmed = await confirm({
      title: mNow(msg("Force stop the agent?")),
      message: mNow(
        msg(
          "It has not answered Stop. Force stop ends the turn and kills the agent's processes, unless other working threads share them.",
        ),
      ),
      confirmText: mNow(msg("Force stop")),
      destructive: true,
    });
    if (!confirmed) return;
    setForceStoppingRunId(runId);
    await forceStop(props.threadRef, runId);
    setForceStoppingRunId((current) => (current === runId ? null : current));
  };

  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 8,
        minHeight: MIN_TOUCH_TARGET,
        paddingLeft: 14,
        paddingRight: 4,
        borderWidth: 1,
      }}
      style={{
        background: theme.glassFallback,
        cornerRadius: MIN_TOUCH_TARGET / 2,
        borderColor: theme.border,
      }}
    >
      {unresponsive ? (
        <Icon name="exclamationmark.triangle" size={13} color={theme.warningForeground} />
      ) : (
        <ActivityIndicator layout={{ width: 16, height: 16 }} />
      )}
      <Text
        fontSize={13}
        fontWeight="medium"
        color={theme.foreground}
        numberOfLines={1}
        layout={{ flex: 1 }}
      >
        {unresponsive ? m(msg("Not responding to Stop")) : m(msg("Stopping…"))}
      </Text>
      {offerForceStop ? (
        <Pressable
          onPress={() => void onForceStop()}
          layout={{ height: 40, justifyContent: "center", paddingLeft: 14, paddingRight: 14 }}
          style={{
            background: theme.secondaryButton,
            cornerRadius: 20,
            opacity: forceStopping ? 0.4 : 1,
          }}
        >
          <Text fontSize={13} fontWeight="medium" color={theme.secondaryButtonForeground}>
            {forceStopping ? m(msg("Force stopping...")) : m(msg("Force stop"))}
          </Text>
        </Pressable>
      ) : null}
    </View>
  );
}
