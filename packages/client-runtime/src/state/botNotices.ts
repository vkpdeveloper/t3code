import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import type {
  BotAnswerOkInput,
  BotOkCardsInput,
  BotOkCardsResult,
  BotRetryRunInput,
  BotRunFailure,
} from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import type { ServerConfig } from "@t3tools/contracts/server";
import type { BotFailureWords } from "@t3tools/shared/botNotificationsCopy";
import * as DateTime from "effect/DateTime";
import * as Option from "effect/Option";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import type * as AtomRegistry from "effect/reactivity/AtomRegistry";
import type { M } from "gt-i18n";

import {
  type BotAnnouncement,
  type BotAsk,
  type BotAskAnswer,
  type BotAskPermissions,
  type BotCardStatusOf,
  type BotNoticeMemory,
  type BotOpenAsk,
  botAskAlert,
  botChatRequest,
  botOpenAsks,
  botStillAsks,
  observeBotForNotice,
} from "../botNotices.ts";
import type { EnvironmentConnectionPhase } from "../connection/presentation.ts";
import type {
  RespondToThreadApprovalInput,
  RespondToThreadUserInputInput,
} from "../operations/commands.ts";
import { environmentBotKey, type EnvironmentBot } from "./bots.ts";
import type { EnvironmentThreadShell } from "./models.ts";
import type { EnvironmentShellStatus } from "./shell.ts";
import { type AtomCommand, runAtomCommand } from "./runtime.ts";

/** A bot speaking up while its chat is not on screen, for the in-app card. */
export interface BotInAppNotice extends BotAnnouncement {
  readonly id: string;
  readonly environmentId: EnvironmentId;
  readonly botThreadId: ThreadId;
  readonly name: string;
  readonly petId: string;
  /** Its reply counts from this moment; an older one is not news. */
  readonly sinceMs: number;
  /**
   * No timer closes it: only an answer, here or elsewhere, or the user. Not for a session this
   * client does not have, whose answer it would never hear of.
   */
  readonly stays: boolean;
}

type EnvironmentCommand<Input> = AtomCommand<
  { readonly environmentId: EnvironmentId; readonly input: Input },
  unknown,
  unknown
>;
type GuardedCommand<Input> = EnvironmentCommand<Input> & {
  readonly permissionAtom: (environmentId: EnvironmentId) => Atom.Atom<boolean>;
};

type ReadAtom = <A>(atom: Atom.Atom<A>) => A;

/** The parts of a notice that say what it asks. */
type AskingNotice = Pick<
  BotInAppNotice,
  "environmentId" | "botThreadId" | "askedIn" | "request" | "detail" | "ask"
>;

// Long enough for a cold start to connect, short of the minute Android gives a background task.
const ANSWER_WAIT_MS = 40_000;

const sameThread = (left: ScopedThreadRef | null, right: ScopedThreadRef | null) =>
  left !== null &&
  right !== null &&
  left.threadId === right.threadId &&
  left.environmentId === right.environmentId;

