import { Text } from "nitro-ui-renderer";

import { ActivityIndicator } from "./ActivityIndicator.tsx";
import { Icon } from "./Icon.tsx";
import { Pressable } from "./Pressable.tsx";
import { type Theme, useTheme } from "./theme.ts";
import { MIN_TOUCH_TARGET } from "./touchTarget.ts";
import { useTextRoles } from "./typography.ts";

export type ButtonTone = "primary" | "secondary" | "danger" | "text" | "contrast";

function toneColors(theme: Theme, tone: ButtonTone) {
  switch (tone) {
    case "primary":
      return { background: theme.primary, foreground: theme.primaryForeground };
    case "secondary":
      return {
        background: theme.secondaryButton,
        foreground: theme.secondaryButtonForeground,
        border: theme.variables["--color-secondary-border"],
      };
    case "danger":
      return { background: theme.dangerBackground, foreground: theme.danger };
    case "text":
      return { background: undefined, foreground: theme.primaryText };
    case "contrast":
      return { background: theme.foreground, foreground: theme.screen };
  }
}

const BUTTON_SPINNER_LAYOUT = { width: 18, height: 18 } as const;

/** apps/mobile's Button: a capsule in one of its tones, muted while disabled. */
export function Button(props: {
  readonly label: string;
  readonly onPress: () => void;
  readonly tone?: ButtonTone;
  readonly icon?: string;
  readonly disabled?: boolean;
  readonly fullWidth?: boolean;
  readonly compact?: boolean;
  /** Shows a spinner in the icon's place and ignores taps while the action runs. */
  readonly loading?: boolean;
}) {
  const theme = useTheme();
  const size = useTextRoles();
  const disabled = props.disabled === true;
  const height = props.compact ? 40 : MIN_TOUCH_TARGET;
  const tone = props.tone ?? "secondary";
  const colors = toneColors(theme, tone);
  const background = disabled ? theme.subtleStrong : colors.background;
  // The disabled fill can match the card under it, so the edge is what still draws the button.
  const border =
    disabled && tone !== "text" ? theme.variables["--color-secondary-border"] : colors.border;
  const borderWidth = border === undefined ? 0 : 1;
  const paddingX = (props.compact ? 20 : 24) - borderWidth;
  const foreground = disabled ? theme.muted : colors.foreground;
  return (
    <Pressable
      onPress={props.onPress}
      disabled={disabled || props.loading === true}
      layout={{
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "center",
        gap: 8,
        minHeight: height,
        paddingLeft: paddingX,
        paddingRight: paddingX,
        alignSelf: props.fullWidth ? "stretch" : "flex-start",
        borderWidth,
      }}
      style={
        background === undefined
          ? {}
          : { background, cornerRadius: height / 2, borderColor: border }
      }
    >
      {props.loading === true ? (
        <ActivityIndicator layout={BUTTON_SPINNER_LAYOUT} />
      ) : props.icon ? (
        <Icon name={props.icon} size={18} color={foreground} />
      ) : null}
      <Text
        fontSize={size("body")}
        fontWeight="medium"
        color={foreground}
        textAlign="center"
        layout={{ flexShrink: 1 }}
      >
        {props.label}
      </Text>
    </Pressable>
  );
}

/** The action at the end of a row: plain text, so the row stays the thing you read. */
export function RowButton(props: {
  readonly label: string;
  /** The one thing to do next, such as Sign in; the rest stays quiet. */
  readonly primary?: boolean;
  readonly disabled?: boolean;
  readonly onPress: () => void;
}) {
  const theme = useTheme();
  const disabled = props.disabled === true;
  return (
    <Pressable
      onPress={props.onPress}
      disabled={disabled}
      layout={{ minHeight: 44, justifyContent: "center", paddingLeft: 12 }}
      style={{ opacity: disabled ? 0.45 : 1 }}
    >
      <Text
        fontSize={15}
        color={props.primary === true ? theme.primaryText : theme.secondary}
        numberOfLines={1}
      >
        {props.label}
      </Text>
    </Pressable>
  );
}
