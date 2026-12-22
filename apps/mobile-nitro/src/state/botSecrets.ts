import { createBotSecretEnvironmentAtoms } from "@t3tools/client-runtime/state/botSecrets";

import { connectionAtomRuntime } from "../connection/runtime.ts";

export const botSecretEnvironment = createBotSecretEnvironmentAtoms(connectionAtomRuntime);
