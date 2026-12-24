import type { BotStatusLine } from "@t3tools/client-runtime/bots";
import type { BotActivityEntry } from "@t3tools/contracts/bot";
import { msg, type Msg, part, plural } from "gt-i18n";

import type { MessageResolver } from "../../i18n/messages.ts";

/** The status line of a bot that is neither at work nor waiting on the user, in plain words. */
export function botStatusText(
  line: BotStatusLine,
  resolve: MessageResolver,
  /** The project of the session it just started. */
  projectTitle: string | null,
): string {
  switch (line.kind) {
    case "oops":
      return resolve(msg({ context: "status of a bot" })`Failed`);
    case "sleeping":
      return resolve(msg({ context: "status of a bot" })`Sleeping`);
    case "new-messages": {
      const count = line.count;
      return resolve(
        msg`${plural(
          { count },
          { one: part`${{ count }} new message`, other: part`${{ count }} new messages` },
        )}`,
      );
    }
    case "session":
      return projectTitle === null
        ? resolve(msg`Started a session`)
        : resolve(msg`Started a session in ${{ project: projectTitle }}`);
    default:
      return resolve(msg({ context: "status of a bot" })`Ready`);
  }
}

export const BOT_RUN_TRIGGER_LABELS: Readonly<Record<BotActivityEntry["trigger"], string | Msg>> = {
  routine: msg({ context: "what started a bot's run" })`Routine`,
  webhook: msg({ context: "what started a bot's run" })`From another app`,
  bot_message: msg({ context: "what started a bot's run" })`Another bot asked`,
  session: msg({ context: "what started a bot's run" })`A session it watches`,
  pr: msg({ context: "what started a bot's run" })`A pull request`,
  task: msg({ context: "what started a bot's run" })`Helper`,
  reaction: msg({ context: "what started a bot's run" })`Your reaction`,
  brief: msg({ context: "what started a bot's run" })`Morning brief`,
  tag: msg({ context: "what started a bot's run" })`You tagged it`,
  glance: msg({ context: "what started a bot's run" })`Looked at your screen`,
};

export const BOT_RUN_OUTCOME_LABELS: Readonly<Record<BotActivityEntry["outcome"], string | Msg>> = {
  running: msg({ context: "bot run outcome" })`Running`,
  replied: msg({ context: "bot run outcome" })`Replied`,
  answered: msg({ context: "bot run outcome, a reply sent to another bot" })`Answered a bot`,
  acted: msg({ context: "something a bot did to a session it manages" })`Worked on a session`,
  stayed_quiet: msg({ context: "bot run outcome" })`Nothing to report`,
  failed: msg({ context: "bot run outcome" })`Failed`,
  skipped: msg({ context: "bot run outcome" })`Skipped`,
};
