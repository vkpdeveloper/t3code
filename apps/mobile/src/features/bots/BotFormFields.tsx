import type { BotPetId, EnvironmentId, ModelSelection } from "@t3tools/contracts";
import { BUILT_IN_BOT_PET_IDS, BotPetId as BotPetIdSchema } from "@t3tools/contracts";
import type { MenuAction } from "@react-native-menu/menu";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { Pressable, View } from "react-native";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text, AppTextInput as TextInput } from "../../components/ui/AppText";
import { Menu } from "../../components/ui/Menu";
import { buildModelOptions } from "../../lib/modelOptions";
import { cn } from "../../lib/cn";
import { useEnvironmentServerConfig } from "../../state/entities";
import { BotPetAvatar } from "./BotPetAvatar";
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
}) {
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
        multiline={props.multiline}
        textAlignVertical={props.multiline ? "top" : "center"}
        className={cn(
          "font-sans text-base text-foreground",
          props.multiline ? "min-h-24" : "min-h-8",
        )}
      />
    </View>
  );
}

/** A row that picks a model from the machine's providers, grouped by provider. */
export function BotModelRow(props: {
  readonly label: string;
  readonly environmentId: EnvironmentId;
  readonly projectId: Parameters<typeof buildModelOptions>[3];
  readonly value: ModelSelection | null;
  /** An extra first choice, such as using the chat's model. */
  readonly noneLabel?: string;
  readonly onChange: (value: ModelSelection | null) => void;
  readonly disabled?: boolean;
  readonly borderTop?: boolean;
}) {
  const gt = useGT();
  const config = useEnvironmentServerConfig(props.environmentId);
  const options = buildModelOptions(config, props.value, undefined, props.projectId);
  const selected = options.find(
    (option) =>
      option.selection.instanceId === props.value?.instanceId &&
      option.selection.model === props.value.model,
  );
  const providers = new Map<string, Array<(typeof options)[number]>>();
  for (const option of options) {
    if (option.isHidden === true || option.isUnavailable === true) continue;
    providers.set(option.providerLabel, [...(providers.get(option.providerLabel) ?? []), option]);
  }
  const actions: MenuAction[] = [
    ...(props.noneLabel === undefined
      ? []
      : [
          {
            id: "none",
            title: props.noneLabel,
            ...(props.value === null ? { state: "on" as const } : {}),
          },
        ]),
    ...[...providers].map(([provider, models]) => ({
      id: `provider:${provider}`,
      title: provider,
      subactions: models.map((option) => ({
        id: option.key,
        title: option.label,
        ...(option === selected ? { state: "on" as const } : {}),
      })),
    })),
  ];
  const value =
    props.value === null
      ? (props.noneLabel ?? gt`Choose model`)
      : (selected?.label ?? props.value.model);
  return (
    <Menu
      actions={actions}
      onPressAction={({ nativeEvent }) => {
        if (nativeEvent.event === "none") {
          props.onChange(null);
          return;
        }
        const option = options.find((candidate) => candidate.key === nativeEvent.event);
        if (option !== undefined) props.onChange(option.selection);
      }}
    >
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={gt`${{ label: props.label }}, ${{ value }}`}
        disabled={props.disabled}
        className={cn(
          "min-h-14 flex-row items-center gap-3 px-4 py-3 active:opacity-70",
          props.borderTop && "border-t border-border-subtle",
          props.disabled && "opacity-50",
        )}
      >
        <Text className="text-base text-foreground">{props.label}</Text>
        <Text className="min-w-0 flex-1 text-right text-sm text-foreground-muted" numberOfLines={1}>
          {value}
        </Text>
        <SymbolView
          name="chevron.down"
          size={14}
          tintColorClassName="accent-chevron"
          type="monochrome"
        />
      </Pressable>
    </Menu>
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
}) {
  const gt = useGT();
  const petIds = useBotPetIds(props.environmentId);
  const [tapped, setTapped] = useState(0);
  return (
    <View
      accessibilityRole="radiogroup"
      accessibilityLabel={gt`Pet`}
      className="flex-row flex-wrap justify-between gap-y-3 px-3 py-3"
    >
      {petIds.map((petId) => (
        <BotPetOption
          key={petId}
          environmentId={props.environmentId}
          petId={petId}
          selected={petId === props.value}
          replayKey={petId === props.value ? tapped : 0}
          disabled={props.disabled}
          onSelect={() => {
            setTapped((count) => count + 1);
            props.onChange(petId);
          }}
        />
      ))}
    </View>
  );
}

function BotPetOption(props: {
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
  readonly selected: boolean;
  readonly replayKey: number;
  readonly disabled?: boolean;
  readonly onSelect: () => void;
}) {
  const m = useMessages();
  const pet = useBotPet(props.environmentId, props.petId);
  const label = m(pet.label);
  return (
    <Pressable
      accessibilityRole="radio"
      accessibilityLabel={label}
      accessibilityState={{ selected: props.selected, disabled: props.disabled }}
      disabled={props.disabled}
      onPress={props.onSelect}
      className={cn(
        "w-[23%] items-center gap-1 rounded-2xl border py-2",
        props.selected ? "border-primary bg-primary/10" : "border-transparent",
      )}
    >
      <BotPetAvatar
        pet={pet}
        state={props.selected ? "greeting" : "idle"}
        size={56}
        replayKey={props.replayKey}
        motion={props.selected ? "auto" : "still"}
      />
      <Text
        className={cn(
          "max-w-full text-xs",
          props.selected ? "text-foreground" : "text-foreground-muted",
        )}
        numberOfLines={1}
      >
        {label}
      </Text>
    </Pressable>
  );
}
