import type { MessageId } from "@t3tools/contracts/baseSchemas";
import type { ChatAttachment } from "@t3tools/contracts/chatAttachment";
import type {
  OrchestrationMessageContext,
  ResponseContextRecord,
} from "@t3tools/contracts/composerContext";
import { createContext, useContext } from "react";

import type { EnvironmentBot } from "../../state/bots.ts";
import type { EnterMotion } from "../../ui/enterMotion.tsx";
import { rem } from "../../ui/typography.ts";
import type { WaitingCards } from "./waitingCards.ts";

/** A message the chat sends itself: the user's own again, a starter or an answer they tapped. */
export interface BotChatMessage {
  readonly text: string;
  readonly attachments?: ReadonlyArray<ChatAttachment>;
  readonly context?: OrchestrationMessageContext;
}

/** What a bot's chat needs beside its rows; null in any other thread. */
export interface BotChat {
  readonly entry: EnvironmentBot;
  readonly waitingCards: WaitingCards;
  /** Starts a reply to a message; absent when this session cannot send. */
  readonly onReply: ((record: ResponseContextRecord) => void) | undefined;
  /** Sends a message at once; absent when they cannot be sent. */
  readonly onSend: ((message: BotChatMessage) => Promise<unknown>) | undefined;
  /** Stops the run at work; absent when there is none to stop or this session may not. */
  readonly onStop: (() => Promise<unknown>) | undefined;
  /** Scrolls to the message a quote names. */
  readonly onJump: (messageId: MessageId) => void;
}
export const BotChatContext = createContext<BotChat | null>(null);

export function useBotChat(): BotChat {
  const chat = useContext(BotChatContext);
  if (chat === null) throw new Error("Bot chat rows render inside BotChatContext");
  return chat;
}

export const BUBBLE_RADIUS = 20;
export const GUTTER = 16;
export const REPLY_ROW_LAYOUT = { paddingLeft: GUTTER, paddingRight: GUTTER } as const;
/** A row of the bot's side that is no message: what it does, a failure, its choices. */
export const NOTICE_ROW_LAYOUT = {
  ...REPLY_ROW_LAYOUT,
  paddingBottom: rem(0.75),
  alignItems: "flex-start",
  gap: 8,
} as const;

export const NOTICE_ENTERS: EnterMotion = { duration: 0.18, scale: 0.9, originX: 0 };
export const always = (motion: EnterMotion) => () => motion;
