import { BUILT_IN_BOT_PET_IDS, type CustomBotPet } from "@t3tools/contracts/botPets";

/** The first message of a "Create with chat" thread; its agent interviews the user, then makes the bot. */
export const botMakerPrompt = (input: {
  readonly customPets: ReadonlyArray<Pick<CustomBotPet, "id" | "label">>;
  readonly takenNames: ReadonlyArray<string>;
}) => {
  const { customPets, takenNames } = input;
  return [
    "Help me make a bot in T3 Code: a long-lived agent with one job, its own thread, memory and optional routines.",
    "",
    "Ask me these one at a time, briefly, and wait for each answer:",
    "1. What is the bot's one job?",
    "2. How should it talk? Plain, warm, playful, formal, Gen Z, or my own description.",
    "3. What must it never do?",
    "4. Should it act on its own, on a schedule or on a webhook, and how often? None is fine.",
    `5. Which pet: ${BUILT_IN_BOT_PET_IDS.join(", ")}${
      customPets.length === 0
        ? ""
        : `, or one of my own pets: ${customPets.map((pet) => `${pet.label} (\`${pet.id}\`)`).join(", ")}`
    }?`,
    "6. Which model? Offer this thread's model.",
    "",
    `Suggest a short name from my answers that no other bot here uses${
      takenNames.length === 0 ? "" : ` (taken: ${takenNames.join(", ")})`
    }.`,
    "Then call `create_bot` with the name, the pet, `instructions` (its job), `voice` (how it talks), `antiJobs`, the model only if I picked another, and a routine for each schedule or webhook, whose prompt says what the bot does on that run.",
    "When it is made, tell me to find it in the Bots section of the sidebar, and give me any webhook URL.",
  ].join("\n");
};
