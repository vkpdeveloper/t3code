import { useAtomValue } from "@effect/atom-react";
import { useFocusEffect } from "@react-navigation/native";
import { resolveBotPetSheets } from "@t3tools/client-runtime/bots";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  botPetFit,
  BotPetId,
  type BotPetFit,
  type BotPetListResult,
  type BotPetMoods,
  type BotPetSpecies,
  type BuiltInBotPetId,
} from "@t3tools/contracts/botPets";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import type { ImageSource } from "expo-image";
import { msg, type Msg } from "gt-react-native";
import { useCallback } from "react";
import type { ImageRequireSource } from "react-native";

import { appAtomRegistry } from "../../state/atom-registry";
import { useAssetUrlState } from "../../state/assets";
import { botPetEnvironment } from "../../state/bots";

// The web app serves these sheets; Metro bundles the same files, so the art lives in one place.
export const BUILT_IN_SHEETS: Readonly<Record<BuiltInBotPetId, ImageRequireSource>> = {
  cat: require("../../../../web/public/bots/pets/cat.png"),
  dog: require("../../../../web/public/bots/pets/dog.png"),
  "guinea-pig": require("../../../../web/public/bots/pets/guinea-pig.png"),
  rabbit: require("../../../../web/public/bots/pets/rabbit.png"),
  hamster: require("../../../../web/public/bots/pets/hamster.png"),
  mouse: require("../../../../web/public/bots/pets/mouse.png"),
  parrot: require("../../../../web/public/bots/pets/parrot.png"),
  goldfish: require("../../../../web/public/bots/pets/goldfish.png"),
};

export const PET_SPECIES_LABELS: Readonly<Record<BotPetSpecies, string | Msg>> = {
  cat: msg("Cat"),
  dog: msg("Dog"),
  "guinea-pig": msg("Guinea pig"),
  rabbit: msg("Rabbit"),
  hamster: msg("Hamster"),
  mouse: msg("Mouse"),
  parrot: msg("Parrot"),
  goldfish: msg("Goldfish"),
  other: msg({ context: "species of pet" })`Other`,
};

/** One sheet in `states` order. Null source: a server sheet whose URL is still on its way. */
export interface BotPetSheet {
  readonly source: ImageSource | ImageRequireSource | null;
  readonly states: ReadonlyArray<string>;
}

export interface BotPetSprite {
  readonly id: BotPetId;
  readonly label: string | Msg;
  readonly custom: boolean;
  readonly base: BotPetSheet;
  readonly overlay: BotPetSheet | null;
  /** Motions it learned, which it can play. */
  readonly learned: ReadonlyArray<string>;
  /** Learned motions' moods, as stored when they were learned. */
  readonly moods?: BotPetMoods | undefined;
  /** Base states a custom pet still has to draw; they play idle until then. */
  readonly missing?: ReadonlyArray<string>;
  /** How to draw it in a square avatar, the same for every state. */
  readonly fit: BotPetFit;
}

const NO_PET_LIST = Atom.make(AsyncResult.initial<BotPetListResult>()).pipe(
  Atom.withLabel("mobile-bot-pets-none"),
);

/** The environment's custom pets and learned motions; null while loading or unsupported. */
export function useBotPetList(environmentId: EnvironmentId | null): BotPetListResult | null {
  const result = useAtomValue(
    environmentId === null ? NO_PET_LIST : botPetEnvironment.list({ environmentId, input: {} }),
  );
  return AsyncResult.getOrElse(result, () => null);
}

/**
 * Everything needed to draw a pet. A server sheet caches under the pet and its revision, not
 * the signed URL, so every avatar of a pet shares one decoded bitmap across URL refreshes.
 */
export function useBotPet(environmentId: EnvironmentId | null, petId: string): BotPetSprite {
  const list = useBotPetList(environmentId);
  const sheets = resolveBotPetSheets(list, petId);
  const own = sheets.kind === "custom" ? sheets.pet : sheets.overlay;
  const ownId = sheets.kind === "custom" ? sheets.pet.id : BotPetId.make(sheets.builtIn);
  const asset = useAssetUrlState(
    environmentId,
    own === null ? null : { _tag: "bot-pet-sheet", petId: ownId },
    own?.updatedAt ?? null,
  );
  const ownSource: ImageSource | null =
    asset._tag === "Success" && own !== null
      ? { uri: asset.url, cacheKey: `t3-bot-pet:${environmentId}:${ownId}:${own.updatedAt}` }
      : null;
  if (sheets.kind === "custom") {
    return {
      id: sheets.pet.id,
      label: sheets.pet.label,
      custom: true,
      base: { source: ownSource, states: sheets.states },
      overlay: null,
      learned: sheets.learned,
      moods: sheets.pet.moods,
      missing: sheets.pet.missing ?? [],
      fit: botPetFit(null),
    };
  }
  return {
    id: BotPetId.make(sheets.builtIn),
    label: PET_SPECIES_LABELS[sheets.builtIn],
    custom: false,
    base: { source: BUILT_IN_SHEETS[sheets.builtIn], states: sheets.states },
    overlay: sheets.overlay === null ? null : { source: ownSource, states: sheets.overlay.states },
    learned: sheets.learned,
    moods: sheets.overlay?.moods,
    fit: botPetFit(sheets.builtIn),
  };
}

// A pet the add-pet screen just queued, for the screen it returns to to pick.
const startedPetAtom = Atom.make<{
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
} | null>(null).pipe(Atom.keepAlive, Atom.withLabel("mobile-bot-pet-started"));

export const markPetStarted = (environmentId: EnvironmentId, petId: BotPetId) =>
  appAtomRegistry.set(startedPetAtom, { environmentId, petId });

/** Picks a pet the add-pet screen queued for this machine, once, when this screen is back. */
export function usePickStartedPet(environmentId: EnvironmentId, pick: (petId: BotPetId) => void) {
  useFocusEffect(
    useCallback(() => {
      const started = appAtomRegistry.get(startedPetAtom);
      if (started === null || started.environmentId !== environmentId) return;
      appAtomRegistry.set(startedPetAtom, null);
      pick(started.petId);
    }, [environmentId, pick]),
  );
}
