import {
  BOT_PET_COLUMNS,
  BOT_PET_FRAME_MS,
  botPetStateLoop,
  locateBotPetState,
} from "@t3tools/contracts/botPets";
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

const CONFETTI_COLORS = ["bg-primary", "bg-warning", "bg-success", "bg-info", "bg-destructive"];
// Ten pieces fanned out evenly, each flying a little further than the last.
const CONFETTI_PIECES = Array.from({ length: 10 }, (_, index) => {
  const angle = (index / 10) * 2 * Math.PI + 0.3;
  const reach = 0.55 + (index % 3) * 0.12;
  return {
    id: index,
    x: Math.cos(angle) * reach,
    y: Math.sin(angle) * reach - 0.15,
    turn: (index % 2 === 0 ? 1 : -1) * (180 + index * 25),
    color: CONFETTI_COLORS[index % CONFETTI_COLORS.length]!,
  };
});

/** A burst of confetti around a pet cheering a win. It plays once, then holds nothing. */
function PetConfetti({ size }: { readonly size: number }) {
  const piece = Math.max(2, Math.round(size / 9));
  return CONFETTI_PIECES.map((confetti) => (
    <span
      key={confetti.id}
      className={cn("t3-bot-pet-confetti pointer-events-none absolute rounded-xs", confetti.color)}
      style={
        {
          left: "50%",
          top: "50%",
          width: piece,
          height: piece * 1.6,
          "--confetti-x": `${Math.round(confetti.x * size)}px`,
          "--confetti-y": `${Math.round(confetti.y * size)}px`,
          "--confetti-turn": `${confetti.turn}deg`,
        } as CSSProperties
      }
    />
  ));
}

/**
 * One frame of a pet's sheet in a `size` square, stepping through the state's frames only while
 * the bot is busy or `animate` asks (on hover or a reaction); a resting pet holds a still frame
 * and costs no repaints. The pet's fit places it the same way in every state, so avatars of any
 * pet line up beside text and with each other.
 */
export function BotPetAvatar({
  pet,
  state,
  size,
  animate = false,
  hold = false,
  confetti = false,
  className,
}: {
  readonly pet: BotPet;
  readonly state: string;
  readonly size: number;
  readonly animate?: boolean;
  /** Holds a still frame even in a busy state, for a surface that plays motions only briefly. */
  readonly hold?: boolean;
  /** A one-shot burst of confetti while the pet cheers a win. */
  readonly confetti?: boolean;
  readonly className?: string;
}) {
  const frame = petStateFrame(pet, state);
  const box = cn("relative inline-block shrink-0", className);
  if (frame === null) {
    return <span aria-hidden className={box} style={{ width: size, height: size }} />;
  }
  // Whole pixels for the drawn frame and its offset keep every frame edge on a pixel boundary,
  // so the browser's smoothing never reaches into the neighbouring frame.
  const cell = Math.round(size * pet.fit.cell);
  const moving = animate || (!hold && BOT_PET_MOVING_STATES.has(state));
  const rows = Math.ceil(frame.sheet.states.length / 2);
  const style = {
    left: Math.round(pet.fit.left * size),
    top: Math.round(pet.fit.top * size),
    width: cell,
    height: cell,
    backgroundImage: `url(${JSON.stringify(frame.sheet.url)})`,
    backgroundSize: `${BOT_PET_COLUMNS * cell}px ${rows * cell}px`,
    backgroundPositionY: `${-frame.row * cell}px`,
    backgroundPositionX: `${-frame.column * cell}px`,
    "--pet-x": `${-frame.column * cell}px`,
    "--pet-cell": `${cell}px`,
    "--pet-frame-ms": `${BOT_PET_FRAME_MS}ms`,
  } as CSSProperties;
  return (
    <span aria-hidden className={box} style={{ width: size, height: size }}>
      <span
        className={cn(
          "pointer-events-none absolute bg-no-repeat",
          moving &&
            (botPetStateLoop(pet.id, state) === "cycle"
              ? "t3-bot-pet-cycle"
              : "t3-bot-pet-pingpong"),
        )}
        style={style}
      />
      {confetti ? <PetConfetti size={size} /> : null}
    </span>
  );
}
