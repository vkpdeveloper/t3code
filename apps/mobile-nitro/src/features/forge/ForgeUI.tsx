import { themeColorWithAlpha } from "@t3tools/shared/mobileTheme";
import { msg } from "gt-i18n";
import { useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { Platform } from "nitro-ui-core";
import { LiquidGlassView } from "nitro-ui-glass";
import { Text, type TextInputRef, View } from "nitro-ui-renderer";
import { useMessages } from "../../i18n/messages.ts";
import { ActivityIndicator } from "../../ui/ActivityIndicator.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { TextInput } from "../../ui/TextInput.tsx";
import { type Theme, useTheme, colorWithAlpha } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { useTextRoles } from "../../ui/typography.ts";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { useSafeArea } from "../../ui/safeArea.ts";

/** Placeholders for loading content: the `subtle` tokens nearly match the screen behind them. */
export function skeletonColor(theme: Theme) {
  return themeColorWithAlpha(theme.foreground, 0.08);
}

/** Label names on a tinted pill; colors are the host's six-digit hex when it sends one. */
export function LabelPills(props: {
  readonly labels: ReadonlyArray<{ readonly name: string; readonly color: string | null }>;
  readonly limit?: number;
}) {
  const theme = useTheme();
  const shown = props.limit === undefined ? props.labels : props.labels.slice(0, props.limit);
  if (shown.length === 0) return null;
  return (
    <View layout={{ flexDirection: "row", flexWrap: "wrap", gap: 6 }}>
      {shown.map((label) => {
        const color = labelColor(label.color);
        return (
          <View
            key={label.name}
            layout={{
              flexDirection: "row",
              alignItems: "center",
              gap: 5,
              paddingLeft: 8,
              paddingRight: 8,
              paddingTop: 2,
              paddingBottom: 2,
            }}
            style={{
              background: color ? colorWithAlpha(color, 0x24 / 255) : theme.groupedCard,
              cornerRadius: 10,
            }}
          >
            {color ? (
              <View
                layout={{ width: 6, height: 6 }}
                style={{ background: color, cornerRadius: 3 }}
              />
            ) : null}
            <Text fontSize={12} color={theme.secondary} numberOfLines={1} iosRenderer="label">
              {label.name}
            </Text>
          </View>
        );
      })}
    </View>
  );
}

export function labelColor(color: string | null) {
  const hex = color?.replace(/^#/, "");
  return hex && /^[\da-f]{6}$/i.test(hex) ? `#${hex}` : null;
}

/** A centred message for empty, loading and failed lists. The `ellipsis` icon means loading. */
export function ListMessage(props: {
  readonly icon: string;
  readonly title: string;
  readonly detail?: string;
  readonly actionLabel?: string;
  readonly onAction?: () => void;
  /** Offers "Try again" for a load that failed. */
  readonly onRetry?: (() => void) | undefined;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <View
      layout={{ paddingTop: 96, paddingLeft: 32, paddingRight: 32, alignItems: "center", gap: 8 }}
    >
      {props.icon === "ellipsis" ? (
        <ActivityIndicator layout={{ width: 32, height: 32 }} />
      ) : (
        <Icon name={props.icon} size={32} color={theme.tertiary} />
      )}
      <Text
        fontSize={size("headline")}
        fontWeight="semibold"
        color={theme.foreground}
        numberOfLines={0}
        textAlign="center"
        layout={{ marginTop: 8 }}
      >
        {props.title}
      </Text>
      {props.detail ? (
        <Text
          fontSize={size("footnote")}
          color={theme.secondary}
          numberOfLines={0}
          textAlign="center"
        >
          {props.detail}
        </Text>
      ) : null}
      {props.actionLabel !== undefined && props.onAction !== undefined ? (
        <TextButton label={props.actionLabel} onPress={props.onAction} color={theme.primaryText} />
      ) : props.onRetry !== undefined ? (
        <TextButton label={m(msg("Try again"))} onPress={props.onRetry} color={theme.primaryText} />
      ) : null}
    </View>
  );
}

/** A full-width text button, for "Load more" and the like. */
export function TextButton(props: {
  readonly label: string;
  readonly onPress: () => void;
  readonly busy?: boolean;
  readonly color?: string;
}) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <Pressable
      onPress={props.onPress}
      disabled={props.busy === true}
      layout={{
        minHeight: MIN_TOUCH_TARGET,
        alignItems: "center",
        justifyContent: "center",
        paddingLeft: 16,
        paddingRight: 16,
      }}
      style={{ cornerRadius: 12 }}
    >
      <Text
        fontSize={size("body")}
        fontWeight="semibold"
        color={
          props.busy === true ? theme.tertiary : (props.color ?? theme.secondaryButtonForeground)
        }
      >
        {props.busy === true ? m(msg("Loading…")) : props.label}
      </Text>
    </Pressable>
  );
}

const COMPOSER_MIN_HEIGHT = 52;
const SEND_SIZE = 40;
const SEND_OVERHANG = (MIN_TOUCH_TARGET - SEND_SIZE) / 2;

