import {
  BOT_VOICE_CUSTOM_MAX_LENGTH,
  BOT_VOICE_PRESETS,
  type BotVoice,
  type BotVoicePreset,
} from "@t3tools/contracts/bot";
import { msg } from "gt-i18n";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { TextInput } from "../../ui/TextInput.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { BotFormChip, CHIP_ROW_LAYOUT } from "./BotFormChip.tsx";
import { limitTextEdit } from "./BotFormFields.tsx";

/** How the bot talks: a preset, the user's own words, or both. Tapping the chosen preset clears it. */
export function BotVoiceField(props: {
  readonly value: BotVoice | null;
  readonly onChange: (value: BotVoice | null) => void;
  readonly disabled?: boolean;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const disabled = props.disabled === true;
  const labels: Record<BotVoicePreset, string> = {
    plain: m(msg({ context: "how a bot talks" })`Plain`),
    warm: m(msg({ context: "how a bot talks" })`Warm`),
    playful: m(msg({ context: "how a bot talks" })`Playful`),
    formal: m(msg({ context: "how a bot talks" })`Formal`),
    genz: m(msg({ context: "how a bot talks" })`Gen Z`),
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
    <View
      layout={{
        gap: 8,
        paddingLeft: rem(1),
        paddingRight: rem(1),
        paddingTop: rem(0.75),
        paddingBottom: rem(0.75),
      }}
    >
      <Text fontSize={size("footnote")} color={theme.muted}>
        {m(msg("How it talks"))}
      </Text>
      <View layout={CHIP_ROW_LAYOUT}>
        {BOT_VOICE_PRESETS.map((option) => (
          <BotFormChip
            key={option}
            small
            label={labels[option]}
            selected={preset === option}
            disabled={disabled}
            onPress={() => update(preset === option ? undefined : option, custom)}
          />
        ))}
      </View>
      <TextInput
        defaultValue={custom}
        placeholder={m(msg("Or in your own words"))}
        onTextChanged={(change) => update(preset, change.text)}
        onBeforeTextChange={(edit) => limitTextEdit(edit, BOT_VOICE_CUSTOM_MAX_LENGTH, disabled)}
        layout={{ height: MIN_TOUCH_TARGET }}
        // A background of its own replaces Android's underline.
        style={{ background: theme.screenClear }}
      />
    </View>
  );
}