/** What a bot asks outside its chat: who may answer, sending the answer, and whether it still waits. */
export function createBotAsks(input: {
  readonly registry: AtomRegistry.AtomRegistry;
  readonly environmentBotsAtom: Atom.Atom<ReadonlyArray<EnvironmentBot>>;
  /** The quiet shell: it changes with a run, not with each token. */
  readonly threadShellAtom: (ref: ScopedThreadRef) => Atom.Atom<EnvironmentThreadShell | null>;
  readonly okCardsAtom: (target: {
    readonly environmentId: EnvironmentId;
    readonly input: BotOkCardsInput;
  }) => Atom.Atom<AsyncResult.AsyncResult<BotOkCardsResult, unknown>>;
  readonly serverConfigAtom: (environmentId: EnvironmentId) => Atom.Atom<ServerConfig | null>;
  readonly connectionPhaseAtom: (
    environmentId: EnvironmentId,
  ) => Atom.Atom<EnvironmentConnectionPhase | null | undefined>;
  readonly commands: {
    readonly answerBotOk: GuardedCommand<BotAnswerOkInput>;
    readonly retryBotRun: GuardedCommand<BotRetryRunInput>;
    readonly respondToApproval: EnvironmentCommand<RespondToThreadApprovalInput>;
    readonly respondToUserInput: EnvironmentCommand<RespondToThreadUserInputInput>;
  };
  /** When a usage limit resets, as the app writes a moment to come. */
  readonly formatTime: (at: string, resolve: M | undefined) => string;
}) {
  const { registry, commands } = input;

  const permissions = (get: ReadAtom, environmentId: EnvironmentId): BotAskPermissions => ({
    answer: get(commands.answerBotOk.permissionAtom(environmentId)),
    retry:
      get(input.serverConfigAtom(environmentId))?.environment.capabilities.botCare === true &&
      get(commands.retryBotRun.permissionAtom(environmentId)),
  });

  const failureWords = (
    { environmentId, bot }: EnvironmentBot,
    failure: BotRunFailure,
    resolve: M | undefined,
  ): BotFailureWords => {
    const config = registry.get(input.serverConfigAtom(environmentId));
    // Its routines may run on another provider, and the run does not say which it was.
    const { instanceId } = bot.modelSelection;
    const provider =
      (bot.routineModelSelection?.instanceId ?? instanceId) === instanceId
        ? config?.providers.find((candidate) => candidate.instanceId === instanceId)
        : undefined;
    return {
      time:
        failure.resetsAt === undefined ? undefined : input.formatTime(failure.resetsAt, resolve),
      provider: provider?.displayName,
      machine: config?.environment.label,
    };
  };

  const whenConnected = (environmentId: EnvironmentId) =>
    new Promise<boolean>((resolve) => {
      const atom = input.connectionPhaseAtom(environmentId);
      const finish = (connected: boolean) => {
        clearTimeout(timer);
        stop();
        resolve(connected);
      };
      // oxlint-disable-next-line effecttsgo/global-timers -- Runs outside an Effect runtime.
      const timer = setTimeout(() => finish(registry.get(atom) === "connected"), ANSWER_WAIT_MS);
      const stop = registry.subscribe(atom, (phase) => {
        if (phase === "connected") finish(true);
      });
      if (registry.get(atom) === "connected") finish(true);
    });

  /** Sends one answer, once its machine is connected. False when it did not take it. */
  async function answerAsk(ask: BotAsk, answer: BotAskAnswer): Promise<boolean> {
    const { environmentId, threadId } = ask.ref;
    if (!(await whenConnected(environmentId))) return false;
    const send = async <Input>(command: EnvironmentCommand<Input>, payload: Input) =>
      (
        await runAtomCommand(
          registry,
          command,
          { environmentId, input: payload },
          { label: "bot ask", reportFailure: false, reportDefect: false },
        )
      )._tag === "Success";
    if (ask.kind === "card" && "approve" in answer) {
      const { botId, cardId } = ask;
      return send(commands.answerBotOk, { botId, cardId, approve: answer.approve });
    }
    if (ask.kind === "approval" && "approve" in answer) {
      return send(commands.respondToApproval, {
        threadId,
        requestId: ask.requestId,
        decision: answer.approve ? "accept" : "decline",
      });
    }
    if (ask.kind === "question" && "choice" in answer) {
      return send(commands.respondToUserInput, {
        threadId,
        requestId: ask.requestId,
        answers: { [ask.questionId]: answer.choice },
      });
    }
    if (ask.kind === "retry" && "retry" in answer) {
      return send(commands.retryBotRun, { botId: ask.botId, runId: ask.runId });
    }
    return false;
  }

  const cardStatusOf =
    (get: ReadAtom): BotCardStatusOf =>
    ({ ref: { environmentId, threadId }, cardId }) =>
      Option.getOrUndefined(
        AsyncResult.value(get(input.okCardsAtom({ environmentId, input: { threadId } }))),
      )?.cards.find((card) => card.id === cardId)?.status;

  const botOf = (get: ReadAtom, { environmentId, botThreadId }: AskingNotice) =>
    get(input.environmentBotsAtom).find(
      (entry) => entry.environmentId === environmentId && entry.bot.threadId === botThreadId,
    )?.bot;

  /**
   * False once what it asked was answered, here or elsewhere, and null when this client cannot
   * tell. News asks nothing.
   */
  const stillAsks = (get: ReadAtom, notice: AskingNotice) => {
    const { askedIn, request, ask } = notice;
    if (askedIn === null) return true;
    const bot = botOf(get, notice);
    return (
      bot !== undefined &&
      botStillAsks(
        bot,
        askedIn,
        request,
        ask,
        (ref) => get(input.threadShellAtom(ref)),
        cardStatusOf(get),
      )
    );
  };

  /**
   * What a notice shows and lets the user answer now. After a reconnect, what its own chat asks
   * and whether the user may answer can both arrive later than the notice.
   */
  const offered = (
    get: ReadAtom,
    notice: AskingNotice,
  ): Pick<BotAnnouncement, "detail" | "ask"> => {
    const { environmentId, botThreadId, request } = notice;
    const bot =
      (request === "approval" || request === "question") &&
      sameThread(notice.askedIn, { environmentId, threadId: botThreadId })
        ? botOf(get, notice)
        : undefined;
    const { detail, ask } =
      (bot === undefined ? null : botChatRequest(environmentId, bot)) ?? notice;
    const allowed = permissions(get, environmentId);
    return {
      detail,
      ask: ask !== null && (ask.kind === "retry" ? allowed.retry : allowed.answer) ? ask : null,
    };
  };

  /**
   * Answers the question a notice asks with what the user typed. False when it asks none that
   * takes their words, or it did not go through: the reply then belongs in the bot's chat.
   */
  async function answerInWords(notice: AskingNotice, text: string): Promise<boolean> {
    const { ask } = offered((atom) => registry.get(atom), notice);
    return (
      ask?.kind === "question" && ask.freeText === true && (await answerAsk(ask, { choice: text }))
    );
  }

  return {
    permissions,
    failureWords,
    answerAsk,
    answerInWords,
    cardStatusOf,
    offered,
    stillAsks,
  };
}

