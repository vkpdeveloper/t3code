import { useNavigation, type StaticScreenProps } from "@react-navigation/native";
import type { IssueComment } from "@t3tools/contracts/issue";
import { useGT, useMessages } from "gt-react-native";
import { useRef, useState } from "react";

import { AppText as Text, AppTextInput as TextInput } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { issueEnvironment, refreshIssueLists } from "../../state/issues";
import { useEnvironmentQuery } from "../../state/query";
import { useAtomCommand } from "../../state/use-atom-command";
import { PullRequestCompletionSuggestions } from "../pull-requests/PullRequestCompletionSuggestions";
import { PullRequestSheetContent } from "../pull-requests/PullRequestSheetContent";
import { usePullRequestCompletions } from "../pull-requests/usePullRequestCompletions";
import { issueTarget, type IssueParams } from "./issueParams";
import { issueCommandError, useIssueAccess } from "./issuePresentation";

export type IssueEditParams = IssueParams &
  (
    | { readonly field: "title" | "body" }
    | {
        readonly field: "comment";
        /** Carried along because a comment loaded page by page is not in the cached detail. */
        readonly comment: Pick<IssueComment, "id" | "body">;
      }
  );

export function IssueEditScreen({ route }: StaticScreenProps<IssueEditParams>) {
  const m = useMessages();
  const params = route.params;
  const gt = useGT();
  const navigation = useNavigation();
  const target = issueTarget(params);
  const detailQuery = useEnvironmentQuery(issueEnvironment.detail(target));
  const detail = detailQuery.data;
  const access = useIssueAccess(params, detail);
  const update = useAtomCommand(issueEnvironment.update, { reportFailure: false });
  const updateComment = useAtomCommand(issueEnvironment.updateComment, { reportFailure: false });
  const isTitle = params.field === "title";
  const isComment = params.field === "comment";
  const original =
    params.field === "comment"
      ? params.comment.body
      : detail
        ? isTitle
          ? detail.title
          : detail.body
        : null;
  const [draft, setDraft] = useState<string | null>(null);
  const value = draft ?? original ?? "";
  const completions = usePullRequestCompletions({
    environmentId: params.environmentId,
    projectId: params.projectId,
    value,
    onChangeValue: setDraft,
    support: !isTitle && detail?.capabilities.mentions === true ? { mentions: true } : null,
    issue: target.input,
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const inFlight = useRef(false);
  const allowed = isComment ? access?.comment === true : access?.edit === true;
  const unchanged = draft === null || draft === original;
  const invalid = (isTitle || isComment) && value.trim().length === 0;
  const save = async () => {
    if (!allowed || unchanged || invalid || inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setError(null);
    const failure = issueCommandError(
      params.field === "comment"
        ? await updateComment({
            ...target,
            input: { ...target.input, commentId: params.comment.id, body: value },
          })
        : await update({
            ...target,
            input: { ...target.input, ...(isTitle ? { title: value.trim() } : { body: value }) },
          }),
      m,
    );
    inFlight.current = false;
    setBusy(false);
    if (failure !== null) {
      setError(failure);
      return;
    }
    refreshIssueLists(target.environmentId);
    if (navigation.isFocused()) navigation.goBack();
  };
  return (
    <PullRequestSheetContent
      busy={busy}
      title={isTitle ? gt`Edit title` : isComment ? gt`Edit comment` : gt`Edit description`}
      subtitle={`${detail?.displayKey ?? params.issueKey} · ${params.scope}`}
      footer={
        <Button
          fullWidth
          tone="contrast"
          label={busy ? gt`Saving…` : gt`Save`}
          loading={busy}
          disabled={!allowed || unchanged || invalid || original === null}
          onPress={() => void save()}
        />
      }
    >
      <PullRequestCompletionSuggestions completions={completions} />
      <TextInput
        multiline={!isTitle}
        selection={completions.selection}
        onSelectionChange={completions.onSelectionChange}
        onBlur={completions.onBlur}
        editable={!busy && original !== null}
        autoFocus
        accessibilityLabel={
          isTitle
            ? gt`Issue title`
            : isComment
              ? gt({ context: "noun, field label" })`Comment`
              : gt`Issue description`
        }
        placeholder={isTitle ? gt({ context: "issue title field" })`Title` : gt`Write in Markdown…`}
        placeholderTextColorClassName="accent-foreground-muted"
        maxLength={isTitle ? 1024 : 65536}
        value={value}
        onChangeText={setDraft}
        returnKeyType={isTitle ? "done" : undefined}
        onSubmitEditing={isTitle ? () => void save() : undefined}
        className={
          isTitle
            ? "min-h-12 rounded-[20px] bg-grouped-card px-4 text-base text-foreground"
            : "min-h-48 rounded-[20px] bg-grouped-card p-4 text-base text-foreground"
        }
        style={isTitle ? undefined : { textAlignVertical: "top" }}
      />
      {detail && !allowed ? (
        <Text className="text-xs text-foreground-muted">
          {access?.blocked ??
            (isComment ? gt`You can't edit this comment.` : gt`You can't edit this issue.`)}
        </Text>
      ) : null}
      {error || detailQuery.error ? (
        <Text selectable className="text-sm text-danger-foreground">
          {error ?? detailQuery.error}
        </Text>
      ) : null}
    </PullRequestSheetContent>
  );
}
