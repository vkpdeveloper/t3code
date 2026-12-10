import { createBotPetEnvironmentAtoms } from "@t3tools/client-runtime/state/botPets";

import { connectionAtomRuntime } from "../connection/runtime";

export const botPetEnvironment = createBotPetEnvironmentAtoms(connectionAtomRuntime);
