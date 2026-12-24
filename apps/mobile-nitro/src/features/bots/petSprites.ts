import { useAtomValue } from "@effect/atom-react";
import { resolveBotPetSheets } from "@t3tools/client-runtime/bots";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_PET_COLUMNS,
  botPetFit,
  BotPetId,
  type BotPetFit,
  type BotPetListResult,
  type BotPetMoods,
  type BotPetSpecies,
  type BuiltInBotPetId,
  locateBotPetState,
} from "@t3tools/contracts/botPets";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { msg, type Msg } from "gt-i18n";
import { type Image, ImageLoader } from "nitro-ui-renderer/hybrids";
import { useEffect, useEffectEvent, useState } from "react";

// The web app serves these sheets; the bundler packages the same files, so the art lives in one place.
import catSheet from "../../../../web/public/bots/pets/cat.png";
import dogSheet from "../../../../web/public/bots/pets/dog.png";
import goldfishSheet from "../../../../web/public/bots/pets/goldfish.png";
import guineaPigSheet from "../../../../web/public/bots/pets/guinea-pig.png";
import hamsterSheet from "../../../../web/public/bots/pets/hamster.png";
import mouseSheet from "../../../../web/public/bots/pets/mouse.png";
import parrotSheet from "../../../../web/public/bots/pets/parrot.png";
import rabbitSheet from "../../../../web/public/bots/pets/rabbit.png";
import { useIsFocused } from "../../lib/screenState.ts";
import { useAssetUrlState } from "../../state/assets.ts";
import { botPetEnvironment } from "../../state/bots.ts";
import { appAtomRegistry } from "../../state/registry.ts";

export const BUILT_IN_SHEETS: Readonly<Record<BuiltInBotPetId, ImageLoader>> = {
  cat: catSheet,
  dog: dogSheet,
  "guinea-pig": guineaPigSheet,
  rabbit: rabbitSheet,
  hamster: hamsterSheet,
  mouse: mouseSheet,
  parrot: parrotSheet,
  goldfish: goldfishSheet,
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
  readonly source: ImageLoader | null;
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

// One loader per pet revision, whatever its signed URL is by now, so every avatar of a pet shares
// one download and one decode across URL refreshes.
const sheetLoaders = new Map<string, { url: string; readonly loader: ImageLoader }>();
const MAX_SHEET_LOADERS = 40;

export function petSheetLoader(key: string, url: string): ImageLoader {
  const known = sheetLoaders.get(key);
  if (known !== undefined) {
    known.url = url;
    return known.loader;
  }
  if (sheetLoaders.size >= MAX_SHEET_LOADERS) {
    sheetLoaders.delete(sheetLoaders.keys().next().value!);
  }
  const current = { url };
  const entry = Object.assign(current, {
    loader: new ImageLoader(
      async () => {
        const response = await fetch(current.url);
        if (!response.ok) throw new Error(`Pet sheet request failed with ${response.status}`);
        return response.arrayBuffer();
      },
      { allowCaching: true },
    ),
  });
  sheetLoaders.set(key, entry);
  return entry.loader;
}

const NO_PET_LIST = Atom.make(AsyncResult.initial<BotPetListResult>()).pipe(
  Atom.withLabel("nitro:bot-pets-none"),
);

/** The environment's custom pets and learned motions; null while loading or unsupported. */
export function useBotPetList(environmentId: EnvironmentId | null): BotPetListResult | null {
  const result = useAtomValue(
    environmentId === null ? NO_PET_LIST : botPetEnvironment.list({ environmentId, input: {} }),
  );
  return AsyncResult.getOrElse(result, () => null);
}

/** Everything needed to draw a pet. */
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
  const ownSource =
    asset._tag === "Success" && own !== null
      ? petSheetLoader(`${environmentId}:${ownId}:${own.updatedAt}`, asset.url)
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

/** Cuts one drawing out of a sheet. */
export function cropPetCell(
  sheet: Image,
  cell: { readonly column: number; readonly row: number },
): Promise<Image> {
  const size = sheet.width / BOT_PET_COLUMNS;
  const left = cell.column * size;
  const top = cell.row * size;
  return sheet.cropAsync(left, top, left + size, top + size);
}

/** The pet sitting idle, for native views that take one picture. Undefined until it is cut out. */
export function useBotPetStill({ base }: BotPetSprite): Image | undefined {
  const { source } = base;
  const cell = locateBotPetState(base, undefined, "idle");
  const column = cell?.column ?? 0;
  const row = cell?.row ?? 0;
  const [still, setStill] = useState<{ readonly source: ImageLoader; readonly image: Image }>();
  useEffect(() => {
    if (source === null) return;
    let current = true;
    source
      .loadImage()
      .then((sheet) => cropPetCell(sheet, { column, row }))
      .then((image) => {
        if (current) setStill({ source, image });
      })
      .catch((error: unknown) => console.warn("[bots] could not cut out a pet's picture", error));
    return () => {
      current = false;
    };
  }, [column, row, source]);
  return still?.source === source ? still?.image : undefined;
}

// A pet the add-pet screen just queued, for the screen it returns to to pick.
const startedPetAtom = Atom.make<{
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
} | null>(null).pipe(Atom.keepAlive, Atom.withLabel("nitro:bot-pet-started"));

export const markPetStarted = (environmentId: EnvironmentId, petId: BotPetId) =>
  appAtomRegistry.set(startedPetAtom, { environmentId, petId });

/** Picks a pet the add-pet screen queued for this machine, once, when this screen is back. */
export function usePickStartedPet(environmentId: EnvironmentId, pick: (petId: BotPetId) => void) {
  const focused = useIsFocused();
  const onPick = useEffectEvent(pick);
  useEffect(() => {
    if (!focused) return;
    const started = appAtomRegistry.get(startedPetAtom);
    if (started === null || started.environmentId !== environmentId) return;
    appAtomRegistry.set(startedPetAtom, null);
    onPick(started.petId);
  }, [environmentId, focused]);
}
