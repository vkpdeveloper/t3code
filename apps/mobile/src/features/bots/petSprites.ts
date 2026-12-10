import { useAtomValue } from "@effect/atom-react";
import { resolveBotPetSheets } from "@t3tools/client-runtime/bots";
import {
  botPetFit,
  BotPetId,
  type BotPetFit,
  type BotPetListResult,
  type BotPetSpecies,
  type BuiltInBotPetId,
  type EnvironmentId,
} from "@t3tools/contracts";
import type { ImageSource } from "expo-image";
import { AsyncResult, Atom } from "effect/reactivity";
import { msg, type Msg } from "gt-react-native";
import type { ImageRequireSource } from "react-native";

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
    fit: botPetFit(sheets.builtIn),
  };
}
