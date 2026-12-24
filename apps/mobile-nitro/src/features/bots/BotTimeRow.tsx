import { msg } from "gt-i18n";

import { useMessages } from "../../i18n/messages.ts";
import { pickTime } from "../../ui/uikit.ts";
import { formatTime } from "../settings/scheduledTaskForm.ts";
import { BotValueRow } from "./BotFormFields.tsx";

/** A time of day ("HH:MM") at the end of its row; a tap opens the system's time picker. */
export function BotTimeRow(props: {
  readonly label: string;
  readonly value: string;
  readonly disabled: boolean;
  readonly onChange: (time: string) => void;
}) {
  const m = useMessages();
  const pick = async () => {
    const time = await pickTime({
      title: props.label,
      confirmText: m(msg("Done")),
      initial: props.value,
    });
    if (time !== undefined) props.onChange(time);
  };
  return (
    <BotValueRow
      label={props.label}
      value={formatTime(props.value)}
      chevron="right"
      disabled={props.disabled}
      onPress={() => void pick()}
    />
  );
}
