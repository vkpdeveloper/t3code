import { useAtomValue } from "@effect/atom-react";
import {
  beginIssueCommentPost,
  editIssueCommentDraft,
  finishIssueCommentPost,
  issueCommentDraftAtom,
} from "@t3tools/client-runtime/state/issues";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { IssueComment, IssueCommentAudience } from "@t3tools/contracts/issue";
import { msg } from "gt-i18n";
import { type RefObject, useRef, useState } from "react";
import { Platform } from "nitro-ui-core";
import { LiquidGlassView } from "nitro-ui-glass";
import { Text, type TextInputRef, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { Icon } from "../../ui/Icon.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useSafeArea } from "../../ui/safeArea.ts";
import { TextInput } from "../../ui/TextInput.tsx";
import { useTheme } from "../../ui/theme.ts";
import { ComposerBackdrop } from "../thread/Composer.tsx";

const COMPOSER_MIN_HEIGHT = 52;
const SEND_SIZE = 40;
const SEND_TARGET = 48;

/**
 * apps/mobile's IssueCommentComposer: the comment box at the foot of an issue. The draft lives in
 * client-runtime, so it survives leaving the issue. With audiences, each comment is an internal
 * note unless the viewer picks a reply to the customer. `blocked` replaces the editor with the
 * reason. Inside a `KeyboardInset` it rides the keyboard.
 */
export function IssueCommentComposer(props: {
  readonly environmentId: EnvironmentId;
  readonly issueUrl: string;
  readonly blocked: string | null;
  /** The screen focuses it to start a reply. */
  readonly inputRef: RefObject<TextInputRef | null>;
  /** The comment this one answers; the screen sends it as the parent. */
  readonly replyTo: IssueComment | null;
  readonly onCancelReply: () => void;
  readonly audiences: boolean;
  readonly bottomInset: number;
  /** Resolves true once the comment is posted, which clears the draft; the screen shows errors. */
  readonly onSubmit: (body: string, audience?: IssueCommentAudience) => Promise<boolean>;
}) {
  const m = useMessages();
  const theme = useTheme();
  const sides = useSafeArea("left", "right");
  const draftAtom = issueCommentDraftAtom(props.environmentId, props.issueUrl);
  const { audience, body: draft, posting } = useAtomValue(draftAtom);
  // Read once: the field is uncontrolled, and a restored draft lands in it on mount.
  const [initialDraft] = useState(draft);
  const sending = useRef(false);
  const canSend = props.blocked === null && !posting && draft.trim() !== "";
  const internal = props.audiences && audience === "internal";

  const send = () => {
    if (!canSend || sending.current) return;
    const pending = beginIssueCommentPost(appAtomRegistry, draftAtom);
    if (pending === null) return;
    sending.current = true;
    void props
      .onSubmit(pending.body, props.audiences ? pending.audience : undefined)
      .then((sent) => {
        sending.current = false;
        finishIssueCommentPost(appAtomRegistry, draftAtom, pending, sent);
        if (!sent) return;
        props.inputRef.current?.setText("");
        props.inputRef.current?.blur();
      });
  };

  const audienceLabel =
    audience === "internal" ? m(msg("Internal note")) : m(msg("Reply to customer"));
  return (
    <View
      layout={{
        position: "absolute",
        left: sides.left + 12,
        right: sides.right + 12,
        bottom: props.bottomInset + 8,
      }}
    >
      <ComposerBackdrop bottom={props.bottomInset + 8} />
      <LiquidGlassView
        style={{
          cornerRadius: props.audiences || props.replyTo !== null ? 24 : COMPOSER_MIN_HEIGHT / 2,
          ...(internal
            ? {
                background: theme.warningBackground,
                borderWidth: 1,
                borderColor: theme.warningBorder,
              }
            : Platform.OS === "android"
              ? {
                  background: theme.composerSurface,
                  borderWidth: 1,
                  borderColor: theme.composerBorder,
                }
              : {}),
        }}
        layout={{ minHeight: COMPOSER_MIN_HEIGHT, padding: 2, gap: 2 }}
      >
        {props.blocked === null && props.replyTo !== null ? (
          <View
            layout={{
              flexDirection: "row",
              alignItems: "center",
              gap: 6,
              paddingLeft: 12,
            }}
          >
            <Icon name="arrow.uturn.backward" size={11} color={theme.iconMuted} />
            <Text
              fontSize={12}
              color={theme.secondary}
              numberOfLines={1}
              iosRenderer="label"
              layout={{ flex: 1 }}
            >
              {m(
                msg`Replying to ${{ name: props.replyTo.author?.login ?? m(msg("Unknown author")) }}`,
              )}
            </Text>
            <Pressable
              onPress={() => {
                if (!posting) props.onCancelReply();
              }}
              layout={{
                width: SEND_TARGET,
                height: SEND_SIZE,
                justifyContent: "center",
                alignItems: "center",
              }}
              style={{ cornerRadius: SEND_SIZE / 2 }}
            >
              <Icon name="xmark" size={12} color={theme.iconMuted} />
            </Pressable>
          </View>
        ) : null}
        <View layout={{ flexDirection: "row", alignItems: "flex-end", gap: 4 }}>
          {props.blocked !== null ? (
            <Text
              fontSize={16}
              color={theme.secondary}
              numberOfLines={1}
              iosRenderer="label"
              layout={{ flex: 1, paddingLeft: 12, height: SEND_TARGET }}
            >
              {props.blocked}
            </Text>
          ) : (
            <TextInput
              ref={props.inputRef}
              multiline
              defaultValue={initialDraft}
              placeholder={
                props.replyTo === null ? m(msg("Leave a comment")) : m(msg("Write a reply"))
              }
              onTextChanged={(change) =>
                editIssueCommentDraft(appAtomRegistry, draftAtom, { body: change.text })
              }
              layout={{
                flex: 1,
                height: undefined,
                minHeight: SEND_TARGET,
                maxHeight: 148,
                paddingLeft: 12,
                paddingTop: 14,
                paddingBottom: 13,
              }}
              style={{ background: theme.screenClear }}
            />
          )}
          {props.audiences && props.blocked === null ? null : (
            <SendButton canSend={canSend} posting={posting} onPress={send} />
          )}
        </View>
        {props.audiences && props.blocked === null ? (
          <View layout={{ flexDirection: "row", alignItems: "center", paddingLeft: 4 }}>
            <View
              layout={{
                flexDirection: "row",
                alignItems: "center",
                gap: 4,
                height: SEND_SIZE,
                paddingLeft: 14,
                paddingRight: 14,
              }}
              style={{ background: theme.groupedCard, cornerRadius: SEND_SIZE / 2 }}
            >
              <Text fontSize={13} fontWeight="medium" color={theme.foreground}>
                {audienceLabel}
              </Text>
              <Icon name="chevron.up.chevron.down" size={10} color={theme.iconMuted} />
              <MenuOverlay
                accessibilityTitle={m(msg("Comment audience"))}
                items={[
                  {
                    id: "internal",
                    title: m(msg("Internal note")),
                    group: m(msg("Comment audience")),
                    on: audience === "internal",
                    disabled: posting,
                  },
                  {
                    id: "public",
                    title: m(msg("Reply to customer")),
                    group: m(msg("Comment audience")),
                    on: audience === "public",
                    disabled: posting,
                  },
                ]}
                onSelect={(id) => {
                  if (id === "internal" || id === "public")
                    editIssueCommentDraft(appAtomRegistry, draftAtom, { audience: id });
                }}
              />
            </View>
            <View layout={{ flex: 1 }} />
            <SendButton canSend={canSend} posting={posting} onPress={send} />
          </View>
        ) : null}
      </LiquidGlassView>
    </View>
  );
}

function SendButton(props: {
  readonly canSend: boolean;
  readonly posting: boolean;
  readonly onPress: () => void;
}) {
  const theme = useTheme();
  return (
    <Pressable
      onPress={props.onPress}
      layout={{
        width: SEND_TARGET,
        height: SEND_TARGET,
        justifyContent: "center",
        alignItems: "center",
      }}
      style={{ cornerRadius: SEND_TARGET / 2 }}
    >
      <View
        layout={{
          width: SEND_SIZE,
          height: SEND_SIZE,
          justifyContent: "center",
          alignItems: "center",
        }}
        style={{
          background: props.canSend ? theme.primary : theme.groupedCard,
          cornerRadius: SEND_SIZE / 2,
        }}
      >
        <Icon
          name={props.posting ? "ellipsis" : "arrow.up"}
          size={17}
          color={props.canSend ? theme.primaryForeground : theme.tertiary}
        />
      </View>
    </Pressable>
  );
}
