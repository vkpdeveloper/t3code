import { ThreadId } from "@t3tools/contracts/baseSchemas";
import type { ThreadPullRequestLink } from "@t3tools/contracts/threadPullRequest";
import * as DateTime from "effect/DateTime";
import { describe, expect, it } from "vite-plus/test";

import {
  type CommandFailure,
  failureSignatures,
  greenPullRequests,
  type NoticeShell,
  normalizeCommand,
  repeatedFailures,
  similarNewSessions,
} from "./workNotices.ts";

const DAY = "2026-12-11T00:00:00.000Z";
const DAY_MS = Date.parse(DAY);

const shell = (id: string, title: string, overrides: Partial<NoticeShell> = {}): NoticeShell => ({
  id: ThreadId.make(id),
  title,
  createdAt: DateTime.makeUnsafe(DAY_MS + 60_000),
  createdBy: "user",
  ...overrides,
});

describe("failureSignatures", () => {
  it("names each failing test across runners", () => {
    const output = [
      "\u001b[31m FAIL \u001b[39m |server| src/a.test.ts > login > redirects",
      "FAILED tests/test_b.py::test_c - AssertionError",
      "--- FAIL: TestD (0.00s)",
      "test e::f ... FAILED",
    ].join("\n");
    expect(failureSignatures("vp test run", output).map((failure) => failure.label)).toEqual([
      "src/a.test.ts > login > redirects",
      "tests/test_b.py::test_c",
      "TestD",
      "e::f",
    ]);
  });

  it("falls back to a check command, and ignores other failing commands", () => {
    expect(failureSignatures("cd /w/a && vp run typecheck 2>&1 | tail -20", "error")).toEqual([
      { key: "command:vp run typecheck", label: "vp run typecheck" },
    ]);
    expect(failureSignatures("grep -rn foo src", "")).toEqual([]);
  });

  it("reads the same command from two worktrees as one", () => {
    expect(normalizeCommand("CI=1 vp test run /wt/one/apps/a.test.ts")).toBe(
      normalizeCommand("vp test run /wt/two/apps/a.test.ts"),
    );
  });
});

describe("repeatedFailures", () => {
  const failure = (threadId: string, key: string, atMs = DAY_MS + 1): CommandFailure => ({
    threadId,
    title: `Session ${threadId}`,
    key,
    label: key.slice(5),
    atMs,
  });

  it("notices a failure in three sessions today, once per set of sessions", () => {
    const notices = repeatedFailures(
      [
        failure("1", "test:a"),
        failure("2", "test:a"),
        failure("2", "test:a"),
        failure("3", "test:a"),
        failure("1", "test:b"),
        failure("2", "test:b"),
        failure("3", "test:b"),
      ],
      DAY_MS,
      DAY,
    );
    expect(notices).toEqual([
      {
        keys: [`failure:${DAY}:test:a`, `failure:${DAY}:test:b`],
        text: 'a, b failed in 3 sessions today: "Session 1", "Session 2", "Session 3".',
      },
    ]);
  });

  it("ignores two sessions and failures from before today", () => {
    expect(
      repeatedFailures(
        [failure("1", "test:a"), failure("2", "test:a"), failure("3", "test:a", DAY_MS - 1)],
        DAY_MS,
        DAY,
      ),
    ).toEqual([]);
  });
});

describe("greenPullRequests", () => {
  const link = (
    snapshot: Partial<NonNullable<ThreadPullRequestLink["snapshot"]>>,
  ): ThreadPullRequestLink => ({
    host: "github.com",
    repository: "acme/app",
    number: 7,
    url: "https://github.com/acme/app/pull/7",
    source: "created",
    linkedAt: "2026-12-01T00:00:00.000Z",
    stack: null,
    snapshot: {
      state: "open",
      title: "Faster login",
      headBranch: "feat/login",
      baseBranch: "main",
      isDraft: false,
      updatedAt: "2026-12-08T00:00:00.000Z",
      syncedAt: "2026-12-11T00:00:00.000Z",
      checksState: "passing",
      ...snapshot,
    },
  });

  it("notices an open, passing pull request left for two days", () => {
    const notices = greenPullRequests(
      [shell("1", "Login work", { pullRequests: [link({})] })],
      DAY_MS,
    );
    expect(notices).toEqual([
      {
        keys: ["pr:github.com/acme/app#7:2026-12-08T00:00:00.000Z"],
        text: 'Pull request acme/app#7 "Faster login" has passed its checks and sat unmerged for 3 days. From "Login work".',
      },
    ]);
  });

  it.each([
    { isDraft: true },
    { checksState: "pending" as const },
    { state: "merged" as const },
    { updatedAt: "2026-12-10T00:00:00.000Z" },
  ])("skips %o", (snapshot) => {
    expect(
      greenPullRequests([shell("1", "Login", { pullRequests: [link(snapshot)] })], DAY_MS),
    ).toEqual([]);
  });
});

describe("similarNewSessions", () => {
  it("groups sessions opened today whose titles share two keywords", () => {
    const notices = similarNewSessions(
      [
        shell("1", "Fix login redirect loop"),
        shell("2", "Login redirect broken on Safari"),
        shell("3", "Why does the login redirect fail?"),
        shell("4", "Add dark mode"),
      ],
      DAY_MS,
      DAY,
    );
    expect(notices).toEqual([
      {
        keys: [`titles:${DAY}:login+redirect`],
        text: '3 sessions opened today look like the same problem (login, redirect): "Fix login redirect loop", "Login redirect broken on Safari", "Why does the login redirect fail?".',
      },
    ]);
  });

  it("ignores agent sessions, placeholder titles and earlier days", () => {
    expect(
      similarNewSessions(
        [
          shell("1", "Login redirect loop"),
          shell("2", "Login redirect on Safari", { createdBy: "agent" }),
          shell("3", "Login redirect", { createdAt: DateTime.makeUnsafe(DAY_MS - 1) }),
          shell("4", "New thread"),
        ],
        DAY_MS,
        DAY,
      ),
    ).toEqual([]);
  });
});
