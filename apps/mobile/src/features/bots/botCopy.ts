import type { BotStatusLine } from "@t3tools/client-runtime/bots";
import type { BotActivityEntry } from "@t3tools/contracts/bot";
import { msg, plural, part, type Msg } from "gt-react-native";

import type { MessageResolver } from "../../i18n/messages";

/** A bot's one status line, in plain words. */
export function botStatusText(
  line: BotStatusLine,
  resolve: MessageResolver,
  projectTitle: (projectId: string) => string | null,
): string {
  switch (line.kind) {
    case "paused":
      return resolve(msg({ context: "status of a bot" })`Paused`);
    case "needs-you":
      return resolve(msg({ context: "status of a bot" })`Needs you`);
    case "oops":
      return resolve(msg({ context: "status of a bot" })`Something went wrong`);
    case "sleeping":
      return resolve(msg({ context: "status of a bot" })`Sleeping`);
    case "idle":
      return resolve(msg({ context: "status of a bot" })`Ready`);
    case "thinking":
      return resolve(msg({ context: "status of a bot" })`Thinking`);
    case "working":
      return resolve(msg({ context: "status of a bot" })`Working`);
    case "searching":
      return resolve(msg({ context: "status of a bot" })`Looking things up`);
    case "talking":
      return resolve(msg({ context: "status of a bot" })`Writing`);
    case "new-messages": {
      const count = line.count;
      return resolve(
        msg`${plural(
          { count },
          { one: part`${{ count }} new message`, other: part`${{ count }} new messages` },
        )}`,
      );
    }
    case "session": {
      const project = projectTitle(line.session.projectId);
      return project === null
        ? resolve(msg`Started a session`)
        : resolve(msg`Started a session in ${{ project }}`);
    }
  }
}

export const BOT_RUN_TRIGGER_LABELS: Readonly<Record<BotActivityEntry["trigger"], string | Msg>> = {
  routine: msg({ context: "what started a bot's run" })`Routine`,
  webhook: msg({ context: "what started a bot's run" })`Webhook`,
  bot_message: msg({ context: "what started a bot's run" })`Another bot asked`,
  session: msg({ context: "what started a bot's run" })`A session it watches`,
  pr: msg({ context: "what started a bot's run" })`A pull request`,
  task: msg({ context: "what started a bot's run" })`A helper finished`,
  reaction: msg({ context: "what started a bot's run" })`Your reaction`,
  brief: msg({ context: "what started a bot's run" })`Morning brief`,
  tag: msg({ context: "what started a bot's run" })`You tagged it`,
  glance: msg({ context: "what started a bot's run" })`Looked at your screen`,
};

export const BOT_RUN_OUTCOME_LABELS: Readonly<Record<BotActivityEntry["outcome"], string | Msg>> = {
  running: msg({ context: "bot run outcome" })`Running`,
  replied: msg({ context: "bot run outcome" })`Replied`,
  answered: msg({ context: "bot run outcome, a reply sent to another bot" })`Answered a bot`,
  acted: msg({ context: "something a bot did to a session it manages" })`Managed a session`,
  stayed_quiet: msg({ context: "bot run outcome" })`Stayed quiet`,
  failed: msg({ context: "bot run outcome" })`Failed`,
  skipped: msg({ context: "bot run outcome" })`Skipped`,
};
