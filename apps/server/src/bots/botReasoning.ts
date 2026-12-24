import { BOT_REASONING_LEVELS, type BotReasoningLevel } from "@t3tools/contracts/bot";
import type {
  ProviderOptionDescriptor,
  SelectProviderOptionDescriptor,
} from "@t3tools/contracts/model";
import type { ModelSelection } from "@t3tools/contracts/modelSelection";

// The ids providers give their reasoning control; an agent can also mark its own with `role`.
const REASONING_OPTION_IDS = [
  "reasoningEffort",
  "effort",
  "reasoning",
  "reasoning_effort",
  "thinking_level",
  "thought_level",
  "variant",
];

// Levels as providers name them, so a model's own choices compare with the bot's and its limit.
const LEVEL_RANKS: Readonly<Record<string, number>> = {
  none: 0,
  off: 0,
  minimal: 0,
  low: 1,
  medium: 2,
  high: 3,
  xhigh: 4,
  max: 5,
};

export const reasoningRank = (level: string | undefined) =>
  level === undefined ? undefined : LEVEL_RANKS[level];

/** `level`, or the user's limit when it is higher. */
export const cappedReasoning = (level: BotReasoningLevel, limit: BotReasoningLevel) =>
  BOT_REASONING_LEVELS.indexOf(level) > BOT_REASONING_LEVELS.indexOf(limit) ? limit : level;

/** The model's reasoning control, if it has one. */
export function reasoningControl(
  descriptors: ReadonlyArray<ProviderOptionDescriptor>,
): SelectProviderOptionDescriptor | undefined {
  const selects = descriptors.filter(
    (descriptor): descriptor is SelectProviderOptionDescriptor => descriptor.type === "select",
  );
  return (
    selects.find((descriptor) => descriptor.role === "reasoning") ??
    REASONING_OPTION_IDS.flatMap((id) => selects.filter((descriptor) => descriptor.id === id))[0]
  );
}

/** The level the model runs at when the selection picks none. */
export const defaultReasoning = (control: SelectProviderOptionDescriptor) =>
  control.currentValue ?? control.options.find((option) => option.isDefault === true)?.id;

/** The selection's own pick for the control; none means the model's default. */
export function pickedReasoning(
  selection: ModelSelection,
  control: SelectProviderOptionDescriptor,
) {
  const value = selection.options?.find((option) => option.id === control.id)?.value;
  return typeof value === "string" ? value : undefined;
}

/**
 * The model's highest choice at or under `level`, never one that turns reasoning off. A model
 * without `xhigh` gets its `high` for it; none when it offers nothing that low.
 */
export function reasoningChoice(control: SelectProviderOptionDescriptor, level: BotReasoningLevel) {
  const ceiling = LEVEL_RANKS[level] ?? 0;
  let best: { readonly id: string; readonly rank: number } | undefined;
  for (const option of control.options) {
    const rank = LEVEL_RANKS[option.id];
    if (rank === undefined || rank < 1 || rank > ceiling) continue;
    if (best === undefined || rank > best.rank) best = { id: option.id, rank };
  }
  return best?.id;
}

/** `selection` with the control set to `value`, or back to the model's default for none. */
export function withReasoning(
  selection: ModelSelection,
  control: SelectProviderOptionDescriptor,
  value: string | undefined,
): ModelSelection {
  const { options = [], ...rest } = selection;
  const kept = options.filter((option) => option.id !== control.id);
  const next = value === undefined ? kept : [...kept, { id: control.id, value }];
  return next.length === 0 ? rest : { ...rest, options: next };
}
