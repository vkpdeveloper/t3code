import {
  BOT_PET_COLUMNS,
  BOT_PET_FRAMES_PER_STATE,
  type BotPetId,
  type EnvironmentId,
} from "@t3tools/contracts";
import { useGT } from "gt-react";

import { useAssetUrlState } from "../../../assets/assetUrls";
import { usePetOwnSheet } from "./usePetJobs";

const FRAME_SIZE = 64;

/** The 4 frames of one state side by side, still, so nothing repaints. */
export function PetFrames({
  environmentId,
  petId,
  stateId,
}: {
  readonly environmentId: EnvironmentId;
  readonly petId: BotPetId;
  readonly stateId: string;
}) {
  const gt = useGT();
  const pet = usePetOwnSheet(environmentId, petId);
  const cell = pet.locate(stateId);
  const sheet = useAssetUrlState(
    environmentId,
    pet.sheet === null ? null : { _tag: "bot-pet-sheet", petId },
    pet.sheet,
  );
  if (cell === null || sheet._tag !== "Success") return null;
  return (
    <div role="img" aria-label={gt`New motion frames`} className="flex gap-2">
      {Array.from({ length: BOT_PET_FRAMES_PER_STATE }, (_, frame) => (
        <div
          key={frame}
          className="size-16 rounded-md bg-muted bg-no-repeat"
          style={{
            backgroundImage: `url(${JSON.stringify(sheet.url)})`,
            backgroundSize: `${BOT_PET_COLUMNS * FRAME_SIZE}px auto`,
            backgroundPosition: `-${(cell.column + frame) * FRAME_SIZE}px -${cell.row * FRAME_SIZE}px`,
          }}
        />
      ))}
    </div>
  );
}
