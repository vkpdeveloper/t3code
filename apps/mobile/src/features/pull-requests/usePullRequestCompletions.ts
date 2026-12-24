import { EnvironmentId, ProjectId } from "@t3tools/contracts/baseSchemas";
import type { IssueCandidatesInput } from "@t3tools/contracts/issue";
import {
  debouncedPullRequestCompletionSearch,
  detectPullRequestComposerTrigger,
  insertPullRequestCompletion,
  pullRequestCompletionKey,
  pullRequestCompletions,
  type PullRequestCompletion,
  type PullRequestCompletionSupport,
} from "@t3tools/shared/pullRequestComposerTrigger";
import { useState } from "react";
import type { TextInputSelectionChangeEvent } from "react-native";
import { issueEnvironment } from "../../state/issues";
import { composerPullRequests } from "../../state/pull-requests";
import { useEnvironmentQuery } from "../../state/query";
import { useDebouncedValue } from "../../state/queries";

const COMPLETION_SUGGESTION_LIMIT = 6;

type Selection = { readonly start: number; readonly end: number };

/** Completes `@login`, `#123` and GitLab `!123` in a pull request or issue text input. */
export function usePullRequestCompletions(input: {
  readonly environmentId: string;
  readonly projectId: string;
  readonly value: string;
  readonly onChangeValue: (value: string) => void;
  /** What the pull request's host completes (its `capabilities`); null where the field takes none. */
  readonly support: PullRequestCompletionSupport | null;
  /** An issue's field: `@` completes the people its tracker can assign, not the git host's. */
  readonly issue?: IssueCandidatesInput;
}) {
  const [selection, setSelection] = useState<Selection | null>(null);
  // Set only right after an insertion, so the native input keeps its own caret otherwise.
  const [placed, setPlaced] = useState<Selection | null>(null);
  // A mention completed before `)` leaves the caret where it still triggers; the list stays
  // closed there until the text changes.
  const [closed, setClosed] = useState<{ value: string; rangeStart: number } | null>(null);
  if (closed !== null && closed.value !== input.value) setClosed(null);
  const detected =
    input.support === null || selection === null || selection.start !== selection.end
      ? null
      : detectPullRequestComposerTrigger(input.value, selection.start, input.support);
  const trigger =
    closed?.value === input.value && closed.rangeStart === detected?.rangeStart ? null : detected;
  const key = pullRequestCompletionKey(trigger);
  const sentKey = useDebouncedValue(key, 250);
  const sent =
    trigger === null ? undefined : debouncedPullRequestCompletionSearch(trigger, sentKey);
  const environmentId = EnvironmentId.make(input.environmentId);
  // The tracker lists its people once and the shared narrowing filters them as you type.
  const people = useEnvironmentQuery(
    trigger === null || input.issue === undefined
      ? null
      : issueEnvironment.candidates({ environmentId, input: input.issue }),
  );
  const hosted = useEnvironmentQuery(
    trigger === null || input.issue !== undefined
      ? null
      : composerPullRequests.filterOptions({
          environmentId,
          input:
            trigger.kind === "mention"
              ? {
                  kind: "authors",
                  projectId: ProjectId.make(input.projectId),
                  ...(sent ? { query: sent } : {}),
                }
              : {
                  kind: "references",
                  projectId: ProjectId.make(input.projectId),
                  sigil: trigger.sigil,
                  ...(sent ? { query: sent } : {}),
                },
        }),
  );
  // Older answers stay useful while the debounced search catches up, narrowed to what is typed now.
  const candidates =
    input.issue === undefined
      ? pullRequestCompletions(trigger, hosted.data, COMPLETION_SUGGESTION_LIMIT)
      : pullRequestCompletions(
          trigger,
          { authors: people.data?.assignees ?? [], references: [] },
          COMPLETION_SUGGESTION_LIMIT,
        );
  const source = input.issue === undefined ? hosted : people;
  const onSelection = (next: Selection) => {
    setSelection(next);
    setPlaced(null);
  };

  return {
    kind: trigger?.kind ?? null,
    candidates,
    isLoading: source.isPending || (input.issue === undefined && sentKey !== key),
    failed: source.error !== null,
    selection: placed ?? undefined,
    onSelection,
    onSelectionChange: (event: TextInputSelectionChangeEvent) =>
      onSelection(event.nativeEvent.selection),
    onBlur: () => setSelection(null),
    /** Returns the caret after the inserted token, for an editor that owns its selection. */
    select: (completion: PullRequestCompletion) => {
      if (trigger === null) return null;
      const next = insertPullRequestCompletion(input.value, trigger, completion.token);
      const caret = { start: next.cursor, end: next.cursor };
      input.onChangeValue(next.text);
      setClosed(next.stillTriggers ? { value: next.text, rangeStart: trigger.rangeStart } : null);
      setSelection(caret);
      setPlaced(caret);
      return caret;
    },
  };
}
