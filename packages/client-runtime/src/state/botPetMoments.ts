import * as Option from "effect/Option";
import * as Schema from "effect/Schema";
import * as Atom from "effect/reactivity/Atom";
import type * as AtomRegistry from "effect/reactivity/AtomRegistry";

import { type BotPetEvent, type BotPetMomentMemory, playBotPetEvents } from "../bots.ts";

const STORAGE_KEY = "t3code:bot-pet-moments:v1";

const MemoriesJson = Schema.fromJsonString(
  Schema.Record(
    Schema.String,
    Schema.Struct({
      played: Schema.Array(Schema.String),
      playing: Schema.NullOr(
        Schema.Struct({ kind: Schema.Literals(["win", "loss"]), startedAtMs: Schema.Number }),
      ),
    }),
  ),
);
const decodeMemories = Schema.decodeUnknownOption(MemoriesJson);
const encodeMemories = Schema.encodeSync(MemoriesJson);

type Memories = Readonly<Record<string, BotPetMomentMemory>>;

/** A small synchronous store on the device, such as `localStorage`. */
export interface BotPetMomentStorage {
  readonly getItem: (key: string) => string | null;
  readonly setItem: (key: string, value: string) => void;
}

/**
 * Which win or loss each bot's pet is playing, remembered on this device so a reload or reconnect
 * plays none again. Bots are keyed by the caller.
 */
export function createBotPetMoments(storage: BotPetMomentStorage | null) {
  const read = (): Memories => {
    try {
      const stored = storage?.getItem(STORAGE_KEY) ?? null;
      return stored === null ? {} : Option.getOrElse(decodeMemories(stored), () => ({}));
    } catch {
      return {};
    }
  };
  const memoriesAtom = Atom.make<Memories>(read()).pipe(
    Atom.keepAlive,
    Atom.withLabel("bot-pet-moments"),
  );
  const playingAtom = Atom.family((key: string) =>
    Atom.make((get) => get(memoriesAtom)[key]?.playing ?? null).pipe(
      Atom.withLabel(`bot-pet-moment:${key}`),
    ),
  );
  /** Starts the bot's next new event, if it has one and nothing plays. Safe to call often. */
  const play = (
    registry: AtomRegistry.AtomRegistry,
    key: string,
    events: ReadonlyArray<BotPetEvent>,
    nowMs: number,
  ) => {
    const memories = registry.get(memoriesAtom);
    const next = playBotPetEvents(memories[key], events, nowMs);
    if (next === memories[key]) return;
    const updated = { ...memories, [key]: next };
    registry.set(memoriesAtom, updated);
    try {
      storage?.setItem(STORAGE_KEY, encodeMemories(updated));
    } catch {
      // Storage the device blocks only costs a replay after the next reload.
    }
  };
  return { playingAtom, play };
}
