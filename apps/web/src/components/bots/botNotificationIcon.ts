import {
  BOT_PET_BASE_STATES,
  builtInBotPetSheetPath,
  isBuiltInBotPetId,
  locateBotPetState,
} from "@t3tools/contracts/botPets";

const ICON_SIZE = 96;
const icons = new Map<string, Promise<string | null>>();

/**
 * The pet's idle frame as a PNG data URL, for a notification's icon. Built-in pets only: a
 * custom pet's sheet needs a signed URL from its server, so its notifications go without.
 */
export function botNotificationIcon(petId: string): Promise<string | null> {
  if (!isBuiltInBotPetId(petId)) return Promise.resolve(null);
  let icon = icons.get(petId);
  if (icon === undefined) {
    icon = drawIdleFrame(builtInBotPetSheetPath(petId)).catch(() => null);
    icons.set(petId, icon);
  }
  return icon;
}

async function drawIdleFrame(sheetPath: string): Promise<string | null> {
  const sheet = new Image();
  sheet.src = `${import.meta.env.BASE_URL.replace(/\/$/, "")}${sheetPath}`;
  await sheet.decode();
  const cell = sheet.naturalWidth / 8;
  const idle = locateBotPetState({ states: BOT_PET_BASE_STATES }, undefined, "idle");
  const canvas = document.createElement("canvas");
  canvas.width = ICON_SIZE;
  canvas.height = ICON_SIZE;
  const context = canvas.getContext("2d");
  if (context === null || cell === 0) return null;
  context.imageSmoothingQuality = "high";
  context.drawImage(
    sheet,
    (idle?.column ?? 0) * cell,
    (idle?.row ?? 0) * cell,
    cell,
    cell,
    0,
    0,
    ICON_SIZE,
    ICON_SIZE,
  );
  return canvas.toDataURL("image/png");
}
