import { useAtomValue } from "@effect/atom-react";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import {
  type AtomCommandResult,
  runAtomCommand,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import {
  BOT_ANTI_JOBS_MAX_LENGTH,
  BOT_INSTRUCTIONS_MAX_LENGTH,
  BOT_NAME_MAX_LENGTH,
  type BotPetId,
  type BotVoice,
  type EnvironmentId,
  type ThreadId,
} from "@t3tools/contracts";
import { msg } from "gt-i18n";
import { useRef, useState } from "react";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, TextInput, type TextInputRef, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { useIsSplitExpanded } from "../../navigation/splitView.ts";
import type { DetailRoutes } from "../../routes.ts";
import { environmentBotKey } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { alert } from "../../ui/uikit.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { scheduledTaskDefaultModel } from "../settings/scheduledTaskDraft.ts";
import { BotCreateStepPage } from "./BotCreateStepPage.tsx";
import { useBotFormBack } from "./botFormBack.ts";
import { BotFormChip, CHIP_ROW_LAYOUT } from "./BotFormChip.tsx";
import {
  BotMachineRow,
  BotModelRow,
  BotPetGrid,
  BotTextField,
  limitTextEdit,
  useBotModelDraft,
  useBotPetIds,
} from "./BotFormFields.tsx";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { type BotEnvironment, justCreatedBotKeyAtom, useBotEnvironments } from "./botPresence.ts";
import { BotVoiceField } from "./BotVoiceField.tsx";
import { useBotPet, usePickStartedPet } from "./petSprites.ts";

const STEPS = ["pet", "about", "where"] as const;
type Step = (typeof STEPS)[number];

// Tapping one fills an empty "What it does" field; the user edits it from there.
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

/** Making a bot: its pet first, then who it is, then where it runs. */
export function BotCreateScreen() {
  const m = useMessages();
  const theme = useTheme();
  const navigation = useNavigation();
  const route = useRoute();
  const splitExpanded = useIsSplitExpanded();
  const environments = useBotEnvironments();
  const [step, setStep] = useState<Step>("pet");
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
        <ListMessage
          icon="robot"
          title={m(msg("No machine is ready for bots"))}
          detail={m(msg("Connect a machine and turn on Bots in its Labs settings."))}
        />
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
  const { environmentId } = props.environment;
  const config = useAtomValue(serverEnvironment.configValueAtom(environmentId));
  const petIds = useBotPetIds(environmentId);
  const [pet, setPet] = useState<BotPetId | null>(null);
  usePickStartedPet(environmentId, setPet);
  const [name, setName] = useState("");
  const [instructions, setInstructions] = useState("");
  const instructionsInput = useRef<TextInputRef>(null);
  const [antiJobs, setAntiJobs] = useState("");
  const [antiJobsOpen, setAntiJobsOpen] = useState(false);
  const focusAntiJobs = useRef(false);
  const [voice, setVoice] = useState<BotVoice | null>(null);
  const [saving, setSaving] = useState(false);
  const {
    value: model,
    set: setModel,
    reset: resetModel,
  } = useBotModelDraft(scheduledTaskDefaultModel(config, null));
  const canCreate = useAtomValue(serverEnvironment.createBot.permissionAtom(environmentId));
  // A pet made from a photo lives on one machine; another machine falls back to the first pet.
  const chosenPet = pet !== null && petIds.includes(pet) ? pet : (petIds[0] ?? null);
  const trimmedName = name.trim();

  // The screen stays as it was, so the user can fix what the server refused and try again.
  const alertFailure = (
    title: string,
    failure: Extract<AtomCommandResult<unknown, unknown>, { readonly _tag: "Failure" }>,
  ) => alert(title, errorDisplayMessage(squashAtomCommandFailure(failure), m) ?? "");
  // The chat takes this screen's place, so Back from it returns to where the bot was started.
  const finish = (threadId: ThreadId, title: string, botKey: string | null) => {
    if (botKey !== null) {
      appAtomRegistry.set(justCreatedBotKeyAtom, botKey);
      // Long enough for the chat to open and the pet to wave once.
      setTimeout(() => {
        if (appAtomRegistry.get(justCreatedBotKeyAtom) === botKey) {
          appAtomRegistry.set(justCreatedBotKeyAtom, null);
        }
      }, 4_000);
    }
    navigation.replace("Thread", { environmentId, threadId, title, subtitle: "" });
  };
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
      alertFailure(m(msg("Could not create the bot")), result);
      return;
    }
    const { bot } = result.value;
    finish(bot.threadId, bot.name, environmentBotKey(environmentId, bot.id));
  };
  const createWithChat = async () => {
    if (model === null) {
      alert(m(msg("No model is ready")), m(msg("Set up a provider on this machine first.")));
      return;
    }
    setSaving(true);
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.startBotMaker, {
      environmentId,
      input: { modelSelection: model },
    });
    setSaving(false);
    if (result._tag === "Success") finish(result.value.threadId, "", null);
    else alertFailure(m(msg("Could not start the bot maker")), result);
  };
  const stepProps = { index: STEPS.indexOf(props.step), count: STEPS.length };

  if (props.step === "pet") {
    return (
      <BotCreateStepPage
        key="pet"
        {...stepProps}
        title={m(msg("Pick a pet"))}
        footer={
          <>
            <Button
              label={m(msg("Next"))}
              tone="primary"
              fullWidth
              disabled={chosenPet === null}
              onPress={() => props.onStep("about")}
            />
            <Button
              label={m(msg("Create with chat"))}
              icon="text.bubble"
              tone="text"
              fullWidth
              disabled={!canCreate}
              loading={saving}
              onPress={() => void createWithChat()}
            />
          </>
        }
      >
        <View layout={{ marginLeft: -rem(0.375), marginRight: -rem(0.375) }}>
          <BotPetGrid
            large
            environmentId={environmentId}
            value={chosenPet ?? ""}
            onChange={setPet}
            onAdd={() => navigation.push("BotAddPet", { environmentId })}
          />
        </View>
      </BotCreateStepPage>
    );
  }

  if (props.step === "about") {
    return (
      <BotCreateStepPage
        key="about"
        {...stepProps}
        title={m(msg("Who is it?"))}
        footer={
          <Button
            label={m(msg("Next"))}
            tone="primary"
            fullWidth
            disabled={trimmedName === ""}
            onPress={() => props.onStep("where")}
          />
        }
      >
        <GroupedSection>
          <View
            layout={{
              flexDirection: "row",
              alignItems: "center",
              gap: 12,
              paddingLeft: rem(1),
              paddingRight: rem(1),
              paddingTop: rem(0.75),
              paddingBottom: rem(0.75),
            }}
          >
            {chosenPet === null ? null : (
              <SmallPet environmentId={environmentId} petId={chosenPet} size={56} />
            )}
            <View layout={{ flex: 1, minWidth: 0, gap: 4 }}>
              <Text fontSize={size("footnote")} color={theme.muted}>
                {m(msg("Name"))}
              </Text>
              <TextInput
                defaultValue={name}
                placeholder={m(msg("Scout"))}
                onTextChanged={(change) => setName(change.text)}
                onBeforeTextChange={(edit) => limitTextEdit(edit, BOT_NAME_MAX_LENGTH, false)}
                layout={{ height: 36 }}
              />
            </View>
          </View>
        </GroupedSection>
        <View layout={{ gap: 12 }}>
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
            <BotVoiceField value={voice} onChange={setVoice} />
          </GroupedSection>
          {instructions === "" ? (
            <View layout={CHIP_ROW_LAYOUT}>
              {INSTRUCTION_EXAMPLES.map((example) => (
                <BotFormChip
                  key={example.label}
                  label={m(example.label)}
                  icon="plus"
                  onPress={() => {
                    const text = m(example.text);
                    instructionsInput.current?.setText(text);
                    setInstructions(text);
                  }}
                />
              ))}
            </View>
          ) : null}
        </View>
        <GroupedSection>
          {antiJobsOpen || antiJobs !== "" ? (
            <BotTextField
              key="field"
              label={m(msg("Things it must not do"))}
              value={antiJobs}
              onChange={setAntiJobs}
              maxLength={BOT_ANTI_JOBS_MAX_LENGTH}
              placeholder={m(msg("Never push to main"))}
              multiline
              inputRef={(input) => {
                if (input === null || !focusAntiJobs.current) return;
                focusAntiJobs.current = false;
                input.focus();
              }}
            />
          ) : (
            <GroupedRow
              key="open"
              icon="plus"
              title={m(msg("Things it must not do"))}
              detail={m(msg("Optional"))}
              onPress={() => {
                focusAntiJobs.current = true;
                setAntiJobsOpen(true);
              }}
            />
          )}
        </GroupedSection>
      </BotCreateStepPage>
    );
  }

  return (
    <BotCreateStepPage
      key="where"
      {...stepProps}
      title={m(msg`Where ${{ name: trimmedName }} runs`)}
      leading={
        chosenPet === null ? undefined : (
          <SmallPet environmentId={environmentId} petId={chosenPet} size={48} />
        )
      }
      footer={
        <Button
          label={m(msg("Create bot"))}
          tone="primary"
          fullWidth
          disabled={!canCreate || model === null || trimmedName === ""}
          loading={saving}
          onPress={() => void create()}
        />
      }
    >
      <GroupedSection
        {...(model === null ? { footer: m(msg("Set up a provider on this machine first.")) } : {})}
      >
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
