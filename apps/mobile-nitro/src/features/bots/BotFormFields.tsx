import { useAtomValue } from "@effect/atom-react";
import { botPetTileProgress } from "@t3tools/client-runtime/botPetJobs";
import {
  buildTraitsTriggerDisplay,
  getPromptControlledTraits,
} from "@t3tools/client-runtime/model-traits";
import type { EnvironmentId, ProjectId } from "@t3tools/contracts/baseSchemas";
import { BUILT_IN_BOT_PET_IDS, BotPetId } from "@t3tools/contracts/botPets";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";
import { resolveEnvironmentMachineKind } from "@t3tools/contracts/server";
import { themeColorWithAlpha } from "@t3tools/shared/mobileTheme";
import { getProviderOptionDescriptors, withImplicitFastModeDefault } from "@t3tools/shared/model";
import { msg, part, plural } from "gt-i18n";
import { type ReactNode, type Ref, useState } from "react";
import { Text, TextInput, type TextInputRef, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { environmentPresentations } from "../../state/environments.ts";
import { serverEnvironment } from "../../state/server.ts";
import { Icon } from "../../ui/Icon.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { openModelPickerForDraft } from "../modelPicker/ModelPicker.tsx";
import { buildModelOptions, findModelOption } from "../modelPicker/modelOptions.ts";
import { ProviderIcon } from "../modelPicker/ProviderIcon.tsx";
import { MACHINE_SYMBOLS } from "../settings/EnvironmentRows.tsx";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { useAllPetJobs } from "./BotPetJobs.tsx";
import type { BotEnvironment } from "./botPresence.ts";
import { useBotPet, useBotPetList } from "./petSprites.ts";

export const BUILT_IN_PET_IDS = BUILT_IN_BOT_PET_IDS.map((id) => BotPetId.make(id));

/** An input's `onBeforeTextChange`: its length limit, and no edits at all while disabled. */
export function limitTextEdit(
  edit: { readonly text: string; readonly proposedText: string },
  maxLength: number,
  disabled: boolean,
): string {
  if (disabled) return edit.text;
  if (edit.proposedText.length <= maxLength) return edit.proposedText;
  // Never keeps half of an emoji.
  return edit.proposedText.slice(0, maxLength).replace(/[\uD800-\uDBFF]$/, "");
}

/**
 * A labelled text field inside a grouped section. The input owns its text: `value` seeds it and
 * counts what is left, so code that replaces the text also calls `setText` through `inputRef`.
 */
export function BotTextField(props: {
  readonly label: string;
  readonly value: string;
  readonly onChange: (value: string) => void;
  readonly maxLength: number;
  readonly placeholder?: string;
  readonly multiline?: boolean;
  readonly disabled?: boolean;
  readonly inputRef?: Ref<TextInputRef>;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const count = props.maxLength - props.value.length;
  return (
    <View
      layout={{
        gap: 6,
        paddingLeft: rem(1),
        paddingRight: rem(1),
        paddingTop: rem(0.75),
        paddingBottom: rem(0.75),
      }}
    >
      <Text fontSize={size("footnote")} color={theme.muted}>
        {props.label}
      </Text>
      <TextInput
        {...(props.inputRef === undefined ? {} : { ref: props.inputRef })}
        defaultValue={props.value}
        placeholder={props.placeholder ?? ""}
        multiline={props.multiline === true}
        onTextChanged={(change) => props.onChange(change.text)}
        onBeforeTextChange={(edit) => limitTextEdit(edit, props.maxLength, props.disabled === true)}
        // Grows with its text, then scrolls inside itself so the caret stays above the keyboard.
        layout={
          props.multiline === true
            ? { height: undefined, minHeight: 96, maxHeight: 280 }
            : { height: 36 }
        }
      />
      {count > props.maxLength / 10 ? null : (
        <Text fontSize={size("caption")} color={theme.muted}>
          {m(
            msg`${plural({ count }, { one: part`${{ count }} left`, other: part`${{ count }} left` })}`,
          )}
        </Text>
      )}
    </View>
  );
}

/** The form's model: what the picker chose, or `initial` until it chose anything. */
export function useBotModelDraft(initial: ModelSelection | null) {
  const [draft, setDraft] = useState<{ readonly value: ModelSelection | null } | null>(null);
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
  const config = useAtomValue(serverEnvironment.configValueAtom(environmentId));
  if (value === null) return { option: null, label: null };
  const option = findModelOption(config, buildModelOptions(config, value, projectId), value);
  const capabilities = option?.capabilities ?? null;
  const descriptors =
    capabilities === null
      ? []
      : getProviderOptionDescriptors({
          caps: capabilities,
          selections: withImplicitFastModeDefault(capabilities, value.options),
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

/** An icon, a label over its value, and a chevron; a tap opens a page or the menu laid over it. */
function LeadingRow(props: {
  readonly leading: ReactNode;
  readonly label: string;
  readonly value: string;
  readonly chevron?: "down" | "right";
  readonly disabled?: boolean;
  readonly menu?: ReactNode;
  readonly onPress?: () => void;
}) {
  const theme = useTheme();
  const size = useTextRoles();
  const disabled = props.disabled === true;
  const layout = {
    flexDirection: "row",
    alignItems: "center",
    gap: rem(0.75),
    minHeight: rem(4.5),
    paddingLeft: rem(1),
    paddingRight: rem(1),
    paddingTop: rem(0.75),
    paddingBottom: rem(0.75),
  } as const;
  const style = { opacity: disabled ? 0.45 : 1 };
  const content = (
    <>
      <View layout={{ width: 24, height: 24, alignItems: "center", justifyContent: "center" }}>
        {props.leading}
      </View>
      <View layout={{ flex: 1, minWidth: 0, gap: 4 }}>
        <Text fontSize={size("body")} color={theme.foreground} numberOfLines={1}>
          {props.label}
        </Text>
        <Text fontSize={size("footnote")} color={theme.muted} numberOfLines={2}>
          {props.value}
        </Text>
      </View>
      {props.chevron === undefined ? null : (
        <Icon
          name={props.chevron === "down" ? "chevron.down" : "chevron.right"}
          size={props.chevron === "down" ? 14 : 16}
          color={theme.chevron}
        />
      )}
      {disabled ? null : props.menu}
    </>
  );
  return props.onPress === undefined || disabled ? (
    <View layout={layout} style={style}>
      {content}
    </View>
  ) : (
    <Pressable onPress={props.onPress} layout={layout} style={style}>
      {content}
    </Pressable>
  );
}

/** A label with its value at the end; a tap opens the menu laid over it, or calls `onPress`. */
export function BotValueRow(props: {
  readonly label: string;
  readonly value: string;
  readonly chevron: "down" | "right";
  readonly disabled?: boolean;
  readonly menu?: ReactNode;
  readonly onPress?: () => void;
}) {
  const theme = useTheme();
  const size = useTextRoles();
  const disabled = props.disabled === true;
  const layout = {
    flexDirection: "row",
    alignItems: "center",
    gap: rem(0.75),
    minHeight: rem(3.5),
    paddingLeft: rem(1),
    paddingRight: rem(1),
    paddingTop: rem(0.75),
    paddingBottom: rem(0.75),
  } as const;
  const style = { opacity: disabled ? 0.45 : 1 };
  const content = (
    <>
      <Text fontSize={size("body")} color={theme.foreground} numberOfLines={1}>
        {props.label}
      </Text>
      <Text
        fontSize={size("footnote")}
        color={theme.muted}
        numberOfLines={1}
        ellipsizeMode="tail"
        textAlign="end"
        layout={{ flex: 1, minWidth: 0 }}
      >
        {props.value}
      </Text>
      <Icon
        name={props.chevron === "down" ? "chevron.down" : "chevron.right"}
        size={14}
        color={theme.chevron}
      />
      {disabled ? null : props.menu}
    </>
  );
  return props.onPress === undefined || disabled ? (
    <View layout={layout} style={style}>
      {content}
    </View>
  ) : (
    <Pressable onPress={props.onPress} layout={layout} style={style}>
      {content}
    </Pressable>
  );
}

/** A row showing the model and its reasoning; it opens the model picker threads use. */
export function BotModelRow(props: {
  readonly label: string;
  readonly environmentId: EnvironmentId;
  readonly projectId: ProjectId | null;
  readonly value: ModelSelection | null;
  readonly onChange: (value: ModelSelection) => void;
  /** What a null value means, such as using the chat's model. */
  readonly noneLabel?: string;
  readonly disabled?: boolean;
}) {
  const m = useMessages();
  const theme = useTheme();
  const { option, label } = useBotModelLabel(props.environmentId, props.projectId, props.value);
  return (
    <LeadingRow
      label={props.label}
      value={label ?? props.noneLabel ?? m(msg("Choose model"))}
      leading={
        option === null ? (
          <Icon name="brain" size={22} color={theme.icon} />
        ) : (
          <ProviderIcon driver={option.driver} size={22} />
        )
      }
      chevron="right"
      disabled={props.disabled === true}
      onPress={() =>
        openModelPickerForDraft({
          environmentId: props.environmentId,
          projectId: props.projectId,
          selection: props.value,
          // The server runs every bot with full access, so a bot has no permissions to pick.
          runtimeMode: "full-access",
          onSelectModel: props.onChange,
          onUpdateRuntimeMode: () => {},
          fixedRuntime: true,
        })
      }
    />
  );
}

/** A row showing the machine's name; with `choices`, it opens a menu of machines to pick from. */
export function BotMachineRow(props: {
  readonly value: BotEnvironment;
  readonly choices?: {
    readonly environments: ReadonlyArray<BotEnvironment>;
    readonly onChange: (environmentId: EnvironmentId) => void;
  };
}) {
  const m = useMessages();
  const theme = useTheme();
  const config = useAtomValue(serverEnvironment.configValueAtom(props.value.environmentId));
  const label = m(msg({ context: "the computer a bot runs on" })`Machine`);
  return (
    <LeadingRow
      label={label}
      value={props.value.label}
      leading={
        <Icon
          name={MACHINE_SYMBOLS[resolveEnvironmentMachineKind(config)]}
          size={22}
          color={theme.icon}
        />
      }
      {...(props.choices === undefined
        ? {}
        : {
            chevron: "down" as const,
            menu: (
              <BotMachineMenu
                title={`${label}, ${props.value.label}`}
                group={label}
                value={props.value.environmentId}
                environments={props.choices.environments}
                onChange={props.choices.onChange}
              />
            ),
          })}
    />
  );
}

/** Every saved machine: the ones ready for bots to pick, the others with why they are not. */
function BotMachineMenu(props: {
  readonly title: string;
  readonly group: string;
  readonly environments: ReadonlyArray<BotEnvironment>;
  readonly value: EnvironmentId;
  readonly onChange: (environmentId: EnvironmentId) => void;
}) {
  const m = useMessages();
  const presentations = useAtomValue(environmentPresentations.presentationsAtom);
  const ready = new Set(props.environments.map((environment) => environment.environmentId));
  const notReady = m(msg("Not ready for bots"));
  const symbol = (environmentId: EnvironmentId) =>
    MACHINE_SYMBOLS[
      resolveEnvironmentMachineKind(presentations.get(environmentId)?.serverConfig ?? null)
    ];
  return (
    <MenuOverlay
      accessibilityTitle={props.title}
      items={[
        ...props.environments.map((environment) => ({
          id: environment.environmentId,
          title: environment.label,
          systemImage: symbol(environment.environmentId),
          group: props.group,
          on: environment.environmentId === props.value,
        })),
        ...[...presentations].flatMap(([environmentId, presentation]) =>
          ready.has(environmentId)
            ? []
            : [
                {
                  id: environmentId,
                  title:
                    presentation.serverConfig?.environment.label ?? presentation.entry.target.label,
                  subtitle:
                    presentation.connection.phase === "connected"
                      ? m(msg("Turn on Bots in its Labs settings"))
                      : m(msg("Not connected")),
                  systemImage: symbol(environmentId),
                  group: notReady,
                  on: false,
                  disabled: true,
                },
              ],
        ),
      ]}
      onSelect={(id) => {
        const chosen = props.environments.find((environment) => environment.environmentId === id);
        if (chosen !== undefined) props.onChange(chosen.environmentId);
      }}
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
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const petIds = useBotPetIds(props.environmentId);
  const [tapped, setTapped] = useState(0);
  const large = props.large === true;
  // A hair under a third, so rounding never pushes the last pet of a row to the next line.
  const cell = large
    ? ({ width: "33.33%", padding: rem(0.375) } as const)
    : ({ width: "25%", padding: rem(0.25) } as const);
  const avatarSize = large ? 88 : 56;
  return (
    <View
      layout={{
        flexDirection: "row",
        flexWrap: "wrap",
        ...(large ? {} : { padding: rem(0.5) }),
      }}
    >
      {petIds.map((petId) => (
        <View key={petId} layout={cell}>
          <BotPetOption
            environmentId={props.environmentId}
            petId={petId}
            size={avatarSize}
            selected={petId === props.value}
            replayKey={petId === props.value ? tapped : 0}
            disabled={props.disabled === true}
            onSelect={() => {
              setTapped((count) => count + 1);
              props.onChange(petId);
            }}
          />
        </View>
      ))}
      {props.onAdd === undefined ? null : (
        <View key="add" layout={cell}>
          <Pressable
            disabled={props.disabled === true}
            onPress={props.onAdd}
            layout={{
              alignItems: "center",
              gap: 4,
              paddingTop: rem(0.5),
              paddingBottom: rem(0.5),
              borderWidth: 1,
            }}
            style={{ borderColor: theme.screenClear, cornerRadius: 16 }}
          >
            <View
              layout={{
                width: avatarSize,
                height: avatarSize,
                alignItems: "center",
                justifyContent: "center",
                borderWidth: 1,
              }}
              style={{ borderColor: theme.border, cornerRadius: avatarSize / 2 }}
            >
              <Icon name="photo" size={large ? 28 : 20} color={theme.muted} />
            </View>
            <Text
              fontSize={size(large ? "footnote" : "caption")}
              color={theme.muted}
              numberOfLines={1}
              layout={{ maxWidth: "100%" }}
            >
              {m(msg({ context: "tile that makes a bot pet from a photo" })`Your own`)}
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
  readonly disabled: boolean;
  readonly onSelect: () => void;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const pet = useBotPet(props.environmentId, props.petId);
  const custom = useBotPetList(props.environmentId)?.custom.find(
    (candidate) => candidate.id === props.petId,
  );
  const jobs = useAllPetJobs(props.environmentId);
  const drawing = custom === undefined ? null : botPetTileProgress(custom, jobs, m);
  return (
    <Pressable
      disabled={props.disabled}
      onPress={props.onSelect}
      layout={{
        alignItems: "center",
        gap: 4,
        paddingTop: rem(0.5),
        paddingBottom: rem(0.5),
        borderWidth: 1,
      }}
      style={{
        background: props.selected ? themeColorWithAlpha(theme.primary, 0.1) : theme.screenClear,
        borderColor: props.selected ? theme.primary : theme.screenClear,
        cornerRadius: 16,
      }}
    >
      <BotPetAvatar
        pet={pet}
        state={props.selected ? "greeting" : "idle"}
        size={props.size}
        replayKey={props.replayKey}
        motion={props.selected ? "auto" : "still"}
      />
      <Text
        fontSize={size(props.size > 56 ? "footnote" : "caption")}
        color={props.selected ? theme.foreground : theme.muted}
        numberOfLines={1}
        layout={{ maxWidth: "100%" }}
      >
        {m(pet.label)}
      </Text>
      {drawing === null ? null : (
        <Text
          fontSize={size("caption")}
          color={theme.muted}
          numberOfLines={1}
          layout={{ maxWidth: "100%" }}
        >
          {drawing}
        </Text>
      )}
    </Pressable>
  );
}
