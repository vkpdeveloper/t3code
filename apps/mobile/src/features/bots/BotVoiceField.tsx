import {
  BOT_VOICE_CUSTOM_MAX_LENGTH,
  BOT_VOICE_PRESETS,
  type BotVoice,
  type BotVoicePreset,
} from "@t3tools/contracts/bot";
import { useGT } from "gt-react-native";
import { View } from "react-native";

import { AppText as Text, AppTextInput as TextInput } from "../../components/ui/AppText";
import { Chip } from "../../components/ui/Chip";
import { cn } from "../../lib/cn";

/** How the bot talks: a preset, the user's own words, or both. Tapping the chosen preset clears it. */
export function BotVoiceField(props: {
  readonly value: BotVoice | null;
  readonly onChange: (value: BotVoice | null) => void;
  readonly disabled?: boolean;
  readonly borderTop?: boolean;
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
    props.onChange(
      preset === undefined && custom === ""
        ? null
        : {
            ...(preset === undefined ? {} : { preset }),
            ...(custom === "" ? {} : { custom }),
          },
    );
  const preset = props.value?.preset;
  const custom = props.value?.custom ?? "";
  return (
    <View className={cn("gap-2 px-4 py-3", props.borderTop && "border-t border-border-subtle")}>
      <Text className="text-sm text-foreground-muted">{gt`How it talks`}</Text>
      <View className="flex-row flex-wrap gap-2">
        {BOT_VOICE_PRESETS.map((option) => (
          <Chip
            key={option}
            size="small"
            label={labels[option]}
            selected={preset === option}
            disabled={props.disabled}
            onPress={() => update(preset === option ? undefined : option, custom)}
          />
        ))}
      </View>
      <TextInput
        accessibilityLabel={gt`How it talks, in your own words`}
        value={custom}
        onChangeText={(text) => update(preset, text)}
        maxLength={BOT_VOICE_CUSTOM_MAX_LENGTH}
        placeholder={gt`Or in your own words`}
        readOnly={props.disabled}
        className="min-h-8 font-sans text-base text-foreground"
      />
    </View>
  );
}
