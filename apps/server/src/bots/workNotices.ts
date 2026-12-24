import type { OrchestrationV2ThreadShell } from "@t3tools/contracts/orchestrationV2";
import { visibleThreadPullRequests } from "@t3tools/shared/threadPullRequests";
import * as DateTime from "effect/DateTime";

/** A pattern across sessions worth a nudge; `keys` mark it delivered, once per bot. */
export interface WorkNotice {
  readonly keys: ReadonlyArray<string>;
  readonly text: string;
}

/** One failing test or command in one session, as the noticer remembers it for the day. */
export interface CommandFailure {
  readonly threadId: string;
  readonly title: string;
  readonly key: string;
  readonly label: string;
  readonly atMs: number;
}

const MIN_SESSIONS = 3;
const TITLES_LISTED = 4;
const LABEL_MAX_LENGTH = 120;
const TESTS_PER_COMMAND = 5;
export const GREEN_PULL_REQUEST_AFTER_MS = 2 * 24 * 60 * 60 * 1000;

const clip = (text: string) =>
  text.length > LABEL_MAX_LENGTH ? `${text.slice(0, LABEL_MAX_LENGTH - 1)}…` : text;

const titleList = (titles: ReadonlyArray<string>) => {
  const listed = titles.slice(0, TITLES_LISTED).map((title) => `"${title}"`);
  const more = titles.length - listed.length;
  return more > 0 ? `${listed.join(", ")} and ${more} more` : listed.join(", ");
};

