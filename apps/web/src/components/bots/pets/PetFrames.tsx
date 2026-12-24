import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import {
  BOT_PET_COLUMNS,
  BOT_PET_FRAMES_PER_STATE,
  locateBotPetState,
} from "@t3tools/contracts/botPets";
import { useGT } from "gt-react";

import { useBotPet } from "../petRegistry";

const FRAME_SIZE = 40;

/** The 4 frames of one state side by side, still, so nothing repaints. */
export function PetFrames({
  environmentId,
  petId,
  stateId,
}: {
  readonly environmentId: EnvironmentId;
  readonly petId: string;
  readonly stateId: string;
}) {
  const gt = useGT();
  const pet = useBotPet(environmentId, petId);
  const cell = locateBotPetState(pet.base, pet.overlay ?? undefined, stateId);
  const sheet = cell?.sheet === "overlay" ? pet.overlay : pet.base;
  if (cell === null || sheet?.url == null) return null;
  const rows = Math.ceil(sheet.states.length / 2);
  return (
    <div role="img" aria-label={gt`New motion frames`} className="flex gap-2">
      {Array.from({ length: BOT_PET_FRAMES_PER_STATE }, (_, frame) => (
        <div
          key={frame}
          className="size-10 rounded-md bg-muted bg-no-repeat"
          style={{
            backgroundImage: `url(${JSON.stringify(sheet.url)})`,
            backgroundSize: `${BOT_PET_COLUMNS * FRAME_SIZE}px ${rows * FRAME_SIZE}px`,
            backgroundPosition: `-${(cell.column + frame) * FRAME_SIZE}px -${cell.row * FRAME_SIZE}px`,
          }}
        />
      ))}
    </div>
  );
}
