import { type BotAsk, type BotAskAnswer, botAskActions } from "@t3tools/client-runtime/bot-notices";
import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { useGT, useMessages } from "gt-react";
import { useState } from "react";

import { useBotForThread } from "../../state/bots";
import { textDirection } from "../../textDirection";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petRegistry";

/**
 * A bot speaking up from outside its chat: its pet calls a few times, then what it said or asks
 * with the buttons that answer it, a reply box that sends into its chat, and Open. The reply text follows the bot live, so a reply that
 * lands just after the run ends still shows.
 */
export function BotNotificationCard(props: {
  readonly environmentId: EnvironmentId;
  readonly botThreadId: ThreadId;
  readonly name: string;
  readonly petId: string;
  /** What it waits on or reports; null shows what it last said. */
  readonly notice: string | null;
  /** The command, the question, or what the provider said when a run failed. */
  readonly detail: string | null;
  readonly ask: BotAsk | null;
  /** Its reply counts from this moment; an older one is not news. */
  readonly sinceMs: number;
  readonly needsYou: boolean;
  /** Settles once the answer went through, which closes the card, or failed. */
  readonly onAnswer: (ask: BotAsk, answer: BotAskAnswer) => Promise<void>;
  readonly onOpen: () => void;
  readonly onReply: (text: string) => void;
}) {
  const { ask, detail } = props;
  const gt = useGT();
  const m = useMessages();
  const entry = useBotForThread({
    environmentId: props.environmentId,
    threadId: props.botThreadId,
  });
  const pet = useBotPet(props.environmentId, props.petId);
  const [draft, setDraft] = useState("");
  const [answering, setAnswering] = useState(false);
  const lastReply = entry?.bot.lastReply;
  const reply =
    lastReply !== undefined && Date.parse(lastReply.at) >= props.sinceMs ? lastReply.text : null;
  const text = props.notice ?? reply;
  const send = () => {
    const trimmed = draft.trim();
    if (trimmed === "") return;
    setDraft("");
    props.onReply(trimmed);
  };

  return (
    <div className="flex min-w-0 gap-3 select-text">
      <BotPetAvatar
        pet={pet}
        state={props.needsYou ? "needs-you" : "calling"}
        size={44}
        animate
        className="t3-bot-pet-brief -mt-0.5"
      />
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <div className="flex min-w-0 flex-col gap-0.5">
          <span className="truncate font-medium">{props.name}</span>
          <p
            className={
              text === null
                ? "text-muted-foreground"
                : "line-clamp-3 wrap-break-word text-foreground/90"
            }
          >
            {text ?? gt`Replied in your chat`}
          </p>
          {detail === null ? null : (
            <p
              dir={textDirection(detail)}
              className={
                // Approve shows only beside the whole command.
                ask?.kind === "approval"
                  ? "font-mono text-xs wrap-anywhere whitespace-pre-wrap text-foreground"
                  : "line-clamp-3 wrap-break-word text-muted-foreground"
              }
            >
              {detail}
            </p>
          )}
        </div>
        {ask === null ? null : (
          <div className="flex flex-wrap gap-1.5">
            {botAskActions(ask, m).map(({ label, answer }, index) => (
              <Button
                key={label}
                // A question's choices are the agent's own words, of any length.
                size={ask.kind === "question" ? "multiline" : "xs"}
                variant={ask.kind === "question" || index > 0 ? "outline" : "default"}
                dir={textDirection(label)}
                disabled={answering}
                onClick={async () => {
                  setAnswering(true);
                  await props.onAnswer(ask, answer);
                  setAnswering(false);
                }}
              >
                {label}
              </Button>
            ))}
          </div>
        )}
        <div className="flex items-center gap-1.5">
          <Input
            size="sm"
            className="flex-1"
            value={draft}
            placeholder={gt`Reply to ${{ name: props.name }}`}
            aria-label={gt`Reply to ${{ name: props.name }}`}
            onValueChange={setDraft}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
              event.preventDefault();
              send();
            }}
          />
          <Button size="xs" variant="outline" onClick={props.onOpen}>
            {gt({ context: "verb, opens a bot's chat or the session it is about" })`Open`}
          </Button>
        </div>
      </div>
    </div>
  );
}