const ANSI = /\u001b\[[0-9;]*m/g;

const FAILING_TEST_LINES: ReadonlyArray<RegExp> = [
  // Vitest and Jest: `FAIL  src/a.test.ts > suite > test`, with Vitest's `|project|` first.
  /^\s*FAIL\s+(?:\|[^|\n]+\|\s+)?(\S+\.\w+(?:\s+>\s+.+)?)$/gm,
  // Pytest: `FAILED tests/test_a.py::test_b - AssertionError`.
  /^FAILED\s+(\S+::\S+)/gm,
  // Go: `--- FAIL: TestName (0.00s)`.
  /^\s*--- FAIL:\s+(\S+)/gm,
  // Cargo: `test module::name ... FAILED`.
  /^test\s+(\S+)\s+\.\.\.\s+FAILED/gm,
];

const RUNS_CHECKS = /\b(?:test|tests|vitest|jest|pytest|mocha|tsc|typecheck|lint|build|check)\b/;

/**
 * The command as another session would type it: no `cd` or env prefix, no output trimming pipes,
 * and absolute paths cut to their last part so each worktree's copy reads the same.
 */
export function normalizeCommand(command: string): string {
  const firstLine = command.split("\n").find((line) => line.trim() !== "") ?? "";
  return firstLine
    .replace(/^(?:\s*(?:cd\s+\S+|(?:\.|source)\s+\S+)\s*&&\s*)+/, "")
    .replace(/^(?:\s*\w+=\S*\s+)+/, "")
    .replace(/\s*\|\s*(?:tail|head|grep|tee)\b.*$/, "")
    .replaceAll(/\s*\d?>&\d/g, "")
    .replaceAll(/(?:~|\B)\/\S*\/([^/\s]+)/g, "$1")
    .replaceAll(/\s+/g, " ")
    .trim();
}

/** The tests a failing command names, or the command itself when it runs tests or a build. */
export function failureSignatures(
  command: string,
  output: string,
): ReadonlyArray<Pick<CommandFailure, "key" | "label">> {
  const text = output.replaceAll(ANSI, "");
  const tests = new Set<string>();
  for (const pattern of FAILING_TEST_LINES) {
    for (const match of text.matchAll(pattern)) {
      const id = match[1]?.trim().replaceAll(/\s+/g, " ");
      if (id !== undefined && id !== "") tests.add(clip(id));
    }
  }
  if (tests.size > 0) {
    return [...tests].slice(0, TESTS_PER_COMMAND).map((id) => ({ key: `test:${id}`, label: id }));
  }
  const normalized = clip(normalizeCommand(command));
  return normalized !== "" && RUNS_CHECKS.test(normalized)
    ? [{ key: `command:${normalized}`, label: normalized }]
    : [];
}

/**
 * Failures in `MIN_SESSIONS` or more sessions since `sinceMs`. Tests that failed in exactly the
 * same sessions make one notice, since one break usually fails several.
 */
export function repeatedFailures(
  failures: ReadonlyArray<CommandFailure>,
  sinceMs: number,
  day: string,
): ReadonlyArray<WorkNotice> {
  const byKey = new Map<string, { label: string; threads: Map<string, string> }>();
  for (const failure of failures) {
    if (failure.atMs < sinceMs) continue;
    const entry = byKey.get(failure.key) ?? { label: failure.label, threads: new Map() };
    entry.threads.set(failure.threadId, failure.title);
    byKey.set(failure.key, entry);
  }
  const bySessions = new Map<
    string,
    { keys: Array<string>; labels: Array<string>; titles: ReadonlyArray<string> }
  >();
  for (const [key, entry] of byKey) {
    if (entry.threads.size < MIN_SESSIONS) continue;
    const sessions = [...entry.threads.keys()].toSorted().join(" ");
    const group = bySessions.get(sessions) ?? {
      keys: [],
      labels: [],
      titles: [...entry.threads.values()],
    };
    group.keys.push(`failure:${day}:${key}`);
    group.labels.push(key.startsWith("test:") ? entry.label : `\`${entry.label}\``);
    bySessions.set(sessions, group);
  }
  return [...bySessions.values()].map((group) => {
    const [first] = group.labels;
    const what =
      group.labels.length === 1 && first !== undefined
        ? first
        : `${group.labels.slice(0, 2).join(", ")}${group.labels.length > 2 ? ` and ${group.labels.length - 2} more` : ""}`;
    return {
      keys: group.keys,
      text: `${what} failed in ${group.titles.length} sessions today: ${titleList(group.titles)}.`,
    };
  });
}

export type NoticeShell = Pick<
  OrchestrationV2ThreadShell,
  "id" | "title" | "createdAt" | "createdBy" | "pullRequests"
>;

/** Open, ready pull requests whose checks pass and that nobody has touched for two days. */
export function greenPullRequests(
  shells: ReadonlyArray<NoticeShell>,
  nowMs: number,
): ReadonlyArray<WorkNotice> {
  const found = new Map<string, { text: string; titles: Array<string> }>();
  for (const shell of shells) {
    for (const link of visibleThreadPullRequests(shell.pullRequests ?? [])) {
      const snapshot = link.snapshot;
      if (
        snapshot === null ||
        snapshot.state !== "open" ||
        snapshot.isDraft ||
        snapshot.checksState !== "passing" ||
        snapshot.mergeability === "conflicting"
      )
        continue;
      const since = snapshot.updatedAt ?? link.linkedAt;
      const idleMs = nowMs - Date.parse(since);
      if (!(idleMs >= GREEN_PULL_REQUEST_AFTER_MS)) continue;
      const key = `pr:${link.host}/${link.repository}#${link.number}:${since}`;
      const days = Math.floor(idleMs / (24 * 60 * 60 * 1000));
      const entry = found.get(key) ?? {
        text: `Pull request ${link.repository}#${link.number} "${snapshot.title}" has passed its checks and sat unmerged for ${days} days`,
        titles: [],
      };
      entry.titles.push(shell.title);
      found.set(key, entry);
    }
  }
  return [...found].map(([key, entry]) => ({
    keys: [key],
    text: `${entry.text}. From ${titleList(entry.titles)}.`,
  }));
}

const IGNORED_WORDS = new Set(
  (
    "the and for with from into onto when then than that this these those after before about " +
    "not does doesn isn don can cannot won are was were has have had its it's our your you " +
    "fix fixes fixed fixing bug bugs issue issues error errors broken add adds added update " +
    "updates make makes why how what where investigate debug check review help new thread " +
    "problem problems fail fails failing failed wrong should again still some more work"
  ).split(" "),
);

const keywords = (title: string) =>
  [
    ...new Set(
      title
        .toLowerCase()
        .split(/[^\p{L}\p{N}]+/u)
        .filter((word) => word.length >= 3 && !IGNORED_WORDS.has(word)),
    ),
  ].toSorted();

const isPlaceholderTitle = (title: string) =>
  title.trim() === "" || title === "New thread" || / thread \d+$/u.test(title);

/**
 * Sessions the user opened since `sinceMs` whose titles share two keywords, `MIN_SESSIONS` or
 * more of them: likely one problem asked about several times.
 */
export function similarNewSessions(
  shells: ReadonlyArray<NoticeShell>,
  sinceMs: number,
  day: string,
): ReadonlyArray<WorkNotice> {
  const byPair = new Map<string, Array<NoticeShell>>();
  for (const shell of shells) {
    if (shell.createdBy !== "user" || isPlaceholderTitle(shell.title)) continue;
    if (DateTime.toEpochMillis(shell.createdAt) < sinceMs) continue;
    const words = keywords(shell.title);
    words.forEach((first, index) => {
      for (const second of words.slice(index + 1)) {
        const pair = `${first}+${second}`;
        byPair.set(pair, [...(byPair.get(pair) ?? []), shell]);
      }
    });
  }
  const candidates = [...byPair]
    .filter(([, matched]) => matched.length >= MIN_SESSIONS)
    .toSorted(([a, left], [b, right]) => right.length - left.length || a.localeCompare(b));
  const used = new Set<string>();
  const notices: Array<WorkNotice> = [];
  for (const [pair, matched] of candidates) {
    if (matched.some((shell) => used.has(shell.id))) continue;
    for (const shell of matched) used.add(shell.id);
    const words = pair.split("+").join(", ");
    notices.push({
      keys: [`titles:${day}:${pair}`],
      text: `${matched.length} sessions opened today look like the same problem (${words}): ${titleList(matched.map((shell) => shell.title))}.`,
    });
  }
  return notices;
}

const NOTICES_LISTED = 5;
const OFFER =
  "mention it to the user in a line or two and offer to help, such as starting a session to fix it. Do not act on it unasked.";

/** Noticed patterns as the bot reads them: alone, or after a watch-all batch's changes. */
export function workNoticesText(
  notices: ReadonlyArray<string>,
  alongside: "alone" | "after-changes",
): string {
  const list = notices
    .slice(0, NOTICES_LISTED)
    .map((notice) => `- ${notice}`)
    .join("\n");
  return alongside === "alone"
    ? `Noticed across the sessions on this machine:\n${list}\n\nIf it is worth it, ${OFFER} Otherwise, call \`bot_stay_quiet\` and end the turn.`
    : `Also noticed across sessions:\n${list}\nIf worth it, ${OFFER}`;
}
