import { Platform } from "nitro-ui-core";

/** The least height of anything tappable: 48 dp on Android, 44 pt on iOS. Nitro has no hitSlop. */
export const MIN_TOUCH_TARGET = Platform.OS === "android" ? 48 : 44;
