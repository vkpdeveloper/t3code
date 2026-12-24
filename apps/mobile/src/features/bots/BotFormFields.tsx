import { useAtom, useAtomSet, useAtomValue } from "@effect/atom-react";
import { useNavigation } from "@react-navigation/native";
import { botPetTileProgress } from "@t3tools/client-runtime/botPetJobs";
import {
  buildTraitsTriggerDisplay,
  getPromptControlledTraits,
} from "@t3tools/client-runtime/model-traits";
import type { EnvironmentId, ProjectId } from "@t3tools/contracts/baseSchemas";
import {
  type BotPetId,
  BUILT_IN_BOT_PET_IDS,
  BotPetId as BotPetIdSchema,
} from "@t3tools/contracts/botPets";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import { resolveEnvironmentMachineKind } from "@t3tools/contracts/server";
import * as Atom from "effect/reactivity/Atom";
import { part, plural, useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { Pressable, ScrollView, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { EnvironmentMachineSymbol } from "../../components/EnvironmentMachineSymbol";
import { ProviderIcon } from "../../components/ProviderIcon";
import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text, AppTextInput as TextInput } from "../../components/ui/AppText";
import { ListChoiceRow } from "../../components/ui/ListChoiceRow";
import { ListRow } from "../../components/ui/ListRow";
import { ListRowLayout } from "../../components/ui/ListRowLayout";
import { ListSection } from "../../components/ui/ListSection";
import { Sheet } from "../../components/ui/Sheet";
import { buildModelOptions } from "../../lib/modelOptions";
import { resolveProviderOptionDescriptors } from "../../lib/providerOptions";
import { cn } from "../../lib/cn";
import { useEnvironmentServerConfig } from "../../state/entities";
import { environmentPresentations } from "../../state/presentation";
import { BotPetAvatar } from "./BotPetAvatar";
import { useAllPetJobs } from "./BotPetJobs";
import type { BotEnvironment } from "./botPresence";
import { useBotPet, useBotPetList } from "./petSprites";

export const BUILT_IN_PET_IDS = BUILT_IN_BOT_PET_IDS.map((id) => BotPetIdSchema.make(id));

/** A labelled text field inside a grouped section. */
export function BotTextField(props: {
  readonly label: string;
  readonly value: string;
  readonly onChange: (value: string) => void;
  readonly maxLength: number;
  readonly placeholder?: string;
  readonly multiline?: boolean;
  readonly disabled?: boolean;
  readonly borderTop?: boolean;
  readonly autoFocus?: boolean;
}) {
  const gt = useGT();
  const count = props.maxLength - props.value.length;
  return (
    <View className={cn("gap-1.5 px-4 py-3", props.borderTop && "border-t border-border-subtle")}>
      <Text className="text-sm text-foreground-muted">{props.label}</Text>
      <TextInput
        accessibilityLabel={props.label}
        value={props.value}
        onChangeText={props.onChange}
        maxLength={props.maxLength}
        placeholder={props.placeholder}
        readOnly={props.disabled}
        autoFocus={props.autoFocus}
        multiline={props.multiline}
        textAlignVertical={props.multiline ? "top" : "center"}
        className={cn(
          "font-sans text-base text-foreground",
          props.multiline ? "min-h-24" : "min-h-8",
        )}
      />
      {count > props.maxLength / 10 ? null : (
        <Text className="text-xs text-foreground-muted">
          {gt`${plural({ count }, { one: part`${{ count }} left`, other: part`${{ count }} left` })}`}
        </Text>
      )}
    </View>
  );
}

/**
 * The model a bot form is editing. It lives in an atom so the picker route on top can change it;
 * null until the form opens the picker, and reset once neither is mounted.
 */
export const botModelDraftAtom = Atom.family((key: string) =>
  Atom.make<{ readonly value: ModelSelection | null } | null>(null).pipe(
    Atom.withLabel(`mobile-bot-model-draft:${key}`),
  ),
);

/** The form's model: what the picker chose, or `initial` until it chose anything. */
export function useBotModelDraft(key: string, initial: ModelSelection | null) {
  const [draft, setDraft] = useAtom(botModelDraftAtom(key));
  return {
    value: draft === null ? initial : draft.value,
    set: (value: ModelSelection | null) => setDraft({ value }),
    /** Back to `initial`, such as another machine's default. */
    reset: () => setDraft(null),
  };
}

/** The model and its reasoning, such as "Claude Opus 4.5 · High". */
function useBotModelLabel(
  environmentId: EnvironmentId,
  projectId: ProjectId | null,
  value: ModelSelection | null,
) {
  const m = useMessages();
  const config = useEnvironmentServerConfig(environmentId);
  if (value === null) return { option: undefined, label: null };
  const option = buildModelOptions(config, value, undefined, projectId).find(
    (candidate) =>
      candidate.selection.instanceId === value.instanceId &&
      candidate.selection.model === value.model,
  );
  const descriptors = resolveProviderOptionDescriptors({
    capabilities: option?.capabilities,
    selections: value.options,
  });
  const traits = buildTraitsTriggerDisplay(
    {
      descriptors,
      primarySelectDescriptorId:
        getPromptControlledTraits(descriptors, "").primarySelectDescriptor?.id ?? null,
      ultrathinkPromptControlled: false,
      modelSelection: value,
    },
    m,
  ).label;
  const model = option?.label ?? value.model;
  return { option, label: traits === "" ? model : `${model} · ${traits}` };
}

/** A row showing the model and its reasoning; it opens the model picker threads use. */
export function BotModelRow(props: {
  readonly label: string;
  readonly environmentId: EnvironmentId;
  readonly projectId: ProjectId | null;
  /** The `useBotModelDraft` key the picker writes to. */
  readonly draftKey: string;
  readonly value: ModelSelection | null;
  /** What a null value means, such as using the chat's model. */
  readonly noneLabel?: string;
  readonly disabled?: boolean;
  readonly borderTop?: boolean;
}) {
  const gt = useGT();
  const navigation = useNavigation();
  const setDraft = useAtomSet(botModelDraftAtom(props.draftKey));
  const { option, label } = useBotModelLabel(props.environmentId, props.projectId, props.value);
  return (
    <View className={cn(props.borderTop && "border-t border-border-subtle")}>
      <ListRow
        label={props.label}
        description={label ?? props.noneLabel ?? gt`Choose model`}
        leading={
          option === undefined ? (
            <SymbolView name="brain" size={22} tintColorClassName="accent-icon" type="monochrome" />
          ) : (
            <ProviderIcon
              provider={option.providerDriver}
              iconUrl={option.providerIconUrl}
              size={22}
            />
          )
        }
        disabled={props.disabled}
        onPress={() => {
          setDraft({ value: props.value });
          navigation.navigate("BotModel", {
            environmentId: String(props.environmentId),
            draftKey: props.draftKey,
            ...(props.projectId === null ? {} : { projectId: String(props.projectId) }),
          });
        }}
      />
    </View>
  );
}

/** A row showing the machine's name; with `choices`, it opens a list of machines to pick from. */
export function BotMachineRow(props: {
  readonly value: BotEnvironment;
  readonly choices?: {
    readonly environments: ReadonlyArray<BotEnvironment>;
    readonly onChange: (environmentId: EnvironmentId) => void;
  };
  readonly borderTop?: boolean;
}) {
  const gt = useGT();
  const config = useEnvironmentServerConfig(props.value.environmentId);
  const [open, setOpen] = useState(false);
  const leading = (
    <EnvironmentMachineSymbol
      kind={resolveEnvironmentMachineKind(config)}
      size={22}
      tintColorClassName="accent-icon"
    />
  );
  const choices = props.choices;
  return (
    <View className={cn(props.borderTop && "border-t border-border-subtle")}>
      {choices === undefined ? (
        <ListRowLayout
          label={gt({ context: "the computer a bot runs on" })`Machine`}
          description={props.value.label}
          leading={leading}
        />
      ) : (
        <ListRow
          label={gt({ context: "the computer a bot runs on" })`Machine`}
          description={props.value.label}
          leading={leading}
          onPress={() => setOpen(true)}
        />
      )}
      {open && choices !== undefined ? (
        <BotMachineSheet
          environments={choices.environments}
          value={props.value.environmentId}
          onChange={(environmentId) => {
            setOpen(false);
            choices.onChange(environmentId);
          }}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </View>
  );
}

/** Every saved machine: the ones ready for bots to pick, the others with why they are not. */
function BotMachineSheet(props: {
  readonly environments: ReadonlyArray<BotEnvironment>;
  readonly value: EnvironmentId;
  readonly onChange: (environmentId: EnvironmentId) => void;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const insets = useSafeAreaInsets();
  const presentations = useAtomValue(environmentPresentations.presentationsAtom);
  const ready = new Set(props.environments.map((environment) => environment.environmentId));
  const unavailable = [...presentations].flatMap(([environmentId, presentation]) =>
    ready.has(environmentId)
      ? []
      : [
          {
            environmentId,
            label: presentation.serverConfig?.environment.label ?? presentation.entry.target.label,
            kind: resolveEnvironmentMachineKind(presentation.serverConfig),
            reason:
              presentation.connection.phase === "connected"
                ? gt`Turn on Bots in its Labs settings`
                : gt`Not connected`,
          },
        ],
  );
  return (
    <Sheet title={gt({ context: "the computer a bot runs on" })`Machine`} onClose={props.onClose}>
      <ScrollView
        contentInsetAdjustmentBehavior="automatic"
        contentContainerClassName="gap-5 px-4 pt-2"
        contentContainerStyle={{ paddingBottom: insets.bottom + 24 }}
      >
        <ListSection>
          {props.environments.map((environment, index) => (
            <ListChoiceRow
              key={environment.environmentId}
              label={environment.label}
              leading={<BotMachineSymbol environmentId={environment.environmentId} />}
              selected={environment.environmentId === props.value}
              separated={index > 0}
              onPress={() => props.onChange(environment.environmentId)}
            />
          ))}
        </ListSection>
        {unavailable.length === 0 ? null : (
          <ListSection title={gt`Not ready for bots`}>
            {unavailable.map((machine, index) => (
              <View
                key={machine.environmentId}
                className={cn(index > 0 && "border-t border-border-subtle")}
              >
                <ListRowLayout
                  label={machine.label}
                  description={machine.reason}
                  leading={
                    <EnvironmentMachineSymbol
                      kind={machine.kind}
                      size={22}
                      tintColorClassName="accent-icon-muted"
                    />
                  }
                  disabled
                />
              </View>
            ))}
          </ListSection>
        )}
      </ScrollView>
    </Sheet>
  );
}

function BotMachineSymbol(props: { readonly environmentId: EnvironmentId }) {
  const config = useEnvironmentServerConfig(props.environmentId);
  return (
    <EnvironmentMachineSymbol
      kind={resolveEnvironmentMachineKind(config)}
      size={22}
      tintColorClassName="accent-icon"
    />
  );
}

/** Every pet a machine offers: the built-in ones, then the ones made from photos. */
export function useBotPetIds(environmentId: EnvironmentId | null): ReadonlyArray<BotPetId> {
  const list = useBotPetList(environmentId);
  return [...BUILT_IN_PET_IDS, ...(list?.custom.map((pet) => pet.id) ?? [])];
}

/** A grid of pets; the chosen one waves, and a tap plays its hello again. */
export function BotPetGrid(props: {
  readonly environmentId: EnvironmentId;
  readonly value: string;
  readonly onChange: (pet: BotPetId) => void;
  readonly disabled?: boolean;
  /** Three bigger pets a row, for a page that is only the grid. */
  readonly large?: boolean;
  /** Ends the grid with a tile for making a pet from a photo. */
  readonly onAdd?: () => void;
}) {
  const gt = useGT();
  const petIds = useBotPetIds(props.environmentId);
  const [tapped, setTapped] = useState(0);
  const cell = props.large ? "w-1/3 p-1.5" : "w-1/4 p-1";
  const avatarSize = props.large ? 88 : 56;
  return (
    <View
      accessibilityRole="radiogroup"
      accessibilityLabel={gt`Pet`}
      className={cn("flex-row flex-wrap", props.large ? "" : "px-2 py-2")}
    >
      {petIds.map((petId) => (
        <View key={petId} className={cell}>
          <BotPetOption
            environmentId={props.environmentId}
            petId={petId}
            size={avatarSize}
            selected={petId === props.value}
            replayKey={petId === props.value ? tapped : 0}
            disabled={props.disabled}
            onSelect={() => {
              setTapped((count) => count + 1);
              props.onChange(petId);
            }}
          />
        </View>
      ))}
      {props.onAdd === undefined ? null : (
        <View className={cell}>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel={gt`Add your own pet`}
            disabled={props.disabled}
            onPress={props.onAdd}
            className="items-center gap-1 rounded-2xl border border-transparent py-2 active:opacity-60"
          >
            <View
              className="items-center justify-center rounded-full border border-dashed border-border"
              style={{ width: avatarSize, height: avatarSize }}
            >
              <SymbolView
                name="photo"
                size={props.large ? 28 : 20}
                tintColorClassName="accent-foreground-muted"
                type="monochrome"
              />
            </View>
            <Text
              className={cn(
                "max-w-full text-foreground-muted",
                props.large ? "text-sm" : "text-xs",
              )}
              numberOfLines={1}
            >
              {gt({ context: "tile that makes a bot pet from a photo" })`Your own`}
            </Text>
          </Pressable>
        </View>
      )}
    </View>
  );
}

function BotPetOption(props: {
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
  readonly size: number;
  readonly selected: boolean;
  readonly replayKey: number;
  readonly disabled?: boolean;
  readonly onSelect: () => void;
}) {
  const m = useMessages();
  const pet = useBotPet(props.environmentId, props.petId);
  const label = m(pet.label);
  const custom = useBotPetList(props.environmentId)?.custom.find(
    (candidate) => candidate.id === props.petId,
  );
  const jobs = useAllPetJobs(props.environmentId);
  const drawing = custom === undefined ? null : botPetTileProgress(custom, jobs, m);
  return (
    <Pressable
      accessibilityRole="radio"
      accessibilityLabel={label}
      accessibilityState={{ selected: props.selected, disabled: props.disabled }}
      disabled={props.disabled}
      onPress={props.onSelect}
      className={cn(
        "items-center gap-1 rounded-2xl border py-2",
        props.selected ? "border-primary bg-primary/10" : "border-transparent",
      )}
    >
      <BotPetAvatar
        pet={pet}
        state={props.selected ? "greeting" : "idle"}
        size={props.size}
        replayKey={props.replayKey}
        motion={props.selected ? "auto" : "still"}
      />
      <Text
        className={cn(
          "max-w-full",
          props.size > 56 ? "text-sm" : "text-xs",
          props.selected ? "text-foreground" : "text-foreground-muted",
        )}
        numberOfLines={1}
      >
        {label}
      </Text>
      {drawing === null ? null : (
        <Text className="max-w-full text-xs text-foreground-muted" numberOfLines={1}>
          {drawing}
        </Text>
      )}
    </Pressable>
  );
}
