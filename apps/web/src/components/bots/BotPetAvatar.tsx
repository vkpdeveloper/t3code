import { BOT_PET_COLUMNS, BOT_PET_FRAMES_PER_STATE, locateBotPetState } from "@t3tools/contracts";
import { BOT_PET_MOVING_STATES } from "@t3tools/client-runtime/bots";
import type { CSSProperties } from "react";

import { cn } from "~/lib/utils";
import type { BotPet } from "./petRegistry";

/** Where `state` is drawn, falling back to idle for a state the pet lacks or a sheet still loading. */
function petStateFrame(pet: BotPet, state: string) {
  const found = locateBotPetState(pet.base, pet.overlay ?? undefined, state);
  const sheet = found?.sheet === "overlay" ? pet.overlay : pet.base;
  if (found !== null && sheet?.url != null)
    return { ...found, sheet: { ...sheet, url: sheet.url } };
  const idle = locateBotPetState(pet.base, undefined, "idle");
  return idle === null || pet.base.url === null
    ? null
    : { ...idle, sheet: { ...pet.base, url: pet.base.url } };
}

/**
 * One frame of a pet's sheet, stepping through the state's frames only while the bot is busy or
 * `animate` asks (on hover or a reaction); a resting pet holds a still frame and costs no repaints.
 */
export function BotPetAvatar({
  pet,
  state,
  size,
  animate = false,
  className,
}: {
  readonly pet: BotPet;
  readonly state: string;
  readonly size: number;
  readonly animate?: boolean;
  readonly className?: string;
}) {
  const frame = petStateFrame(pet, state);
  if (frame === null) {
    return (
      <span
        aria-hidden
        className={cn("inline-block shrink-0", className)}
        style={{ width: size, height: size }}
      />
    );
  }
  const moving = animate || BOT_PET_MOVING_STATES.has(state);
  const rows = Math.ceil(frame.sheet.states.length / 2);
  const style = {
    width: size,
    height: size,
    backgroundImage: `url(${JSON.stringify(frame.sheet.url)})`,
    backgroundSize: `${BOT_PET_COLUMNS * size}px ${rows * size}px`,
    backgroundPositionY: `${-frame.row * size}px`,
    backgroundPositionX: `${-frame.column * size}px`,
    "--pet-x": `${-frame.column * size}px`,
    "--pet-run": `${BOT_PET_FRAMES_PER_STATE * size}px`,
    "--pet-steps": BOT_PET_FRAMES_PER_STATE,
    ...(pet.scale === 1 ? {} : { scale: pet.scale }),
  } as CSSProperties;
  return (
    <span
      aria-hidden
      className={cn("inline-block shrink-0 bg-no-repeat", moving && "t3-bot-pet-moving", className)}
      style={style}
    />
  );
}
