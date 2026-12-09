import type { BotPetSpecies } from "@t3tools/contracts";

/** The look every pet shares, built-in or made from a photo. */
const PET_HOUSE_STYLE = [
  "Soft 3D rendered collectible-toy look.",
  "A real animal, slightly stylized: real fur, feathers or scales and real anatomy, with a slightly larger head and eyes.",
  "Not a robot, not a cartoon mascot, not pixel art, not a plush toy.",
  "No clothing, accessories or props.",
  "Soft key light from the top left, gentle shadows on the body only, no cast shadow on the ground.",
  "Three-quarter front view at eye level. The whole body is in frame in every cell.",
  "Flat pure magenta #FF00FF background filling every cell edge to edge, with no gradient, texture, floor or vignette.",
  "An exact, even grid of equal cells with no gutters drawn, no borders, no frame lines, no labels and no text.",
  "The animal has the same size, position and ground line in every cell, and never touches or crosses a cell edge.",
].join(" ");

/** What each base state looks like across its 4 frames. */
export const PET_STATE_DESCRIPTIONS: Readonly<Record<string, string>> = {
  idle: "standing or sitting relaxed, breathing gently, a slow blink in one frame",
  sleeping: "curled up asleep with eyes closed, body rising and falling slightly",
  greeting: "looking at the viewer and greeting them with a small friendly gesture",
  thinking: "head tilted, looking up and to the side, thoughtful",
  working: "focused and busy, pawing or pecking at something just out of frame below",
  searching: "sniffing around and looking left and right, curious",
  talking: "facing the viewer with mouth or beak opening and closing as if chatting",
  happy: "delighted, bouncing slightly, eyes bright",
  "needs-you": "looking straight at the viewer, alert and expectant, asking for attention",
  oops: "startled and a little embarrassed, ears or feathers flattened, stepping back",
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

const statesLine = (states: ReadonlyArray<{ readonly id: string; readonly description: string }>) =>
  states
    .map(
      (state, index) =>
        `Row ${index + 1}: "${state.id}", ${state.description}. Its 4 frames, left to right, are a short loop.`,
    )
    .join(" ");

const IMAGE_TOOL_ONLY =
  "Use your image generation tool to make exactly one image. Do not run commands, edit files or use any other tool. Reply only with DONE.";

/** One image of `states.length` rows of 4 frames, for a pet made from the attached photo. */
export const photoPetRowsPrompt = (input: {
  readonly species: BotPetSpecies;
  readonly states: ReadonlyArray<{ readonly id: string; readonly description: string }>;
  readonly hasStyleReference: boolean;
}) =>
  [
    IMAGE_TOOL_ONLY,
    `Draw an animation sprite sheet of the exact animal in the first attached photo: a grid of 4 columns and ${input.states.length} rows.`,
    "Keep the same markings, colours, patterns, eye colour and coat as the photo in every frame, so the owner recognises their own pet.",
    input.hasStyleReference
      ? "The second attached image shows this pet already drawn in the house style; match it exactly in look, scale and lighting."
      : "",
    PET_SPECIES_HINTS[input.species],
    statesLine(input.states),
    PET_HOUSE_STYLE,
  ]
    .filter(Boolean)
    .join("\n\n");

/** One image of a 2 x 2 grid: 4 frames of a new motion for the pet in the attached sheet. */
export const learnMotionPrompt = (input: {
  readonly species: BotPetSpecies;
  readonly motion: string;
  readonly hasPhoto: boolean;
}) =>
  [
    IMAGE_TOOL_ONLY,
    "The first attached image is a sprite sheet of a pet in its house style. Draw that same pet doing a new motion: a grid of 2 columns and 2 rows, 4 frames read left to right, top to bottom, forming a short loop.",
    `The new motion: ${input.motion}.`,
    "Keep the pet identical to the sheet in look, markings, colours, scale and lighting.",
    input.hasPhoto
      ? "The second attached image is a photo of the real pet; keep its markings and colours."
      : "",
    PET_SPECIES_HINTS[input.species],
    PET_HOUSE_STYLE,
  ]
    .filter(Boolean)
    .join("\n\n");
