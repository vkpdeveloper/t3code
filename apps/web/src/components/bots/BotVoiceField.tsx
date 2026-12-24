import {
  BOT_VOICE_CUSTOM_MAX_LENGTH,
  BOT_VOICE_PRESETS,
  type BotVoice,
  type BotVoicePreset,
} from "@t3tools/contracts/bot";
import { useGT } from "gt-react";

import { DraftInput } from "../ui/draft-input";
import { Toggle, ToggleGroup } from "../ui/toggle-group";

const isPreset = (value: string | undefined): value is BotVoicePreset =>
  BOT_VOICE_PRESETS.some((preset) => preset === value);

/** How the bot talks: a preset, the user's own words, or both. Picking the pressed preset clears it. */
export function BotVoiceField({
  id,
  value,
  onChange,
  disabled,
}: {
  readonly id: string;
  readonly value: BotVoice | null;
  readonly onChange: (value: BotVoice | null) => void;
  readonly disabled?: boolean;
}) {
  const gt = useGT();
  const labels: Record<BotVoicePreset, string> = {
    plain: gt({ context: "how a bot talks" })`Plain`,
    warm: gt({ context: "how a bot talks" })`Warm`,
    playful: gt({ context: "how a bot talks" })`Playful`,
    formal: gt({ context: "how a bot talks" })`Formal`,
    genz: gt({ context: "how a bot talks" })`Gen Z`,
  };
  const update = (preset: BotVoicePreset | undefined, custom: string) =>
    onChange(
      preset === undefined && custom === ""
        ? null
        : {
            ...(preset === undefined ? {} : { preset }),
            ...(custom === "" ? {} : { custom }),
          },
    );
  return (
    <div className="space-y-2">
      <ToggleGroup
        aria-label={gt`Talking style`}
        className="flex-wrap"
        disabled={disabled}
        value={value?.preset === undefined ? [] : [value.preset]}
        onValueChange={(next) => {
          const picked = next[0];
          update(isPreset(picked) ? picked : undefined, value?.custom ?? "");
        }}
      >
        {BOT_VOICE_PRESETS.map((preset) => (
          <Toggle key={preset} value={preset}>
            {labels[preset]}
          </Toggle>
        ))}
      </ToggleGroup>
      <DraftInput
        id={id}
        value={value?.custom ?? ""}
        maxLength={BOT_VOICE_CUSTOM_MAX_LENGTH}
        disabled={disabled}
        placeholder={gt`Or in your own words`}
        onCommit={(custom) => update(value?.preset, custom)}
      />
    </div>
  );
}
