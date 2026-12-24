const { withMainActivity } = require("expo/config-plugins");

// Android text keeps its selection until it loses the focus, and React Native views take none
// when tapped, so a tap on anything but other text would leave the selection standing.
const TAP_METHODS = `
  // Ends a text selection on a tap elsewhere; added by withAndroidTapEndsSelection.
  private var tapX = 0f
  private var tapY = 0f
  private var isTap = false

  override fun dispatchTouchEvent(event: android.view.MotionEvent): Boolean {
    when (event.actionMasked) {
      android.view.MotionEvent.ACTION_DOWN -> {
        tapX = event.x
        tapY = event.y
        isTap = true
      }
      android.view.MotionEvent.ACTION_POINTER_DOWN -> isTap = false
      android.view.MotionEvent.ACTION_MOVE -> {
        val slop = android.view.ViewConfiguration.get(this).scaledTouchSlop
        if (kotlin.math.hypot(event.x - tapX, event.y - tapY) > slop) isTap = false
      }
      android.view.MotionEvent.ACTION_UP -> if (isTap) endSelectionOutside(event)
    }
    return super.dispatchTouchEvent(event)
  }

  private fun endSelectionOutside(event: android.view.MotionEvent) {
    val selected = currentFocus as? android.widget.TextView ?: return
    if (selected is android.widget.EditText || !selected.hasSelection()) return
    val bounds = android.graphics.Rect()
    if (selected.getGlobalVisibleRect(bounds) && bounds.contains(event.x.toInt(), event.y.toInt())) return
    selected.clearFocus()
  }
`;

const CLASS_DECLARATION = "class MainActivity : ReactActivity() {";

module.exports = function withAndroidTapEndsSelection(config) {
  return withMainActivity(config, (nextConfig) => {
    const { contents, language } = nextConfig.modResults;
    if (language !== "kt") {
      throw new Error("withAndroidTapEndsSelection: MainActivity must be Kotlin.");
    }
    if (contents.includes(TAP_METHODS)) return nextConfig;
    if (contents.includes("fun dispatchTouchEvent(")) {
      throw new Error(
        "withAndroidTapEndsSelection: MainActivity already overrides dispatchTouchEvent; run expo prebuild with --clean.",
      );
    }
    if (!contents.includes(CLASS_DECLARATION)) {
      throw new Error(
        "withAndroidTapEndsSelection: could not find the MainActivity class declaration, the Expo template changed; update the plugin anchor.",
      );
    }
    nextConfig.modResults.contents = contents.replace(
      CLASS_DECLARATION,
      () => CLASS_DECLARATION + TAP_METHODS,
    );
    return nextConfig;
  });
};
