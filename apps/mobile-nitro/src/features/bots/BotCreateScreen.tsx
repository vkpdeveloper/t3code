import { MACHINE_SYMBOLS } from "@t3tools/client-runtime/machine-symbols";
import { useAtomValue } from "@effect/atom-react";
import { nextBotReadyName } from "@t3tools/client-runtime/bots";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import { scheduledTaskDefaultModel } from "@t3tools/client-runtime/scheduled-task-model";
import {
  type AtomCommandResult,
  runAtomCommand,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import { AuthSettingsWriteScope } from "@t3tools/contracts/auth";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  type BotVoice,
} from "@t3tools/contracts/bot";
import type { BotPetId } from "@t3tools/contracts/botPets";
import { resolveEnvironmentMachineKind } from "@t3tools/contracts/server";
import { msg } from "gt-i18n";
import { useLayoutEffect, useRef, useState } from "react";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, type TextInputRef, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { useIsSplitExpanded } from "../../navigation/splitView.ts";
import { openAppLink } from "../../navigation/rootNavigation.ts";
import type { DetailRoutes } from "../../routes.ts";
import { environmentBots } from "../../state/bots.ts";
import { environmentPresentations } from "../../state/environments.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment, useEnvironmentScope } from "../../state/server.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { TextInput } from "../../ui/TextInput.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { alert, showAlert } from "../../ui/uikit.ts";
import { BotCreateStepPage } from "./BotCreateStepPage.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { useBotFormBack } from "./botFormBack.ts";
import { BotFormChip, CHIP_ROW_LAYOUT } from "./BotFormChip.tsx";
import {
  BotMachineRow,
  BotModelRow,
  BotPetGrid,
  BotTextField,
  limitTextEdit,
  useBotModelDraft,
  useBotModelLabel,
  useBotPetIds,
} from "./BotFormFields.tsx";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { type BotEnvironment, useBotEnvironments } from "./botPresence.ts";
import { BotVoiceField } from "./BotVoiceField.tsx";
import { useBotPet, usePickStartedPet } from "./petSprites.ts";

const STEPS = ["job", "who"] as const;
type Step = (typeof STEPS)[number];

// Tapping one fills "What it does", after anything the user wrote there; they edit it from there.
const INSTRUCTION_EXAMPLES = [
  {
    label: msg("Watch my pull requests"),
    text: msg(
      "Keep an eye on my open pull requests. Tell me when one needs a review or a fix, in a line or two.",
    ),
  },
  {
    label: msg("Morning summary"),
    text: msg("Each morning, sum up what changed in my projects yesterday in a few bullet points."),
  },
  {
    label: msg("Fix failing tests"),
    text: msg("When tests fail, find out why and suggest a fix. Ask before changing any code."),
  },
];

/** Making a bot: what it does first, then who it is. */
export function BotCreateScreen() {
  const m = useMessages();
  const theme = useTheme();
  const navigation = useNavigation();
  const route = useRoute();
  const splitExpanded = useIsSplitExpanded();
  const environments = useBotEnvironments();
  const [step, setStep] = useState<Step>("job");
  const [environmentId, setEnvironmentId] = useState<EnvironmentId | null>(null);
  const environment =
    environments.find((candidate) => candidate.environmentId === environmentId) ?? environments[0];
  const previous = STEPS[STEPS.indexOf(step) - 1] ?? null;
  useBotFormBack(previous !== null, ({ wentBack }) => {
    if (previous === null || !wentBack) return false;
    setStep(previous);
    return true;
  });
  // Beside the sidebar, route 0, the first page has no back button of its own to step back with.
  const firstInPane = splitExpanded && navigation.getState()?.routes[1]?.key === route.key;
  return (
    <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
      <NavigationBar
        title={{ text: m(msg("New bot")) }}
        {...(previous === null || !firstInPane
          ? {}
          : {
              actions: {
                items: [{ id: "back", title: m(msg("Back")), systemImage: "chevron.left" }],
                onSelect: () => setStep(previous),
              },
            })}
      />
      {environment === undefined ? (
        <NoBotMachine />
      ) : (
        <BotCreateFlow
          step={step}
          onStep={setStep}
          environments={environments}
          environment={environment}
          onEnvironmentChange={setEnvironmentId}
        />
      )}
    </View>
  );
}

