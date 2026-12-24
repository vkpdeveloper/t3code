import { Chip } from "../../components/ui/Chip";
import { PullRequestSectionHeading } from "./PullRequestSectionHeading";
import type { PullRequestListEntry, PullRequestSummary } from "@t3tools/contracts/pullRequest";
import { T, useGT, useMessages } from "gt-react-native";
import { useAtomValue } from "@effect/atom-react";
import { View } from "react-native";
import { composerPullRequests } from "../../state/pull-requests";
import { PullRequestCardGroup, PullRequestCardRow } from "./PullRequestControls";
import { PullRequestStackCard } from "./PullRequestStackCard";
import { type PullRequestParams, pullRequestTarget } from "./usePullRequestDiff";
import { usePullRequestConnected } from "./usePullRequestConnected";
import type { PullRequestStackState } from "./usePullRequestStack";
import { pullRequestListReviewStatus } from "./pullRequestList";
import { PullRequestGlyph } from "./pullRequestGlyphs";

export function PullRequestOverviewLoading({
  summary,
  params,
  stack,
}: {
  readonly summary: PullRequestListEntry | PullRequestSummary;
  readonly params: PullRequestParams;
  readonly stack: PullRequestStackState;
}) {
  const gt = useGT();
  const m = useMessages();
  const review = pullRequestListReviewStatus(
    {
      reviewDecision: summary.reviewDecision ?? undefined,
      viewerReviewRequested: "viewerReviewRequested" in summary && summary.viewerReviewRequested,
    },
    m,
  );
  const conflicting = summary.mergeability === "conflicting";
  const clean = summary.mergeability === "mergeable";
  const labels = "labels" in summary ? summary.labels : [];
  const connected = usePullRequestConnected(params.environmentId);
  const canSetLabels = useAtomValue(
    composerPullRequests.setLabels.permissionAtom(pullRequestTarget(params).environmentId),
  );
  const canLabel = connected && canSetLabels;
  return (
    <View
      className="gap-5"
      accessibilityLabel={gt`Loading pull request details`}
      accessibilityState={{ busy: true }}
    >
      <PullRequestStackCard params={params} state={stack} />
      <PullRequestCardGroup>
        <PullRequestCardRow
          compact
          title={
            summary.checksState === "passing"
              ? gt`Checks completed`
              : summary.checksState === "failing"
                ? gt`Checks failing`
                : summary.checksState === "pending"
                  ? gt`Checks running`
                  : gt({ context: "CI checks row" })`Checks`
          }
          icon={
            summary.checksState === "passing"
              ? "checkmark.circle"
              : summary.checksState === "failing"
                ? "exclamationmark.circle"
                : "clock"
          }
          tint={
            summary.checksState === "passing"
              ? "accent-adaptive-emerald-600-400"
              : summary.checksState === "failing"
                ? "accent-danger-foreground"
                : "accent-icon-muted"
          }
        >
          <View className="h-3 w-16 rounded bg-foreground/[0.08]" />
        </PullRequestCardRow>
        <PullRequestCardRow
          compact
          title={review?.accessibleLabel ?? gt`Reviews`}
          icon={review?.icon ?? "bubble.left"}
          tint={review?.tint}
        >
          <View className="h-3 w-20 rounded bg-foreground/[0.08]" />
        </PullRequestCardRow>
        <PullRequestCardRow
          compact
          title={
            conflicting
              ? gt`Conflicts with ${{ branch: summary.baseBranch }}`
              : clean
                ? gt`No conflicts with ${{ branch: summary.baseBranch }}`
                : gt({ context: "git branch" })`Branch`
          }
          icon={
            conflicting ? PullRequestGlyph.conflicting : clean ? "checkmark.circle" : "arrow.branch"
          }
          tint={
            conflicting
              ? "accent-danger-foreground"
              : clean
                ? "accent-adaptive-emerald-600-400"
                : undefined
          }
        />
        <View className="border-t border-border-subtle p-3">
          <View className="h-11 rounded-xl bg-foreground/[0.08]" />
        </View>
      </PullRequestCardGroup>
      {labels.length > 0 || canLabel ? (
        <View className="flex-row flex-wrap gap-2">
          {labels.map((label) => (
            <Chip key={label.name} label={label.name} size="small" />
          ))}
          {canLabel ? <View className="h-6 w-24 rounded-2xl bg-foreground/[0.08]" /> : null}
        </View>
      ) : null}
      <View className="gap-3">
        <PullRequestSectionHeading>
          <T>Description</T>
        </PullRequestSectionHeading>
        <View className="gap-3 py-1">
          <View className="h-4 w-full rounded bg-foreground/[0.08]" />
          <View className="h-4 w-full rounded bg-foreground/[0.08]" />
          <View className="h-4 w-3/4 rounded bg-foreground/[0.08]" />
        </View>
      </View>
    </View>
  );
}
