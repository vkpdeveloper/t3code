import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import {
  isAtomCommandInterrupted,
  runAtomCommand,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import type { Bot, BotUpdateInput } from "@t3tools/contracts/bot";
import { msg } from "gt-i18n";
import { useEffect, useRef, useState } from "react";

import { m as mNow, useMessages } from "../../i18n/messages.ts";
import { onAppStateChange } from "../../platform/deviceSignals.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { alert } from "../../ui/uikit.ts";

type BotChanges = Partial<Omit<BotUpdateInput, "botId">>;

/** Saves a bot's settings one change at a time; `bot` has each change from the tap on. */
export function useBotChanges(entry: EnvironmentBot) {
  const m = useMessages();
  const { environmentId } = entry;
  const [saved, setSaved] = useState<Bot | null>(null);
  const [sending, setSending] = useState<ReadonlyArray<BotChanges>>([]);
  // The reply can come before the list of bots has the change.
  const known = saved !== null && saved.updatedAt > entry.bot.updatedAt ? saved : entry.bot;
  const bot: Bot = Object.assign({}, known, ...sending);

  /** Resolves to why it failed, or null. */
  const send = async (changes: BotChanges): Promise<string | null> => {
    setSending((current) => [...current, changes]);
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.updateBot, {
      environmentId,
      input: { botId: entry.bot.id, ...changes },
    });
    if (result._tag === "Success") setSaved(result.value.bot);
    setSending((current) => current.filter((candidate) => candidate !== changes));
    if (result._tag === "Success" || isAtomCommandInterrupted(result)) return null;
    return (
      errorDisplayMessage(squashAtomCommandFailure(result), m) ??
      m(msg("Could not save the change"))
    );
  };
  const save = async (changes: BotChanges) => {
    const problem = await send(changes);
    if (problem !== null) alert(m(msg("Could not save the change")), problem);
  };
  return { bot, send, save };
}

const TYPING_PAUSE_MS = 1_000;

/**
 * A typed setting: shown as typed, saved after a pause, or at once when its page closes or the app
 * leaves the screen. `save` resolves to what is wrong, or null.
 */
export function useTypedSetting<Value>(
  initial: Value,
  save: (value: Value) => Promise<string | null>,
) {
  const [value, setValue] = useState(initial);
  const [problem, setProblem] = useState<string | null>(null);
  const waiting = useRef<{
    readonly run: () => Promise<string | null>;
    readonly timer: ReturnType<typeof setTimeout>;
  } | null>(null);
  useEffect(() => {
    const flush = (done: (left: string | null) => void) => {
      if (waiting.current === null) return;
      clearTimeout(waiting.current.timer);
      void waiting.current.run().then(done);
    };
    const stopWatching = onAppStateChange((state) => {
      if (state !== "active") flush(setProblem);
    });
    return () => {
      stopWatching();
      flush((left) => {
        if (left !== null) alert(mNow(msg("Could not save the change")), left);
      });
    };
  }, []);
  const change = (next: Value) => {
    setValue(next);
    setProblem(null);
    if (waiting.current !== null) clearTimeout(waiting.current.timer);
    const run = () => {
      waiting.current = null;
      return save(next);
    };
    waiting.current = {
      run,
      timer: setTimeout(() => void run().then(setProblem), TYPING_PAUSE_MS),
    };
  };
  return { value, change, problem };
}
