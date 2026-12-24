import { useAtomValue } from "@effect/atom-react";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import {
  isAtomCommandInterrupted,
  runAtomCommand,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import {
  presentProviderGoal,
  providerGoalControls,
} from "@t3tools/client-runtime/state/thread-execution";
import { AuthOrchestrationOperateScope } from "@t3tools/contracts/auth";
import { MessageId } from "@t3tools/contracts/baseSchemas";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { DEFAULT_PROVIDER_INTERACTION_MODE } from "@t3tools/contracts/providerPolicy";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import { useState } from "react";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { m as mNow, useFormattingLocale, useMessages } from "../../i18n/messages.ts";
import { copyText, randomUUID } from "../../platform/native.ts";
import type { DetailRoutes } from "../../routes.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment, useEnvironmentScope } from "../../state/server.ts";
import { useThreadRunControls } from "../../state/threadRun.ts";
import { environmentThreadShells, threadEnvironment } from "../../state/threads.ts";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { showAlert } from "../../ui/uikit.ts";

const goalCommandPendingAtom = Atom.family((_key: string) => Atom.make(false).pipe(Atom.keepAlive));
const goalKey = (ref: ScopedThreadRef) => `${ref.environmentId}:${ref.threadId}`;

/** The thread's provider goal as apps/mobile presents it, with the controls its provider takes. */
function useThreadGoal(threadRef: ScopedThreadRef) {
  const m = useMessages();
  const locale = useFormattingLocale();
  const shell = useAtomValue(environmentThreadShells.threadShellAtom(threadRef));
  const providers = useAtomValue(serverEnvironment.providersValueAtom(threadRef.environmentId));
  const { busy } = useThreadRunControls(threadRef);
  const canOperate = useEnvironmentScope(threadRef.environmentId, AuthOrchestrationOperateScope);
  const pending = useAtomValue(goalCommandPendingAtom(goalKey(threadRef)));
  const goal = shell?.goal ?? null;
  if (shell === null || goal === null) return null;
  const controls = providerGoalControls({
    goal,
    driver: providers?.find((provider) => provider.instanceId === shell.modelSelection.instanceId)
      ?.driver,
    busy,
  });
  return {
    presentation: presentProviderGoal(goal, busy, m, locale),
    canClear: controls.canClear,
    canResume: controls.canResume,
    actionsDisabled: !canOperate || pending,
  };
}

/**
 * apps/mobile's onSendCommand: sends `/goal resume` or `/goal clear` with the thread's own model
 * and modes, leaving the composer's draft and picks alone.
 */
async function runGoalCommand(threadRef: ScopedThreadRef, command: string) {
  const key = goalCommandPendingAtom(goalKey(threadRef));
  const shell = appAtomRegistry.get(environmentThreadShells.threadShellAtom(threadRef));
  if (shell === null || appAtomRegistry.get(key)) return;
  appAtomRegistry.set(key, true);
  const result = await runAtomCommand(
    appAtomRegistry,
    threadEnvironment.startTurn,
    {
      environmentId: threadRef.environmentId,
      input: {
        threadId: threadRef.threadId,
        message: {
          messageId: MessageId.make(randomUUID()),
          role: "user",
          text: command,
          attachments: [],
        },
        modelSelection: shell.modelSelection,
        runtimeMode: shell.runtimeMode,
        interactionMode: DEFAULT_PROVIDER_INTERACTION_MODE,
        dispatchMode: "start",
      },
    },
    { reportFailure: false },
  );
  appAtomRegistry.set(key, false);
  if (result._tag === "Failure" && !isAtomCommandInterrupted(result)) {
    const error = squashAtomCommandFailure(result);
    void showAlert(
      mNow(msg("Could not update goal")),
      errorDisplayMessage(error, mNow) ?? mNow(msg("Try again.")),
    );
  }
}

function GoalActionButton(props: {
  readonly label: string;
  readonly disabled: boolean;
  readonly onPress: () => void;
}) {
  const theme = useTheme();
  return (
    <Pressable
      onPress={() => {
        if (!props.disabled) props.onPress();
      }}
      layout={{ height: 40, justifyContent: "center", paddingLeft: 14, paddingRight: 14 }}
      style={{
        background: theme.secondaryButton,
        cornerRadius: 20,
        opacity: props.disabled ? 0.4 : 1,
      }}
    >
      <Text fontSize={13} fontWeight="medium" color={theme.secondaryButtonForeground}>
        {props.label}
      </Text>
    </Pressable>
  );
}

/**
 * apps/mobile's goal status above the composer: what the goal is and how far it got, opening
 * the goal sheet, with Resume and Clear where the provider takes them.
 */
export function ThreadGoalLine(props: { readonly threadRef: ScopedThreadRef }) {
  const theme = useTheme();
  const m = useMessages();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const goal = useThreadGoal(props.threadRef);
  if (goal === null) return null;
  const { presentation } = goal;
  const objective = presentation.objective.replace(/\s+/gu, " ").trim();
  const details = [presentation.usage, objective.length > 0 ? objective : null]
    .filter((part) => part !== null)
    .join(" · ");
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
      <Pressable
        onPress={() => navigation.push("ThreadGoal", props.threadRef)}
        layout={{
          flex: 1,
          flexDirection: "row",
          alignItems: "center",
          gap: 8,
          minHeight: MIN_TOUCH_TARGET,
        }}
      >
        <Icon name="target" size={13} color={theme.foreground} />
        <Text
          fontSize={13}
          fontWeight="medium"
          color={theme.foreground}
          numberOfLines={1}
          layout={{ flexShrink: 0 }}
        >
          {presentation.title}
        </Text>
        {details.length === 0 ? null : (
          <Text fontSize={13} color={theme.muted} numberOfLines={1} layout={{ flex: 1 }}>
            {`· ${details}`}
          </Text>
        )}
      </Pressable>
      {goal.canResume ? (
        <GoalActionButton
          label={m(msg("Resume"))}
          disabled={goal.actionsDisabled}
          onPress={() => void runGoalCommand(props.threadRef, "/goal resume")}
        />
      ) : null}
      {goal.canClear ? (
        <GoalActionButton
          label={m(msg("Clear"))}
          disabled={goal.actionsDisabled}
          onPress={() => void runGoalCommand(props.threadRef, "/goal clear")}
        />
      ) : null}
    </View>
  );
}

