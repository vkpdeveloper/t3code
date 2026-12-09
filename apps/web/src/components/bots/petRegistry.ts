import { BOT_PET_STATES, type BotPetState } from "@t3tools/client-runtime/bots";
import {
  BUILT_IN_BOT_PET_IDS,
  BotPetId,
  builtInBotPetSheetPath,
  type BuiltInBotPetId,
} from "@t3tools/contracts";
import { msg, type Msg } from "gt-react";

/**
 * A pet is data: its sheet and which states it draws. Each sheet row holds two states of
 * `framesPerState` frames, in `states` order, so a pet with more states has more rows.
 */
export interface BotPet {
  readonly id: BotPetId;
  readonly label: string | Msg;
  readonly sheetUrl: string;
  readonly grid: {
    readonly columns: number;
    readonly rows: number;
    readonly framesPerState: number;
  };
  readonly states: ReadonlyArray<BotPetState>;
}

const SPECIES_LABELS: Record<BuiltInBotPetId, string | Msg> = {
  cat: msg({ context: "pet animal" })`Cat`,
  dog: msg({ context: "pet animal" })`Dog`,
  "guinea-pig": msg({ context: "pet animal" })`Guinea pig`,
  rabbit: msg({ context: "pet animal" })`Rabbit`,
  hamster: msg({ context: "pet animal" })`Hamster`,
  mouse: msg({ context: "pet animal" })`Mouse`,
  parrot: msg({ context: "pet animal" })`Parrot`,
  goldfish: msg({ context: "pet animal" })`Goldfish`,
};

const STANDARD_GRID = { columns: 8, rows: 5, framesPerState: 4 } as const;

export const BUILT_IN_PETS: ReadonlyArray<BotPet> = BUILT_IN_BOT_PET_IDS.map((id) => ({
  id: BotPetId.make(id),
  label: SPECIES_LABELS[id],
  sheetUrl: `${import.meta.env.BASE_URL.replace(/\/$/, "")}${builtInBotPetSheetPath(id)}`,
  grid: STANDARD_GRID,
  states: BOT_PET_STATES,
}));

/** Unknown ids, such as a custom pet this client cannot draw yet, show the first built-in pet. */
export function resolveBotPet(id: string): BotPet {
  return BUILT_IN_PETS.find((pet) => pet.id === id) ?? BUILT_IN_PETS[0]!;
}

/** The cell of a state's first frame; a state the pet lacks falls back to idle. */
export function petStateCell(pet: BotPet, state: BotPetState) {
  const index = Math.max(0, pet.states.indexOf(state));
  const perRow = pet.grid.columns / pet.grid.framesPerState;
  return {
    column: (index % perRow) * pet.grid.framesPerState,
    row: Math.floor(index / perRow),
  };
}
