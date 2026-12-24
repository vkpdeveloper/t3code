import { useAtomValue } from "@effect/atom-react";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BUILT_IN_BOT_PET_IDS,
  BUILT_IN_BOT_PET_SHEET_STATES,
  learnedBotPetStates,
  botPetFit,
  BotPetId,
  builtInBotPetSheetPath,
  isBuiltInBotPetId,
  type BotPetFit,
  type BotPetListResult,
  type BotPetMoods,
  type BuiltInBotPetId,
} from "@t3tools/contracts/botPets";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import type { Msg } from "gt-react";

import { useAssetUrlState } from "../../assets/assetUrls";
import { botPetEnvironment } from "../../state/botPets";
import { PET_SPECIES_LABELS } from "./pets/petCopy";

/** One sheet: 8 columns, each row two states of 4 frames, in `states` order. Null url: loading. */
export interface BotPetSheet {
  readonly url: string | null;
  readonly states: ReadonlyArray<string>;
}

/**
 * Everything needed to draw a pet. A custom pet keeps every state on its own sheet; a built-in
 * pet draws its base states from the bundled sheet and its learned ones from `overlay`.
 */
export interface BotPet {
  readonly id: BotPetId;
  readonly label: string | Msg;
  readonly custom: boolean;
  readonly base: BotPetSheet;
  readonly overlay: BotPetSheet | null;
  /** Motions it learned, which it can play and forget. */
  readonly learned: ReadonlyArray<string>;
  /** Learned motions' moods, as stored when they were learned. */
  readonly moods?: BotPetMoods | undefined;
  /** Base states a custom pet still has to draw; they play idle until then. */
  readonly missing?: ReadonlyArray<string>;
  /** How to draw it in a square avatar, the same for every state. */
  readonly fit: BotPetFit;
}

export const BUILT_IN_PET_IDS = BUILT_IN_BOT_PET_IDS.map((id) => BotPetId.make(id));

const NO_PET_LIST = Atom.make(AsyncResult.initial<BotPetListResult>()).pipe(
  Atom.withLabel("web-bot-pets-none"),
);

/** The environment's custom pets and learned motions; null while loading or unsupported. */
export function useBotPetList(environmentId: EnvironmentId | null): BotPetListResult | null {
  const result = useAtomValue(
    environmentId === null ? NO_PET_LIST : botPetEnvironment.list({ environmentId, input: {} }),
  );
  return AsyncResult.getOrElse(result, () => null);
}

const builtInSheetUrl = (id: BuiltInBotPetId) =>
  `${import.meta.env.BASE_URL.replace(/\/$/, "")}${builtInBotPetSheetPath(id)}`;

/** A pet this client cannot find, such as one from a newer server, draws as the first built-in. */
export function useBotPet(environmentId: EnvironmentId | null, petId: string): BotPet {
  const list = useBotPetList(environmentId);
  const custom = list?.custom.find((pet) => pet.id === petId);
  const overlay = custom === undefined ? list?.overlays.find((o) => o.petId === petId) : undefined;
  const own = custom ?? overlay;
  const sheet = useAssetUrlState(
    environmentId,
    own === undefined ? null : { _tag: "bot-pet-sheet", petId: BotPetId.make(petId) },
    own?.sheet ?? null,
  );
  const ownUrl = sheet._tag === "Success" ? sheet.url : null;
  if (custom !== undefined) {
    return {
      id: custom.id,
      label: custom.label,
      custom: true,
      base: { url: ownUrl, states: custom.states },
      overlay: null,
      learned: learnedBotPetStates(custom.states),
      moods: custom.moods,
      missing: custom.missing ?? [],
      fit: botPetFit(null),
    };
  }
  const builtIn = isBuiltInBotPetId(petId) ? petId : BUILT_IN_BOT_PET_IDS[0];
  return {
    id: BotPetId.make(builtIn),
    label: PET_SPECIES_LABELS[builtIn],
    custom: false,
    base: { url: builtInSheetUrl(builtIn), states: BUILT_IN_BOT_PET_SHEET_STATES },
    overlay: overlay === undefined ? null : { url: ownUrl, states: overlay.states },
    learned: overlay?.states ?? [],
    moods: overlay?.moods,
    fit: botPetFit(builtIn),
  };
}
