import {
  AndroidHaptics,
  ImpactFeedbackStyle,
  NotificationFeedbackType,
  performAndroidHapticsAsync,
} from "expo-haptics";
import { Platform } from "react-native";

export { ImpactFeedbackStyle, NotificationFeedbackType };

// expo-haptics' impact, selection and notification play fixed vibrator waveforms that ignore the
// system touch feedback setting; view haptic constants feel like native controls. The library
// rejects constants newer than the device, so older versions use AndroidX's compat fallbacks.
const apiLevel = Number(Platform.Version);
const hasConfirmReject = apiLevel >= 30;
const hasSegmentTicks = apiLevel >= 34;

const selection = hasSegmentTicks ? AndroidHaptics.Segment_Tick : AndroidHaptics.Context_Click;
const frequentTick = hasSegmentTicks
  ? AndroidHaptics.Segment_Frequent_Tick
  : AndroidHaptics.Clock_Tick;
const reject = hasConfirmReject ? AndroidHaptics.Reject : AndroidHaptics.Long_Press;

const impact = {
  [ImpactFeedbackStyle.Light]: AndroidHaptics.Context_Click,
  [ImpactFeedbackStyle.Soft]: AndroidHaptics.Context_Click,
  [ImpactFeedbackStyle.Medium]: AndroidHaptics.Long_Press,
  [ImpactFeedbackStyle.Heavy]: AndroidHaptics.Long_Press,
  [ImpactFeedbackStyle.Rigid]: AndroidHaptics.Long_Press,
} satisfies Record<ImpactFeedbackStyle, AndroidHaptics>;

const notification = {
  [NotificationFeedbackType.Success]: hasConfirmReject
    ? AndroidHaptics.Confirm
    : AndroidHaptics.Virtual_Key,
  [NotificationFeedbackType.Warning]: reject,
  [NotificationFeedbackType.Error]: reject,
} satisfies Record<NotificationFeedbackType, AndroidHaptics>;

export function selectionAsync() {
  return performAndroidHapticsAsync(selection);
}

export function frequentTickAsync() {
  return performAndroidHapticsAsync(frequentTick);
}

export function impactAsync(style = ImpactFeedbackStyle.Medium) {
  return performAndroidHapticsAsync(impact[style]);
}

export function notificationAsync(type = NotificationFeedbackType.Success) {
  return performAndroidHapticsAsync(notification[type]);
}