/** Why no machine can take a bot, with the button that changes it. */
function NoBotMachine() {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const presentations = useAtomValue(environmentPresentations.presentationsAtom);
  const machines = [...presentations].map(([environmentId, presentation]) => ({
    environmentId,
    label: presentation.serverConfig?.environment.label ?? presentation.entry.target.label,
    phase: presentation.connection.phase,
  }));
  const connected = machines.filter((machine) => machine.phase === "connected");
  const away = machines.filter(
    (machine) => machine.phase === "offline" || machine.phase === "error",
  );
  return (
    <View
      layout={{
        flex: 1,
        alignItems: "center",
        justifyContent: "center",
        gap: 12,
        paddingLeft: 32,
        paddingRight: 32,
      }}
    >
      <Icon name="desktopcomputer" size={32} color={theme.tertiary} />
      <Text
        fontSize={size("headline")}
        fontWeight="semibold"
        color={theme.foreground}
        numberOfLines={0}
        textAlign="center"
      >
        {m(msg("No machine is ready for bots"))}
      </Text>
      {away.map((machine) => (
        <Text
          key={machine.environmentId}
          fontSize={size("footnote")}
          color={theme.muted}
          numberOfLines={0}
          textAlign="center"
        >
          {m(msg`${{ machine: machine.label }} is offline`)}
        </Text>
      ))}
      {connected.map((machine) => (
        <TurnOnBots
          key={machine.environmentId}
          environmentId={machine.environmentId}
          machine={connected.length > 1 ? machine.label : null}
        />
      ))}
      {connected.length > 0 ? null : (
        <Button
          label={m(msg("Connect a machine"))}
          tone="primary"
          onPress={() => openAppLink({ kind: "settings", screen: { name: "AddEnvironment" } })}
        />
      )}
    </View>
  );
}

function TurnOnBots(props: {
  readonly environmentId: EnvironmentId;
  /** Named when more than one machine offers this. */
  readonly machine: string | null;
}) {
  const m = useMessages();
  const { environmentId, machine } = props;
  const [saving, setSaving] = useState(false);
  const writable = useEnvironmentScope(environmentId, AuthSettingsWriteScope);
  const turnOn = async () => {
    setSaving(true);
    const result = await runAtomCommand(
      appAtomRegistry,
      serverEnvironment.updateSettings,
      { environmentId, input: { patch: { botsEnabled: true } } },
      { reportFailure: false },
    );
    setSaving(false);
    alertBotFailure(m(msg("Could not save settings")), result, m);
  };
  return (
    <Button
      label={machine === null ? m(msg("Turn on Bots")) : m(msg`Turn on Bots on ${{ machine }}`)}
      tone="primary"
      disabled={!writable}
      loading={saving}
      onPress={() => void turnOn()}
    />
  );
}