/** apps/mobile's ThreadGoalSheet: the goal's objective and usage, with copy, resume and clear. */
export function ThreadGoalScreen() {
  const theme = useTheme();
  const m = useMessages();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const params = useRoute().params as DetailRoutes["ThreadGoal"];
  const [threadRef] = useState<ScopedThreadRef>(() => ({
    environmentId: params.environmentId,
    threadId: params.threadId,
  }));
  const goal = useThreadGoal(threadRef);
  if (goal === null) {
    return <View layout={{ flex: 1 }} style={{ background: theme.screen }} />;
  }
  const { presentation } = goal;
  const act = (command: string) => {
    navigation.goBack();
    void runGoalCommand(threadRef, command);
  };
  return (
    <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
      <NavigationBar title={{ text: presentation.title }} />
      <ScrollPage paddingHorizontal={20} paddingBottom={24} gap={20}>
        <GroupedSection title={m(msg("Goal objective"))}>
          <Text
            fontSize={16}
            color={theme.foreground}
            numberOfLines={0}
            layout={{ paddingLeft: 16, paddingRight: 16, paddingTop: 12, paddingBottom: 12 }}
          >
            {presentation.objective}
          </Text>
        </GroupedSection>
        {presentation.usage === null ? null : (
          <GroupedSection title={m(msg("Usage"))}>
            <GroupedRow icon="chart.bar.xaxis" iconColor={theme.muted} title={presentation.usage} />
          </GroupedSection>
        )}
        <GroupedSection>
          <GroupedRow
            icon="doc.on.doc"
            title={m(msg("Copy goal"))}
            onPress={() => copyText(presentation.objective)}
          />
          {goal.canResume ? (
            <GroupedRow
              icon="play"
              title={m(msg("Resume goal"))}
              disabled={goal.actionsDisabled}
              onPress={() => act("/goal resume")}
            />
          ) : null}
          {goal.canClear ? (
            <GroupedRow
              icon="trash"
              title={m(msg("Clear goal"))}
              tint={theme.danger}
              disabled={goal.actionsDisabled}
              onPress={() => act("/goal clear")}
            />
          ) : null}
        </GroupedSection>
      </ScrollPage>
    </View>
  );
}