/**
 * What bots tell the user outside their chats: the in-app card, and the buttons Android puts on
 * notifications. Both answer through the same commands.
 */
export function createBotNotices(
  input: Parameters<typeof createBotAsks>[0] & {
    /** `environmentShell.statusAtom`. */
    readonly shellStatusAtom: (environmentId: EnvironmentId) => Atom.Atom<EnvironmentShellStatus>;
    readonly messages: () => M | Promise<M>;
    readonly isAppActive: () => boolean;
    readonly isOnScreen: (ref: ScopedThreadRef) => boolean;
    /** Calls back after the thread on screen changed. */
    readonly subscribeOnScreen: (listener: () => void) => () => void;
  },
) {
  const { registry } = input;
  const { permissions, failureWords, answerAsk, answerInWords, cardStatusOf, offered, stillAsks } =
    createBotAsks(input);

  /**
   * What a bot's notifications can offer now, read through `get`, so an atom follows it. Null
   * until its machine's current state is here: an older one may lack a request that waits.
   */
  const openAsks = (get: Atom.AtomContext, { environmentId, bot }: EnvironmentBot) => {
    const allowed = permissions(get, environmentId);
    const current =
      get(input.connectionPhaseAtom(environmentId)) === "connected" &&
      get(input.shellStatusAtom(environmentId)) === "live";
    return allowed.answer && current
      ? botOpenAsks(
          environmentId,
          bot,
          (ref) => get(input.threadShellAtom(ref)),
          cardStatusOf(get),
          allowed,
        )
      : null;
  };

  const askAlerts = (
    entry: EnvironmentBot,
    asks: ReadonlyArray<BotOpenAsk>,
    resolve: M | undefined,
  ) =>
    asks.map((open) =>
      botAskAlert(
        open,
        open.notification.kind === "stopped" && open.notification.failure !== undefined
          ? failureWords(entry, open.notification.failure, resolve)
          : {},
        resolve,
      ),
    );

  const raisedAtom = Atom.make<BotInAppNotice | null>(null).pipe(
    Atom.keepAlive,
    Atom.withLabel("bot-in-app-notice:raised"),
  );

  /** The card to show. Its text and buttons follow what is known, under the same id. */
  const noticeAtom = Atom.make((get): BotInAppNotice | null => {
    const notice = get(raisedAtom);
    if (notice === null) return null;
    const { detail, ask } = offered(get, notice);
    return detail === notice.detail && ask === notice.ask ? notice : { ...notice, detail, ask };
  }).pipe(Atom.withLabel("bot-in-app-notice"));

  /** One that stays goes with its session; any other has a timer. */
  const isCurrent = (get: ReadAtom, notice: BotInAppNotice) =>
    stillAsks(get, notice) ?? !notice.stays;

  /** The shown card's id once what it asks was answered elsewhere. */
  const answeredElsewhereAtom = Atom.make((get) => {
    const notice = get(raisedAtom);
    return notice === null || isCurrent(get, notice) ? null : notice.id;
  }).pipe(Atom.withLabel("bot-in-app-notice:answered-elsewhere"));

  // Quiet shells change with a run's state, not with every streamed token.
  const inputsAtom = Atom.make((get) =>
    get(input.environmentBotsAtom).map((entry) => ({
      entry,
      shell: get(
        input.threadShellAtom({
          environmentId: entry.environmentId,
          threadId: entry.bot.threadId,
        }),
      ),
    })),
  ).pipe(Atom.withLabel("bot-in-app-notice:inputs"));

  let sequence = 0;
  // A card the user is writing a reply in, and one that asks something, stay up; what comes
  // meanwhile waits. Only the newest plain news does, and every ask.
  let heldId: string | null = null;
  let waiting: ReadonlyArray<BotInAppNotice> = [];

  const onScreen = (notice: BotInAppNotice) => notice.threads.some(input.isOnScreen);

  /** A card holds while its reply field is focused or has a draft. */
  function hold(id: string, held: boolean): void {
    if (held) heldId = id;
    else if (heldId === id) heldId = null;
  }

  /** Closes the card for `id`, then shows the next one that waited and is still news. */
  function close(id: string): void {
    if (registry.get(raisedAtom)?.id !== id) return;
    if (heldId === id) heldId = null;
    const [next = null, ...rest] = waiting.filter(
      (notice) => !onScreen(notice) && isCurrent((atom) => registry.get(atom), notice),
    );
    waiting = rest;
    registry.set(raisedAtom, next);
  }

  function show(notice: BotInAppNotice): void {
    // A session asks one thing at a time; a bot's own chat can hold several cards.
    const replaces = (older: BotInAppNotice) =>
      !older.stays ||
      (older.ask?.kind !== "card" &&
        notice.ask?.kind !== "card" &&
        sameThread(older.askedIn, notice.askedIn));
    waiting = waiting.filter((older) => !replaces(older));
    const current = registry.get(raisedAtom);
    if (current === null || (current.id !== heldId && replaces(current))) {
      registry.set(raisedAtom, notice);
    } else {
      waiting = [...waiting, notice];
    }
  }

  /** Answers from the card's own buttons. False leaves the card up: it did not go through. */
  async function answer(notice: BotInAppNotice, given: BotAskAnswer): Promise<boolean> {
    const sent = notice.ask !== null && (await answerAsk(notice.ask, given));
    if (sent) close(notice.id);
    return sent;
  }

  /** App-lifetime: raises a bot's in-app card when it speaks up away from its chat. */
  function install(): () => void {
    type NoticeInputs = Atom.Type<typeof inputsAtom>[number];
    const seen = new Map<
      string,
      { readonly memory: BotNoticeMemory; readonly from: NoticeInputs }
    >();
    let stopped = false;
    // Opening the chat or session another way answers the card too.
    const stopOnScreen = input.subscribeOnScreen(() => {
      waiting = waiting.filter((notice) => !onScreen(notice));
      const current = registry.get(raisedAtom);
      if (current !== null && onScreen(current)) close(current.id);
    });
    const stopAnswered = registry.subscribe(answeredElsewhereAtom, (id) => {
      if (id !== null) close(id);
    });
    const announce = (inputs: Atom.Type<typeof inputsAtom>, resolve: M) => {
      if (stopped) return;
      const now = DateTime.formatIso(DateTime.nowUnsafe());
      const listed = new Set<string>();
      for (const from of inputs) {
        const { entry, shell } = from;
        const { environmentId, bot } = entry;
        const key = environmentBotKey(environmentId, bot.id);
        listed.add(key);
        const last = seen.get(key);
        // Another bot's event: nothing here to announce.
        if (last?.from.entry === entry && last.from.shell === shell) continue;
        const { memory, announcement } = observeBotForNotice(
          last?.memory,
          environmentId,
          bot,
          shell,
          {
            now,
            failureWords: (failure) => failureWords(entry, failure, resolve),
            resolve,
          },
        );
        seen.set(key, { memory, from });
        if (announcement === null || !input.isAppActive()) continue;
        const asks = stillAsks((atom) => registry.get(atom), {
          ...announcement,
          environmentId,
          botThreadId: bot.threadId,
        });
        if (asks === false) continue;
        const requestedAt = Date.parse(shell?.latestRun?.requestedAt ?? "");
        const notice: BotInAppNotice = {
          ...announcement,
          id: `${key}:${(sequence += 1)}`,
          environmentId,
          botThreadId: bot.threadId,
          name: bot.name,
          petId: bot.pet,
          sinceMs: Number.isNaN(requestedAt) ? 0 : requestedAt,
          stays: announcement.needsYou && asks === true,
        };
        if (!onScreen(notice)) show(notice);
      }
      for (const key of seen.keys()) if (!listed.has(key)) seen.delete(key);
    };
    const stopBots = registry.subscribe(
      inputsAtom,
      (inputs) => {
        const resolve = input.messages();
        if (typeof resolve === "function") announce(inputs, resolve);
        else void resolve.then((loaded) => announce(inputs, loaded));
      },
      { immediate: true },
    );
    return () => {
      stopped = true;
      stopOnScreen();
      stopAnswered();
      stopBots();
      waiting = [];
    };
  }

  return {
    noticeAtom,
    hold,
    close,
    answer,
    answerInWords,
    install,
    openAsks,
    askAlerts,
    answerAsk,
  };
}
