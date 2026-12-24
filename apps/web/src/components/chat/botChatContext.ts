import type { BotStarter } from "@t3tools/client-runtime/bot-chat";
import type { BotId, EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotOkCard } from "@t3tools/contracts/bot";
import type { ChatAttachment } from "@t3tools/contracts/chatAttachment";
import type {
  OrchestrationMessageContext,
  ResponseContextRecord,
} from "@t3tools/contracts/composerContext";
import type { BotStep } from "@t3tools/shared/botChatActivity";
import { createContext } from "react";

import type { BotSessionStart } from "../../state/bots";
import type { BotChatExtrasSource } from "./botChatRows";

/** A message from outside the composer: words, or an earlier message sent again as it was. */
export interface BotChatReply {
  readonly reply?: ResponseContextRecord | undefined;
  readonly text: string;
  readonly attachments?: ReadonlyArray<ChatAttachment> | undefined;
  readonly context?: OrchestrationMessageContext | undefined;
}

/** What every row of a bot's chat needs. */
export interface BotChatContext {
  readonly environmentId: EnvironmentId;
  readonly botId: BotId;
  readonly botName: string;
  readonly petId: string;
  /**
   * Sends words as their own message, replying to a selected passage when given, settling on
   * whether it went. False when it can't go.
   */
  readonly onSendReply?: ((input: BotChatReply) => false | Promise<boolean>) | undefined;
}

/** What a bot's chat needs beside the thread's entries. */
export interface BotChatTimelineOptions extends BotChatContext {
  /** What the bot does now; null while idle. */
  readonly step: BotStep | null;
  /** Its "needs your OK" cards, oldest first. */
  readonly okCards: ReadonlyArray<BotOkCard>;
  /** Where the sessions it started or watches sit among its messages. */
  readonly sessions: ReadonlyArray<BotSessionStart>;
  readonly extras: BotChatExtrasSource | undefined;
  /** Answers to offer under its latest message. */
  readonly choices: ReadonlyArray<string>;
  /** First messages to offer in an empty chat. */
  readonly starters: ReadonlyArray<BotStarter>;
}

export const BotChatCtx = createContext<BotChatContext | null>(null);
