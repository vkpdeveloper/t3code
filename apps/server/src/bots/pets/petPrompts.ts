import type { BotPetSpecies } from "@t3tools/contracts/botPets";

/** The look every pet shares, built-in or made from a photo. */
const PET_HOUSE_STYLE = [
  "Soft 3D rendered collectible-toy look.",
  "A real animal, slightly stylized: real fur, feathers or scales and real anatomy, with a slightly larger head and eyes.",
  "Not a robot, not a cartoon mascot, not pixel art, not a plush toy.",
  "No clothing, accessories or props.",
  "Soft key light from the top left, gentle shadows on the body only, no cast shadow on the ground.",
  "Three-quarter front view at eye level. The whole body is in frame in every cell.",
  "Fur, feathers, fins and whiskers are fully opaque, with no glow, and nothing on the animal is tinted or lit by the background.",
  "Flat pure magenta #FF00FF background filling every cell edge to edge, with no gradient, texture, floor or vignette.",
].join(" ");

/** The 2 x 2 frame grid every generated state is drawn as, and how its frames must move. */
const PET_MOTION_GRID = [
  "A square image split into an exact 2 by 2 grid of 4 equal square cells, with no gutters, borders, frame lines, labels or text.",
  "Frame 1 is top left, frame 2 top right, frame 3 bottom left, frame 4 bottom right.",
  "The 4 frames are one continuous small motion played 1, 2, 3, 4, 3, 2 as a loop: frame 1 is the rest pose, frames 2 and 3 move step by step, and frame 4 is the furthest point of the motion.",
  "Neighbouring frames differ only a little: the same pose with small changes such as breathing, a blink, the mouth or beak opening in steps, a tail swaying or the head turning a few degrees. Never a different pose in each frame.",
  "The animal has the same size, position and facing direction in every frame, and its feet or belly stay on the same ground line, unless the motion is a small hop that rises and comes back down across the frames.",
  "The animal never touches or crosses a cell edge.",
].join(" ");

/** What each base state looks like across its 4 frames. */
export const PET_STATE_DESCRIPTIONS: Readonly<Record<string, string>> = {
  idle: "standing or sitting relaxed, breathing gently, eyes closing into a slow blink by the last frame",
  sleeping: "curled up asleep with eyes closed, body rising with a slow breath",
  greeting:
    "looking at the viewer and raising a paw, wing or fin a little higher each frame in a friendly wave",
  thinking: "tilting the head a little further each frame, looking up and to the side, thoughtful",
  working: "focused and busy, pawing or pecking at something just out of frame below",
  searching: "sniffing the air and turning the head from the viewer toward one side, curious",
  talking: "facing the viewer with the mouth or beak opening wider each frame, as if chatting",
  happy: "delighted, eyes bright, rising in a small hop that peaks in the last frame",
  "needs-you":
    "looking straight at the viewer, alert and expectant, leaning in a little more each frame",
  oops: "startled and a little embarrassed, ears or feathers flattening as it leans back",
  calling:
    "turned a little to one side, calling out to a friend off to that side, the mouth or beak opening and a paw, wing or fin lifting toward it",
  answering:
    "turning back to the viewer with news, ears or crest perking up and the mouth or beak opening a little more each frame",
};

const PET_SPECIES_HINTS: Readonly<Record<BotPetSpecies, string>> = {
  cat: "A cat: expressive ears and tail, graceful, sits upright with front paws together.",
  dog: "A dog: wagging tail, expressive ears, sits or stands on four legs.",
  "guinea-pig": "A guinea pig: round body, short legs, no visible tail, moves in small hops.",
  rabbit: "A rabbit: long ears that move with emotion, twitching nose, sits on its haunches.",
  hamster: "A hamster: round and compact, full cheeks, small front paws held up.",
  mouse: "A mouse: small and quick, large round ears, long thin tail, whiskers.",
  parrot:
    "A parrot: perches on its feet with no perch drawn, expressive crest and wings, curved beak.",
  goldfish:
    "A goldfish: floats upright in the air with no water or bowl drawn, flowing fins and tail.",
  other: "Keep the animal's natural posture, movement and anatomy.",
};

const IMAGE_TOOL_ONLY =
  "Use your image generation tool to make exactly one image. Do not run commands, edit files or use any other tool. Reply only with DONE.";

/** One image of one state's 4 frames, for a pet made from the attached photo. */
export const photoPetStatePrompt = (input: {
  readonly species: BotPetSpecies;
  readonly state: { readonly id: string; readonly description: string };
  readonly hasStyleReference: boolean;
}) =>
  [
    IMAGE_TOOL_ONLY,
    "Draw 4 animation frames of the exact animal in the first attached photo.",
    "Keep the same markings, colours, patterns, eye colour and coat as the photo in every frame, so the owner recognises their own pet.",
    input.hasStyleReference
      ? "The second attached image shows this pet already drawn in the house style; match it exactly in look, size in the cell, ground line and lighting."
      : "",
    PET_SPECIES_HINTS[input.species],
    `The motion, "${input.state.id}": ${input.state.description}.`,
    PET_MOTION_GRID,
    PET_HOUSE_STYLE,
  ]
    .filter(Boolean)
    .join("\n\n");

/** One image of 4 frames of a new motion for the pet in the attached sheet. */
export const learnMotionPrompt = (input: {
  readonly species: BotPetSpecies;
  readonly motion: string;
  readonly hasPhoto: boolean;
}) =>
  [
    IMAGE_TOOL_ONLY,
    "The first attached image is a sprite sheet of a pet in its house style. Draw that same pet doing a new motion in 4 animation frames.",
    `The new motion: ${input.motion}.`,
    "Keep the pet identical to the sheet in look, markings, colours, scale and lighting.",
    input.hasPhoto
      ? "The second attached image is a photo of the real pet; keep its markings and colours."
      : "",
    PET_SPECIES_HINTS[input.species],
    PET_MOTION_GRID,
    PET_HOUSE_STYLE,
  ]
    .filter(Boolean)
    .join("\n\n");
