import { DateTimePicker } from "@expo/ui/community/datetime-picker";
import { useState } from "react";
import { Platform, Pressable } from "react-native";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { formatTime, timePickerValue } from "../settings/scheduledTaskPresentation";

/** A time of day ("HH:MM") at the end of its row; a tap opens the picker. */
export function BotTimeRow(props: {
  readonly label: string;
  readonly value: string;
  readonly disabled: boolean;
  readonly onChange: (time: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const time = formatTime(props.value);
  return (
    <>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={`${props.label}, ${time}`}
        accessibilityState={{ expanded: open, disabled: props.disabled }}
        disabled={props.disabled}
        onPress={() => setOpen((current) => !current)}
        className="min-h-14 flex-row items-center gap-3 px-4 py-3 active:opacity-70"
      >
        <Text className="min-w-0 flex-1 text-base text-foreground">{props.label}</Text>
        <Text className="text-base tabular-nums text-foreground-muted">{time}</Text>
        <SymbolView
          name="chevron.right"
          size={14}
          tintColorClassName="accent-chevron"
          type="monochrome"
        />
      </Pressable>
      {open && !props.disabled ? (
        <BotTimePicker
          value={props.value}
          onChange={props.onChange}
          onClose={() => setOpen(false)}
        />
      ) : null}
    </>
  );
}

/** Android shows a dialog that closes on a pick; iOS turns its wheels in place. */
export function BotTimePicker(props: {
  readonly value: string;
  readonly onChange: (time: string) => void;
  readonly onClose: () => void;
}) {
  return (
    <DateTimePicker
      value={timePickerValue(props.value)}
      mode="time"
      display={Platform.OS === "ios" ? "spinner" : "default"}
      onDismiss={props.onClose}
      onValueChange={(_, selected) => {
        if (Platform.OS === "android") props.onClose();
        props.onChange(
          `${String(selected.getHours()).padStart(2, "0")}:${String(selected.getMinutes()).padStart(2, "0")}`,
        );
      }}
    />
  );
}
