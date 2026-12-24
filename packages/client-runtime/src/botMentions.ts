import type { BotId, EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type { Bot, BotLinkedListResult, BotTagInput } from "@t3tools/contracts/bot";
import type { BotContextRecord } from "@t3tools/contracts/composerContext";
import {
  collectComposerContextReferences,
  replaceComposerContextReferences,
  sanitizeComposerContextLabel,
  toKindScopedComposerContextId,
} from "@t3tools/shared/composerContextReferences";

/** One of the user's bots the composer can tag, wherever it lives. */
export interface BotMentionCandidate {
  readonly key: string;
  /** The machine the bot lives on. */
  readonly environmentId: EnvironmentId;
  readonly botId: BotId;
  readonly name: string;
  readonly pet: string;
  /** That machine's name, for a bot not on the thread's machine. */
  readonly machine?: string;
  /** Reached through the thread machine's link, not through this client. */
  readonly viaLink: boolean;
}

const BARE_MENTION_LIMIT = 5;

/**
 * The bots a thread's composer offers: those on every machine this client connects to, and those
 * the thread's machine reaches over its links. A bot both ways goes over the link, which is known
 * to reach the thread. Paused bots and the thread's own bot are left out.
 */
export function botMentionCandidates(input: {
  readonly threadEnvironmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly connected: ReadonlyArray<{
    readonly environmentId: EnvironmentId;
    readonly machine: string;
    readonly bots: ReadonlyArray<Pick<Bot, "id" | "name" | "pet" | "threadId" | "paused">>;
  }>;
  readonly linked: BotLinkedListResult["machines"];
}): BotMentionCandidate[] {
  const byKey = new Map<string, BotMentionCandidate>();
  const keyOf = (environmentId: EnvironmentId, botId: BotId) => `${environmentId}:${botId}`;
  for (const environment of input.connected) {
    const here = environment.environmentId === input.threadEnvironmentId;
    for (const bot of environment.bots) {
      if (bot.paused || (here && bot.threadId === input.threadId)) continue;
      const key = keyOf(environment.environmentId, bot.id);
      byKey.set(key, {
        key,
        environmentId: environment.environmentId,
        botId: bot.id,
        name: bot.name,
        pet: bot.pet,
        ...(here ? {} : { machine: environment.machine }),
        viaLink: false,
      });
    }
  }
  for (const machine of input.linked) {
    if (machine.environmentId === input.threadEnvironmentId) continue;
    for (const bot of machine.bots) {
      if (bot.paused) continue;
      const key = keyOf(machine.environmentId, bot.id);
      byKey.set(key, {
        key,
        environmentId: machine.environmentId,
        botId: bot.id,
        name: bot.name,
        pet: bot.pet,
        machine: machine.machine,
        viaLink: true,
      });
    }
  }
  return [...byKey.values()].sort(
    (a, b) =>
      Number(a.machine !== undefined) - Number(b.machine !== undefined) ||
      a.name.localeCompare(b.name),
  );
}

/** The candidates an `@` query offers; a bare `@` offers the first few. */
export function matchBotMentions(
  candidates: ReadonlyArray<BotMentionCandidate>,
  query: string,
): BotMentionCandidate[] {
  const wanted = query.trim().toLowerCase().normalize("NFC");
  if (wanted === "") return candidates.slice(0, BARE_MENTION_LIMIT);
  return candidates.filter((candidate) =>
    candidate.name.toLowerCase().normalize("NFC").includes(wanted),
  );
}

/** The composer record a picked bot leaves in the draft; the same bot reuses its chip. */
export function botMentionContextRecord(candidate: BotMentionCandidate): BotContextRecord {
  return {
    version: 1,
    kind: "bot",
    contextId: toKindScopedComposerContextId("bot", candidate.key),
    label: sanitizeComposerContextLabel(candidate.name, "bot"),
    environmentId: candidate.environmentId,
    botId: candidate.botId,
    pet: candidate.pet,
    ...(candidate.machine === undefined ? {} : { machine: candidate.machine }),
    ...(candidate.viaLink ? { viaLink: true } : {}),
  };
}

/** What a sent message asks of the bots it tags. */
export interface BotTagPlan {
  /** The message starts with a bot: it goes to the tagged bots only, never to the thread's agent. */
  readonly botsOnly: boolean;
  /** The message as the bots read it, each bot chip as `@Name`. */
  readonly text: string;
  readonly bots: ReadonlyArray<BotContextRecord>;
}

/** Null when the message tags no bot. */
export function botTagPlan(
  text: string,
  records: ReadonlyArray<{ readonly kind: string; readonly contextId: string }>,
): BotTagPlan | null {
  const byId = new Map(
    records
      .filter((record): record is BotContextRecord => record.kind === "bot")
      .map((record) => [record.contextId, record]),
  );
  if (byId.size === 0) return null;
  const tagged = new Map<string, BotContextRecord>();
  const references = collectComposerContextReferences(text);
  for (const reference of references) {
    const record = reference.kind === "bot" ? byId.get(reference.contextId) : undefined;
    if (record !== undefined) tagged.set(`${record.environmentId}:${record.botId}`, record);
  }
  if (tagged.size === 0) return null;
  const first = references[0];
  const botsOnly =
    first !== undefined &&
    first.kind === "bot" &&
    byId.has(first.contextId) &&
    text.slice(0, first.start).trim() === "";
  const plain = replaceComposerContextReferences(text, (reference) =>
    reference.kind === "bot" ? `@${reference.label}` : reference.source,
  ).trim();
  return { botsOnly, text: plain, bots: [...tagged.values()] };
}

/**
 * Where a tag goes: the thread's machine for a bot there or one it links to, else the bot's own
 * machine, which reaches the thread over its link.
 */
export function botTagRequest(input: {
  readonly bot: BotContextRecord;
  readonly threadEnvironmentId: EnvironmentId;
  readonly threadId: ThreadId;
  readonly text: string;
}): { readonly environmentId: EnvironmentId; readonly input: BotTagInput } {
  const { bot } = input;
  const named = { name: bot.label, id: bot.botId };
  if (bot.environmentId === input.threadEnvironmentId)
    return {
      environmentId: input.threadEnvironmentId,
      input: { threadId: input.threadId, bot: named, text: input.text },
    };
  if (bot.viaLink === true)
    return {
      environmentId: input.threadEnvironmentId,
      input: {
        threadId: input.threadId,
        bot: { ...named, environmentId: bot.environmentId },
        text: input.text,
      },
    };
  return {
    environmentId: bot.environmentId,
    input: {
      threadId: input.threadId,
      threadEnvironmentId: input.threadEnvironmentId,
      bot: named,
      text: input.text,
    },
  };
}
