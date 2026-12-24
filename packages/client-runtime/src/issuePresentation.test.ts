import type { IssueDetail, IssueState, IssueComment } from "@t3tools/contracts/issue";
import { describe, expect, it } from "vite-plus/test";
import { issueWriteAccess, threadIssueComments } from "./issuePresentation.ts";

const workflow: ReadonlyArray<IssueState> = [
  { category: "open", name: "Backlog" },
  { category: "open", name: "Todo" },
  { category: "open", name: "In Progress" },
  { category: "closed", name: "Done", closeReason: "completed" },
  { category: "closed", name: "Canceled", closeReason: "canceled" },
  { category: "closed", name: "Duplicate", closeReason: "duplicate" },
];

function issue(overrides: { writable?: boolean; setState?: boolean; states?: typeof workflow }) {
  return {
    writable: overrides.writable ?? true,
    state: { category: "open", name: "Todo" },
    states: overrides.states ?? workflow,
    capabilities: {},
    viewerPermissions: { setState: overrides.setState ?? true },
  } as unknown as IssueDetail;
}

describe("issueWriteAccess", () => {
  it("offers no state when the issue cannot be moved", () => {
    expect(issueWriteAccess(issue({ setState: false }), true).states).toEqual([]);
    expect(issueWriteAccess(issue({ writable: false }), true).states).toEqual([]);
    expect(issueWriteAccess(issue({}), false).states).toEqual([]);
    expect(issueWriteAccess(issue({ states: [] }), true).states).toEqual([]);
  });
});

describe("threadIssueComments", () => {
  const comment = (id: string, createdAt: string, parentId?: string): IssueComment => ({
    id,
    author: null,
    body: id,
    createdAt,
    url: null,
    ...(parentId === undefined ? {} : { parentId }),
  });

  it("nests loaded replies oldest first and keeps a reply to an unloaded parent on its own", () => {
    const { topLevel, repliesByParent } = threadIssueComments([
      comment("orphan", "2026-11-01T00:00:00Z", "older-page"),
      comment("parent", "2026-11-01T01:00:00Z"),
      comment("late", "2026-11-01T03:00:00Z", "parent"),
      comment("early", "2026-11-01T02:00:00Z", "parent"),
    ]);
    expect(topLevel.map((entry) => entry.id)).toEqual(["orphan", "parent"]);
    expect(repliesByParent.get("parent")?.map((entry) => entry.id)).toEqual(["early", "late"]);
  });
});
