import { createBotPetMoments } from "@t3tools/client-runtime/state/botPetMoments";

import { t3Platform } from "../../platform/native.ts";

const MOMENTS_FILE = "bot-pet-moments.json";

/** Which wins and losses each bot's pet played on this phone, so none plays twice. */
export const botPetMoments = createBotPetMoments({
  getItem: () => t3Platform().readCacheFileSync(MOMENTS_FILE) ?? null,
  // A failed write only costs a replay after the next launch.
  setItem: (_key, value) =>
    void t3Platform()
      .writeCacheFile(MOMENTS_FILE, value)
      .catch(() => undefined),
});
