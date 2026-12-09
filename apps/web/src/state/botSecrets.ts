import { createBotSecretEnvironmentAtoms } from "@t3tools/client-runtime/state/botSecrets";

import { connectionAtomRuntime } from "../connection/runtime";

export const botSecretEnvironment = createBotSecretEnvironmentAtoms(connectionAtomRuntime);