function BotCreateFlow(props: {
  readonly step: Step;
  readonly onStep: (step: Step) => void;
  readonly environments: ReadonlyArray<BotEnvironment>;
  readonly environment: BotEnvironment;
  readonly onEnvironmentChange: (environmentId: EnvironmentId) => void;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const { environmentId, label: machine } = props.environment;
  const config = useAtomValue(serverEnvironment.configValueAtom(environmentId));
  const petIds = useBotPetIds(environmentId);
  const bots = useAtomValue(environmentBots.environmentBotsAtom);
  const [pet, setPet] = useState<BotPetId | null>(null);
  usePickStartedPet(environmentId, setPet);
  /** Null until the user types one: the name is a ready one that fits the pet. */
  const [typedName, setTypedName] = useState<string | null>(null);
  /** A ready name the user went on to; it holds for the pet it was for. */
  const [shuffled, setShuffled] = useState<{
    readonly pet: BotPetId;
    readonly name: string;
  } | null>(null);
  const nameInput = useRef<TextInputRef>(null);
  const [instructions, setInstructions] = useState("");
  const instructionsInput = useRef<TextInputRef>(null);
  const [antiJobs, setAntiJobs] = useState("");
  const [moreOpen, setMoreOpen] = useState(false);
  const [placeOpen, setPlaceOpen] = useState(false);
  const [voice, setVoice] = useState<BotVoice | null>(null);
  const [saving, setSaving] = useState(false);
  const {
    value: model,
    set: setModel,
    reset: resetModel,
  } = useBotModelDraft(scheduledTaskDefaultModel(config, null));
  const modelLabel = useBotModelLabel(environmentId, null, model).label;
  const canCreate = useAtomValue(serverEnvironment.createBot.permissionAtom(environmentId));
  // A pet made from a photo lives on one machine; another machine falls back to the first pet.
  const chosenPet = pet !== null && petIds.includes(pet) ? pet : (petIds[0] ?? null);
  const taken = bots
    .filter((entry) => entry.environmentId === environmentId)
    .map((entry) => entry.bot.name);
  const readyName =
    chosenPet === null
      ? ""
      : shuffled?.pet === chosenPet
        ? shuffled.name
        : nextBotReadyName(chosenPet, taken);
  const name = typedName ?? readyName;
  const trimmedName = name.trim();
  // The native input owns its text, so a name the user did not type is written into it.
  useLayoutEffect(() => {
    if (typedName === null) nameInput.current?.setText(name);
  }, [name, typedName]);

  // The screen stays as it was, so the user can fix what the server refused and try again.
  const offerRetry = async (
    title: string,
    failure: Extract<AtomCommandResult<unknown, unknown>, { readonly _tag: "Failure" }>,
    retry: () => Promise<void>,
  ) => {
    const chosen = await showAlert(title, "", [
      { title: m(msg("Cancel")), style: "cancel" },
      { title: m(msg("Details")) },
      { title: m(msg("Try again")) },
    ]);
    if (chosen === 1) {
      alert(title, errorDisplayMessage(squashAtomCommandFailure(failure), m) ?? "");
    } else if (chosen === 2) {
      await retry();
    }
  };
  // The chat takes this screen's place, so Back from it returns to where the bot was started.
  const finish = (threadId: ThreadId, title: string) =>
    navigation.replace("Thread", { environmentId, threadId, title, subtitle: "" });
  const create = async () => {
    if (chosenPet === null || model === null || trimmedName === "" || saving) return;
    setSaving(true);
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.createBot, {
      environmentId,
      input: {
        name: trimmedName,
        pet: chosenPet,
        instructions: instructions.trim(),
        antiJobs: antiJobs.trim(),
        modelSelection: model,
        ...(voice === null ? {} : { voice }),
      },
    });
    setSaving(false);
    if (result._tag !== "Success") {
      await offerRetry(m(msg`Could not create ${{ name: trimmedName }}.`), result, create);
      return;
    }
    const { bot } = result.value;
    finish(bot.threadId, bot.name);
  };
  const createByChatting = async () => {
    if (model === null || saving) return;
    setSaving(true);
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.startBotMaker, {
      environmentId,
      input: { modelSelection: model },
    });
    setSaving(false);
    if (result._tag === "Success") finish(result.value.threadId, m(msg("New bot")));
    else await offerRetry(m(msg("Could not start the chat.")), result, createByChatting);
  };
  const stepProps = { index: STEPS.indexOf(props.step), count: STEPS.length };
  const signIn =
    model !== null ? null : (
      <View key="sign-in" layout={{ gap: 8 }}>
        <Text fontSize={size("footnote")} color={theme.muted} numberOfLines={0}>
          {m(msg`Sign in to Claude, Codex or another agent on ${{ machine }} first.`)}
        </Text>
        <Button
          label={m(msg("Sign in"))}
          fullWidth
          onPress={() => openAppLink({ kind: "settings", screen: { name: "Providers" } })}
        />
      </View>
    );

  if (props.step === "job") {
    return (
      <BotCreateStepPage
        key="job"
        {...stepProps}
        title={m(msg("What should it do?"))}
        footer={
          <>
            <Button
              label={m(msg("Next"))}
              tone="primary"
              fullWidth
              onPress={() => props.onStep("who")}
            />
            <Button
              label={m(msg("Make it by chatting"))}
              icon="text.bubble"
              fullWidth
              disabled={!canCreate || model === null}
              loading={saving}
              onPress={() => void createByChatting()}
            />
          </>
        }
      >
        {signIn}
        <View key="job" layout={{ gap: 4 }}>
          <GroupedSection>
            <BotTextField
              label={m(msg("What it does"))}
              value={instructions}
              onChange={setInstructions}
              maxLength={BOT_INSTRUCTIONS_MAX_LENGTH}
              placeholder={m(msg("Its one job"))}
              multiline
              inputRef={instructionsInput}
            />
          </GroupedSection>
          <View layout={CHIP_ROW_LAYOUT}>
            {INSTRUCTION_EXAMPLES.map((example) => (
              <BotFormChip
                key={example.label}
                label={m(example.label)}
                icon="plus"
                onPress={() => {
                  const text = m(example.text);
                  const written = instructions.trim();
                  if (written.includes(text)) return;
                  const replaces =
                    written === "" || INSTRUCTION_EXAMPLES.some(({ text: t }) => m(t) === written);
                  const next = replaces ? text : `${written}\n${text}`;
                  if (next.length > BOT_INSTRUCTIONS_MAX_LENGTH) return;
                  instructionsInput.current?.setText(next);
                  setInstructions(next);
                }}
              />
            ))}
          </View>
        </View>
      </BotCreateStepPage>
    );
  }

  return (
    <BotCreateStepPage
      key="who"
      {...stepProps}
      title={m(msg("Who is it?"))}
      footer={
        <>
          <Text
            fontSize={size("footnote")}
            color={theme.muted}
            numberOfLines={0}
            textAlign="center"
          >
            {m(msg`It can read and change files on ${{ machine }}.`)}
          </Text>
          <Button
            label={m(msg("Create bot"))}
            tone="primary"
            fullWidth
            disabled={!canCreate || model === null || trimmedName === ""}
            loading={saving}
            onPress={() => void create()}
          />
        </>
      }
    >
      <GroupedSection key="name">
        <View
          layout={{
            flexDirection: "row",
            alignItems: "center",
            gap: 12,
            paddingLeft: rem(1),
            paddingRight: rem(0.5),
            paddingTop: rem(0.75),
            paddingBottom: rem(0.75),
          }}
        >
          {chosenPet === null ? null : (
            <SmallPet environmentId={environmentId} petId={chosenPet} size={56} />
          )}
          <View layout={{ flex: 1, minWidth: 0 }}>
            <Text fontSize={size("footnote")} color={theme.muted}>
              {m(msg("Name"))}
            </Text>
            <TextInput
              ref={nameInput}
              defaultValue={name}
              onTextChanged={(change) => setTypedName(change.text)}
              onBeforeTextChange={(edit) => limitTextEdit(edit, BOT_NAME_MAX_LENGTH, false)}
              layout={{ height: MIN_TOUCH_TARGET }}
              // A background of its own replaces Android's underline.
              style={{ background: theme.screenClear }}
            />
          </View>
          <Pressable
            accessibilityTitle={m(msg("Another name"))}
            onPress={() => {
              if (chosenPet === null) return;
              setTypedName(null);
              setShuffled({ pet: chosenPet, name: nextBotReadyName(chosenPet, taken, readyName) });
            }}
            layout={{
              width: MIN_TOUCH_TARGET,
              height: MIN_TOUCH_TARGET,
              alignItems: "center",
              justifyContent: "center",
            }}
          >
            <Icon name="arrow.triangle.2.circlepath" size={20} color={theme.icon} />
          </Pressable>
        </View>
      </GroupedSection>
      <GroupedSection key="pet">
        <BotPetGrid
          environmentId={environmentId}
          value={chosenPet ?? ""}
          onChange={setPet}
          onAdd={() => navigation.push("BotAddPet", { environmentId })}
        />
      </GroupedSection>
      {signIn}
      <GroupedSection key="place">
        {placeOpen || modelLabel === null ? (
          <>
            <BotMachineRow
              value={props.environment}
              choices={{
                environments: props.environments,
                onChange: (next) => {
                  if (next === environmentId) return;
                  // Models and their options belong to one machine's providers.
                  resetModel();
                  props.onEnvironmentChange(next);
                },
              }}
            />
            <BotModelRow
              label={m(msg("Model"))}
              environmentId={environmentId}
              projectId={null}
              value={model}
              onChange={setModel}
            />
          </>
        ) : (
          <GroupedRow
            icon={MACHINE_SYMBOLS[resolveEnvironmentMachineKind(config)]}
            title={m(msg`Runs on ${{ machine }}`)}
            subtitle={m(msg`With ${{ model: modelLabel }}`)}
            chevron
            onPress={() => setPlaceOpen(true)}
          />
        )}
      </GroupedSection>
      <GroupedSection key="more">
        {moreOpen ? (
          <>
            <BotVoiceField value={voice} onChange={setVoice} />
            <BotTextField
              label={m(msg("Things it must not do"))}
              value={antiJobs}
              onChange={setAntiJobs}
              maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
              placeholder={m(msg("Never push to main"))}
              multiline
            />
          </>
        ) : (
          <GroupedRow
            title={m(msg("More"))}
            subtitle={m(msg("How it talks, and things it must not do"))}
            chevron
            onPress={() => setMoreOpen(true)}
          />
        )}
      </GroupedSection>
    </BotCreateStepPage>
  );
}

function SmallPet(props: {
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
  readonly size: number;
}) {
  const pet = useBotPet(props.environmentId, props.petId);
  return <BotPetAvatar pet={pet} state="idle" size={props.size} motion="still" />;
}
