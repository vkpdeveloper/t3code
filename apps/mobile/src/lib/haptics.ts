// Android resolves haptics.android.ts, which maps these onto system haptic feedback.
export {
  ImpactFeedbackStyle,
  impactAsync,
  NotificationFeedbackType,
  notificationAsync,
  selectionAsync,
  // A lighter tick for feedback that repeats quickly, such as a streaming reply.
  selectionAsync as frequentTickAsync,
} from "expo-haptics";
