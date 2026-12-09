import { BOT_PET_MOVING_STATES, type BotPetState } from "@t3tools/client-runtime/bots";
import type { CSSProperties } from "react";

import { cn } from "~/lib/utils";
import { type BotPet, petStateCell } from "./petRegistry";

/**
 * One frame of a pet's sheet, stepping through the state's frames only while the bot is busy or
 * `animate` asks (on hover); a resting pet holds a still frame and costs no repaints.
 */
export function BotPetAvatar({
  pet,
  state,
  size,
  animate = false,
  className,
}: {
  readonly pet: BotPet;
  readonly state: BotPetState;
  readonly size: number;
  readonly animate?: boolean;
  readonly className?: string;
}) {
  const { column, row } = petStateCell(pet, state);
  const moving = animate || BOT_PET_MOVING_STATES.has(state);
  const style = {
    width: size,
    height: size,
    backgroundImage: `url("${pet.sheetUrl}")`,
    backgroundSize: `${pet.grid.columns * size}px ${pet.grid.rows * size}px`,
    backgroundPositionY: `${-row * size}px`,
    backgroundPositionX: `${-column * size}px`,
    "--pet-x": `${-column * size}px`,
    "--pet-run": `${pet.grid.framesPerState * size}px`,
    "--pet-steps": pet.grid.framesPerState,
  } as CSSProperties;
  return (
    <span
      aria-hidden
      className={cn("inline-block shrink-0 bg-no-repeat", moving && "t3-bot-pet-moving", className)}
      style={style}
    />
  );
}
