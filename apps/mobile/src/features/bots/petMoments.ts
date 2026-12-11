import { createBotPetMoments } from "@t3tools/client-runtime/state/botPetMoments";
import { Storage } from "expo-sqlite/kv-store";

/** Which wins and losses each bot's pet played on this phone, so none plays twice. */
export const botPetMoments = createBotPetMoments({
  getItem: (key) => Storage.getItemSync(key),
  setItem: (key, value) => Storage.setItemSync(key, value),
});
