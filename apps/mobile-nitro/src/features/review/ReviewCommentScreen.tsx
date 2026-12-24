import { useAtomValue } from "@effect/atom-react";
import {
  getReviewUnifiedLineNumber,
  getSelectedReviewCommentLines,
  isFileReviewSectionId,
} from "@t3tools/shared/reviewCommentFormat";
import { msg, plural, part } from "gt-i18n";
import { useEffect, useState } from "react";
import { Platform } from "nitro-ui-core";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { DetailRoutes } from "../../routes.ts";
import {
  clearDraftAttachments,
  pickDraftAttachments,
  previewDraftAttachments,
  readDraftAttachments,
  removeDraftAttachment,
  restoreDraftAttachments,
  takeDraftAttachments,
  useDraftAttachments,
} from "../../state/composerAttachments.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { addReviewComment } from "../../state/reviewComments.ts";
import { Button } from "../../ui/Button.tsx";
import { NavigationBar } from "../../ui/NavigationBar.tsx";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { TextInput } from "../../ui/TextInput.tsx";
import { useTheme } from "../../ui/theme.ts";
import { alert, dismissKeyboard } from "../../ui/uikit.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { PrimaryButton } from "../pull-requests/PullRequestUI.tsx";
import { AttachmentStrip } from "../thread/AttachmentStrip.tsx";
import { createNativeReviewDiffTheme } from "./nativeReviewDiffAdapter.ts";
import {
  EMPTY_REVIEW_COMMENT_SELECTION,
  reviewCommentSelectionAtom,
} from "./reviewCommentSelection.ts";

const PREVIEW_MAX_LINES = 8;

/**
 * apps/mobile's ReviewCommentComposerSheet: the selected lines, a comment and images, added to the
 * thread's next message. Images wait in their own draft until the comment is added.
 */