/**
 * A glass comment box pinned to the screen's bottom; inside a `KeyboardInset` it rides the
 * keyboard. `onSend` resolves to an error message, or null once the comment is posted.
 */
export function CommentComposer(props: {
  readonly placeholder: string;
  /** Defaults to the bottom safe area. */
  readonly bottomInset?: number;
  /** The caller's saved text, which `onDraftChange` keeps up to date. */
  readonly savedDraft?: string;
  /** Why the caller could not read or save it. */
  readonly draftError?: string | null;
  readonly onDraftChange?: (text: string) => void;
  readonly onSend: (body: string) => Promise<string | null>;
}) {
  const theme = useTheme();
  const m = useMessages();
  const sides = useSafeArea("left", "right");
  const bottomInset = useBottomInset();
  const input = useRef<TextInputRef>(null);
  const [draft, setDraft] = useState(props.savedDraft ?? "");
  const draftRef = useRef(draft);
  // `setText` waits for a composing word to end; the input then reports its old text once more.
  const replacing = useRef(false);
  const [sending, setSending] = useState(false);
  const [sendError, setError] = useState<string | null>(null);
  const error = sendError ?? props.draftError ?? null;
  const canSend = draft.trim() !== "" && !sending;

  const replaceText = (text: string) => {
    draftRef.current = text;
    setDraft(text);
    replacing.current = input.current?.markedTextRange !== undefined;
    input.current?.setText(text);
    if (replacing.current) input.current?.blur();
  };

  const showSavedDraft = useEffectEvent((text: string) => {
    if (text !== draftRef.current) replaceText(text);
  });

  // The native input owns its text, so a draft the caller loads or clears is pushed in.
  useLayoutEffect(() => {
    if (props.savedDraft !== undefined) showSavedDraft(props.savedDraft);
  }, [props.savedDraft]);

  const send = () => {
    if (!canSend) return;
    const body = draft;
    setSending(true);
    setError(null);
    void props.onSend(body).then((failure) => {
      setSending(false);
      if (failure !== null) {
        setError(failure);
        return;
      }
      // Already empty when the caller cleared its saved draft first.
      if (draftRef.current !== body && draftRef.current !== "") return;
      replaceText("");
      input.current?.blur();
    });
  };

  return (
    <View
      layout={{
        position: "absolute",
        left: sides.left + 12,
        right: sides.right + 12,
        bottom: (props.bottomInset ?? bottomInset) + 8,
        gap: 6,
      }}
    >
      {error === null ? null : (
        <Text
          fontSize={13}
          color={theme.danger}
          numberOfLines={0}
          layout={{ paddingLeft: 16, paddingRight: 16 }}
        >
          {error}
        </Text>
      )}
      <LiquidGlassView
        style={{
          cornerRadius: COMPOSER_MIN_HEIGHT / 2,
          ...(Platform.OS === "android"
            ? {
                background: theme.composerSurface,
                borderWidth: 1,
                borderColor: theme.composerBorder,
              }
            : {}),
        }}
        layout={{
          flexDirection: "row",
          alignItems: "flex-end",
          minHeight: COMPOSER_MIN_HEIGHT,
          paddingLeft: 14,
          paddingRight: 6 - SEND_OVERHANG,
          paddingTop: 6 - SEND_OVERHANG,
          paddingBottom: 6 - SEND_OVERHANG,
          gap: 8 - SEND_OVERHANG,
        }}
      >
        <TextInput
          ref={input}
          multiline
          defaultValue={draft}
          placeholder={props.placeholder}
          onTextChanged={(change) => {
            if (replacing.current) {
              replacing.current = change.markedTextRange !== undefined;
              return;
            }
            draftRef.current = change.text;
            setDraft(change.text);
            props.onDraftChange?.(change.text);
          }}
          layout={{
            flex: 1,
            height: undefined,
            minHeight: SEND_SIZE,
            maxHeight: 140,
            marginTop: SEND_OVERHANG,
            marginBottom: SEND_OVERHANG,
            paddingTop: 10,
            paddingBottom: 9,
          }}
          style={{ background: theme.screenClear }}
        />
        <Pressable
          onPress={send}
          accessibilityTitle={m(msg("Post comment"))}
          layout={{
            width: MIN_TOUCH_TARGET,
            height: MIN_TOUCH_TARGET,
            justifyContent: "center",
            alignItems: "center",
          }}
          style={{ cornerRadius: MIN_TOUCH_TARGET / 2 }}
        >
          <View
            layout={{
              width: SEND_SIZE,
              height: SEND_SIZE,
              justifyContent: "center",
              alignItems: "center",
            }}
            style={{
              background: canSend ? theme.primary : theme.groupedCard,
              cornerRadius: SEND_SIZE / 2,
            }}
          >
            {sending ? (
              <ActivityIndicator layout={{ width: 20, height: 20 }} />
            ) : (
              <Icon
                name="arrow.up"
                size={17}
                color={canSend ? theme.primaryForeground : theme.tertiary}
              />
            )}
          </View>
        </Pressable>
      </LiquidGlassView>
    </View>
  );
}