export function ReviewCommentScreen() {
  const m = useMessages();
  const theme = useTheme();
  const dark = theme.appearance === "dark";
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const params = useRoute().params as DetailRoutes["ThreadReviewComment"];
  const target = useAtomValue(reviewCommentSelectionAtom).target;
  const [comment, setComment] = useState("");
  const diffTheme = createNativeReviewDiffTheme(theme, dark);
  const { environmentId } = params;
  // The thread composer's draft key (Composer's draftKeyOf), and this screen's own beside it.
  const threadDraftKey = `${params.environmentId}:${params.threadId}`;
  const draftKey = `review-comment:${threadDraftKey}`;
  const attachments = useDraftAttachments(draftKey);
  useEffect(() => () => clearDraftAttachments(draftKey, environmentId), [draftKey, environmentId]);

  if (target === null) {
    return (
      <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
        <NavigationBar title={{ text: m(msg("Add comment")) }} />
        <ListMessage
          icon="text.bubble"
          title={m(msg("No selection"))}
          detail={m(msg("Select a diff line or range first."))}
        />
      </View>
    );
  }

  const lines = getSelectedReviewCommentLines(target);
  const first = lines[0] === undefined ? null : getReviewUnifiedLineNumber(lines[0]);
  const last = lines.at(-1) === undefined ? null : getReviewUnifiedLineNumber(lines.at(-1)!);
  const selectionLabel =
    lines.length === 1
      ? first !== null
        ? m(msg`Line ${{ line: first }}`)
        : m(msg("File comment"))
      : first !== null && last !== null && first < last
        ? m(msg`Lines ${{ first }}-${{ last }}`)
        : m(
            msg`${plural({ count: lines.length }, { one: part`${{ count: lines.length }} lines selected`, other: part`${{ count: lines.length }} lines selected` })}`,
          );
  const isFileTarget = isFileReviewSectionId(target.sectionId);
  const canSubmit = comment.trim().length > 0;
  const quoteIcon = Platform.OS === "ios" ? "quote.bubble" : "text.bubble";

  const commit = (text: string) => {
    dismissKeyboard();
    if (!addReviewComment(params, target, text)) {
      alert(
        m(msg("Too many context items")),
        m(msg("Remove some context from the draft and try again.")),
      );
      return;
    }
    const images = readDraftAttachments(draftKey);
    if (images.length > 0) {
      // Their uploads are held while they move, so the thread's draft joins them.
      const release = takeDraftAttachments(draftKey, environmentId, images);
      restoreDraftAttachments(threadDraftKey, environmentId, [
        ...readDraftAttachments(threadDraftKey),
        ...images,
      ]);
      release();
    }
    appAtomRegistry.set(reviewCommentSelectionAtom, EMPTY_REVIEW_COMMENT_SELECTION);
    navigation.goBack();
  };

  const submit = () => {
    if (!canSubmit) return;
    commit(comment);
  };

  const quote = () => {
    commit(comment);
  };

  return (
    <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
      <NavigationBar title={{ text: m(msg("Add comment")), subtitle: selectionLabel }} />
      <ScrollPage
        lazy
        gap={12}
        paddingTop={16}
        paddingBottom={24}
        paddingHorizontal={16}
        background={theme.screen}
      >
        <Text
          key="path"
          fontSize={13}
          color={theme.secondary}
          numberOfLines={2}
          layout={{ paddingLeft: 4 }}
        >
          {target.filePath}
        </Text>
        <View
          key="preview"
          layout={{ overflow: "hidden", paddingTop: 6, paddingBottom: 6 }}
          style={{ background: diffTheme.background, cornerRadius: 18 }}
        >
          {lines.slice(0, PREVIEW_MAX_LINES).map((line) => (
            <View
              key={line.id}
              layout={{ flexDirection: "row", gap: 8, paddingLeft: 10, paddingRight: 10 }}
              style={
                line.change === "add"
                  ? { background: diffTheme.addBackground }
                  : line.change === "delete"
                    ? { background: diffTheme.deleteBackground }
                    : {}
              }
            >
              <Text
                fontSize={12}
                color={diffTheme.mutedText}
                layout={{ width: 36 }}
                textAlign="end"
              >
                {String(getReviewUnifiedLineNumber(line) ?? "")}
              </Text>
              <Text
                fontSize={12}
                color={diffTheme.text}
                numberOfLines={1}
                iosRenderer="label"
                layout={{ flex: 1 }}
              >
                {isFileTarget
                  ? line.content
                  : `${line.change === "add" ? "+" : line.change === "delete" ? "-" : " "} ${line.content}`}
              </Text>
            </View>
          ))}
          {lines.length > PREVIEW_MAX_LINES ? (
            <Text
              fontSize={12}
              color={diffTheme.mutedText}
              layout={{ paddingLeft: 54, paddingTop: 4 }}
            >
              {m(
                msg`${plural({ count: lines.length - PREVIEW_MAX_LINES }, { one: part`${{ count: lines.length - PREVIEW_MAX_LINES }} more line`, other: part`${{ count: lines.length - PREVIEW_MAX_LINES }} more lines` })}`,
              )}
            </Text>
          ) : null}
        </View>
        <Text key="label" fontSize={12} color={theme.secondary} layout={{ paddingLeft: 16 }}>
          {m(msg({ context: "noun, field label" })`Comment`)}
        </Text>
        <View
          key="input"
          style={{ background: theme.groupedCard, cornerRadius: 20 }}
          layout={{ paddingLeft: 16, paddingRight: 16, paddingTop: 8, paddingBottom: 8 }}
        >
          <TextInput
            multiline
            defaultValue=""
            placeholder={m(msg("Leave a comment..."))}
            onTextChanged={(change) => setComment(change.text)}
            layout={{ height: undefined, minHeight: 132, maxHeight: 320 }}
            style={{ background: theme.screenClear }}
          />
          {attachments.length > 0 ? (
            <View layout={{ paddingTop: 8, paddingBottom: 4 }}>
              <AttachmentStrip
                environmentId={environmentId}
                attachments={attachments}
                queued={[]}
                enabled
                onRemove={(id) => removeDraftAttachment(draftKey, environmentId, id)}
                onRemoveQueued={() => {}}
                onPreview={(id) => previewDraftAttachments(attachments, id)}
                onPreviewQueued={() => {}}
              />
            </View>
          ) : null}
        </View>
        <Button
          key="add-image"
          label={m(msg("Add image"))}
          icon="plus"
          onPress={() =>
            void pickDraftAttachments({
              key: draftKey,
              environmentId,
              source: "media",
              readExistingCount: () => 0,
            })
          }
        />
        <View key="actions" layout={{ flexDirection: "row", gap: 8 }}>
          <View layout={{ flex: 1 }}>
            <Button
              label={m(msg({ context: "verb, quotes selected code into the prompt" })`Quote`)}
              icon={quoteIcon}
              tone="secondary"
              fullWidth
              onPress={quote}
            />
          </View>
          <View layout={{ flex: 1 }}>
            <PrimaryButton
              tone="primary"
              label={m(msg({ context: "verb, submit button" })`Comment`)}
              enabled={canSubmit}
              onPress={submit}
            />
          </View>
        </View>
      </ScrollPage>
    </View>
  );
}
