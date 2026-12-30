package com.margelo.nitro.app.t3uikit

import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.RippleDrawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.ImageButton
import android.widget.ImageView
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat
import com.margelo.nitro.core.Callback
import com.margelo.nitro.core.callAndForget
import com.margelo.nitro.renderer.AndroidHost
import com.margelo.nitro.renderer.EndAnchoredList
import com.margelo.nitro.renderer.HybridListView
import com.margelo.nitro.renderer.ListScrollActivity
import com.margelo.nitro.renderer.NativeView
import com.margelo.nitro.renderer.NitroViewGroup
import com.margelo.nitro.renderer.ViewOperations
import com.margelo.nitro.renderer.ViewState
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.roundToInt

// The scroll-to-latest circle is 40 dp inside a 48 dp touch target.
private const val END_BUTTON_DP = 48
private const val END_BUTTON_INSET_DP = 4

// Long enough for a tap's React update to reach the list.
private const val TAP_SETTLE_MS = 700L

class HybridKeyboardInsetView
private constructor(
  private val host: KeyboardInsetHostView,
  override val nativeState: ViewState,
) : HybridKeyboardInsetViewSpec(), NativeView, ViewOperations by nativeState {
  override var anchorsToEnd: Boolean
    get() = host.anchorsToEnd
    set(value) {
      host.anchorsToEnd = value
    }

  override var endButtonLabel: String
    get() = host.endButtonLabel
    set(value) {
      host.endButtonLabel = value
    }

  override var contentRise: Double
    get() = host.contentRise.toDouble()
    set(value) {
      host.contentRise = value.toFloat()
    }

  override fun setEndBadge(text: String, background: String, foreground: String) {
    host.setEndBadge(
      text,
      HybridComposerEditorView.parseColor(background),
      HybridComposerEditorView.parseColor(foreground),
    )
  }

  override fun setOnEndButtonShown(listener: Callback<(shown: Boolean) -> Unit>?) {
    host.onEndButtonShown = listener?.let { callback -> { shown: Boolean -> callback.callAndForget(shown) } }
  }

  override fun scrollToEnd() {
    host.scrollToEnd()
  }

  override fun restsAtEnd(): Boolean = host.restsAtEnd()

  init {
    nativeState.bind(this)
  }

  companion object : HybridKeyboardInsetViewSpec.Companion {
    override fun constructor(): HybridKeyboardInsetView {
      val host = KeyboardInsetHostView(AndroidHost.context)
      return HybridKeyboardInsetView(host, ViewState(host))
    }
  }
}

/** The count on the scroll-to-latest button's top corner. */
private class EndBadgeDrawable(
  private val text: String,
  private val density: Float,
  background: Int,
  foreground: Int,
) : Drawable() {
  private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = background }
  private val label = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    color = foreground
    textSize = 10.5f * density
    textAlign = Paint.Align.CENTER
    typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
  }

  override fun draw(canvas: Canvas) {
    val height = 16f * density
    val width = max(height, label.measureText(text) + 8f * density)
    val right = bounds.right.toFloat()
    val top = bounds.top.toFloat()
    canvas.drawRoundRect(right - width, top, right, top + height, height / 2, height / 2, fill)
    val baseline = top + height / 2 - (label.ascent() + label.descent()) / 2
    canvas.drawText(text, right - width / 2, baseline, label)
  }

  override fun setAlpha(alpha: Int) {
    fill.alpha = alpha
    label.alpha = alpha
  }

  override fun setColorFilter(colorFilter: ColorFilter?) {
    fill.colorFilter = colorFilter
  }

  @Deprecated("Deprecated in Java")
  override fun getOpacity(): Int = PixelFormat.TRANSLUCENT
}

/** The row under a tap and the row below it. */
private class TappedRow(private val row: View, private val below: View) {
  private val rows = row.parent
  private val distance = below.top - row.top

  val hasOpened: Boolean
    get() = row.parent !== rows || below.parent !== rows || below.top - row.top > distance
}

internal class KeyboardInsetHostView(context: Context) : NitroViewGroup(context) {
  private val density = context.resources.displayMetrics.density
  private val scrollToEndSizePx = (END_BUTTON_DP * density).roundToInt()
  private val scrollToEndThresholdPx = (320 * density).roundToInt()
  private val scrollToEndMarginPx = (12 * density).roundToInt()
  // The list counts itself at its end within the same distance.
  private val endSlopPx = (24 * density).roundToInt()
  private val releaseDragPx = 16 * density
  private val scrollToEndButton = makeScrollToEndButton(context)
  private var scrollToEndShown = false
  var onEndButtonShown: ((Boolean) -> Unit)? = null
    set(value) {
      field = value
      if (scrollToEndShown) value?.invoke(true)
    }

  private var imeWindowPx = 0
  private var navWindowPx = 0
  // How far the bottom bar currently lifts for the keyboard.
  private var imeBottomPx = 0
  private var listShell: HybridListView.ListViewShell? = null
  private var boundList: EndAnchoredList? = null
  // The list's RecyclerView, which this module does not compile against.
  private var rows: ViewGroup? = null
  private var distanceFromEndPx = 0
  private var isPaddingList = false
  private val holdEndAfterLayout =
    View.OnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> holdEnd() }
  private val touchSlopPx = ViewConfiguration.get(context).scaledTouchSlop
  private var downX = 0f
  private var downY = 0f
  private var mayRelease = false
  private var tappedRow: TappedRow? = null
  private val settleTapLater = Runnable { settleTap() }

  var anchorsToEnd: Boolean = false
    set(value) {
      if (field == value) return
      field = value
      boundList?.anchorsToEnd = value
      if (!value) setScrollToEndVisible(false)
      applyInsetsToChildren()
    }

  var endButtonLabel: String
    get() = scrollToEndButton.contentDescription?.toString().orEmpty()
    set(value) {
      scrollToEndButton.contentDescription = value
    }

  var contentRise: Float = 0f
    set(value) {
      if (field == value) return
      field = value
      applyInsetsToChildren()
    }

  init {
    addView(scrollToEndButton)
    scrollToEndButton.setOnClickListener { scrollToEnd() }

    ViewCompat.setOnApplyWindowInsetsListener(this) { _, insets ->
      updateIme(insets)
      insets
    }

    ViewCompat.setWindowInsetsAnimationCallback(
      this,
      object : WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
        override fun onProgress(
          insets: WindowInsetsCompat,
          runningAnimations: MutableList<WindowInsetsAnimationCompat>,
        ): WindowInsetsCompat {
          updateIme(insets)
          return insets
        }
      },
    )
  }

  private fun makeScrollToEndButton(context: Context): ImageButton {
    val isDark =
      (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
        Configuration.UI_MODE_NIGHT_YES
    val circle = GradientDrawable().apply {
      shape = GradientDrawable.OVAL
      setColor(if (isDark) 0xFF1F1F23.toInt() else 0xFFFFFFFF.toInt())
      setStroke((1 * density).roundToInt().coerceAtLeast(1), if (isDark) 0xFF3F3F46.toInt() else 0xFFE4E4E7.toInt())
    }
    val press = ColorStateList.valueOf(if (isDark) 0x33FFFFFF else 0x1F000000)
    return ImageButton(context).apply {
      background = insetInButton(RippleDrawable(press, circle, null))
      scaleType = ImageView.ScaleType.CENTER_INSIDE
      elevation = 6f * density
      alpha = 0f
      visibility = View.GONE
      val iconRes = context.resources.getIdentifier("ic_t3_arrow_down", "drawable", context.packageName)
      if (iconRes != 0) {
        val drawable = context.resources.getDrawable(iconRes, context.theme)?.mutate()
        drawable?.setTint(if (isDark) 0xFFFAFAFA.toInt() else 0xFF18181B.toInt())
        setImageDrawable(drawable)
      }
    }
  }

  private fun insetInButton(drawable: Drawable) =
    InsetDrawable(drawable, (END_BUTTON_INSET_DP * density).roundToInt())

  fun scrollToEnd() {
    // A smooth scroll binds every row on its way, so from far up a long chat it crawls for seconds.
    val animated = distanceFromEndPx < 4 * height
    if (!animated) boundList?.anchorsToEnd = anchorsToEnd
    boundList?.scrollToEnd(animated)
  }

  /** A row the list is anchored to can hold it far from its end, on its way there it still scrolls. */
  fun restsAtEnd(): Boolean {
    val list = boundList ?: return true
    return list.isPinnedToEnd &&
      (distanceFromEndPx <= endSlopPx || ListScrollActivity.isScrolling) &&
      rows?.canScrollVertically(-1) == true
  }

  // Watched here rather than intercepted, so rows, the list and a sheet still get every touch.
  override fun dispatchTouchEvent(event: MotionEvent): Boolean {
    when (event.actionMasked) {
      MotionEvent.ACTION_DOWN -> {
        settleTap()
        downX = event.x
        downY = event.y
        mayRelease = imeWindowPx > navWindowPx && isPage && !scrollsText(downX, downY)
      }
      MotionEvent.ACTION_MOVE -> {
        val dragged = abs(event.y - downY)
        if (mayRelease && dragged > releaseDragPx && dragged > abs(event.x - downX)) {
          mayRelease = false
          releaseKeyboard()
        }
      }
      MotionEvent.ACTION_UP -> {
        if (hypot(event.x - downX, event.y - downY) <= touchSlopPx) {
          holdTappedRow(event.y)
          if (mayRelease && isEmptyAt(downX, downY)) releaseKeyboard()
        }
        mayRelease = false
      }
      MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> mayRelease = false
    }
    return super.dispatchTouchEvent(event)
  }

  /**
   * A tap can open a row, which should grow below the finger. A list resting at its end would follow
   * the end instead and pull the row away, so it stops following before the tap reaches JS.
   */
  private fun holdTappedRow(y: Float) {
    val list = boundList ?: return
    val rows = rows ?: return
    val barTop = findBottomBar()?.let { it.top + it.translationY } ?: height.toFloat()
    if (!list.isPinnedToEnd || ListScrollActivity.isScrolling || y >= barTop) return
    val bounds = Rect(0, 0, rows.width, rows.height)
    offsetDescendantRectToMyCoords(rows, bounds)
    val touched = y - bounds.top
    val children = (0 until rows.childCount).map(rows::getChildAt)
    val row = children.find { touched >= it.top && touched < it.bottom } ?: return
    // Without a row below there is no telling an opened row from a reply that is being written.
    val below = children.filter { it.top > touched }.minByOrNull { it.top } ?: return
    tappedRow = TappedRow(row, below)
    list.anchorsToEnd = false
    postDelayed(settleTapLater, TAP_SETTLE_MS)
  }

  /** Follows the end again, unless the tap opened its row past it. `followEndWhenReached` then does. */
  private fun settleTap() {
    val tapped = tappedRow ?: return
    tappedRow = null
    removeCallbacks(settleTapLater)
    if (!tapped.hasOpened || distanceFromEndPx <= endSlopPx) boundList?.anchorsToEnd = anchorsToEnd
  }

  private fun followEndWhenReached() {
    val list = boundList ?: return
    if (tappedRow == null && distanceFromEndPx <= endSlopPx) list.anchorsToEnd = anchorsToEnd
  }

  // Drawn over the button itself, so it fades and moves with it.
  fun setEndBadge(text: String, background: Int?, foreground: Int?) {
    scrollToEndButton.foreground =
      if (text.isEmpty()) {
        null
      } else {
        insetInButton(EndBadgeDrawable(text, density, background ?: Color.BLUE, foreground ?: Color.WHITE))
      }
  }

  private fun setScrollToEndVisible(show: Boolean) {
    if (scrollToEndShown == show) return
    scrollToEndShown = show
    onEndButtonShown?.invoke(show)
    scrollToEndButton.animate().cancel()
    if (show) {
      scrollToEndButton.visibility = View.VISIBLE
      scrollToEndButton.animate().alpha(1f).setDuration(150).start()
    } else {
      scrollToEndButton.animate().alpha(0f).setDuration(120).withEndAction {
        if (!scrollToEndShown) scrollToEndButton.visibility = View.GONE
      }.start()
    }
  }

  private fun updateIme(insets: WindowInsetsCompat) {
    val ime = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
    val nav = insets.getInsets(WindowInsetsCompat.Type.navigationBars()).bottom
    if (imeWindowPx == ime && navWindowPx == nav) return
    imeWindowPx = ime
    navWindowPx = nav
    applyInsetsToChildren()
    // The keyboard moves the bar in this same frame; waiting for the next layout would trail it.
    holdEnd()
  }

  /** The composer, or a screen's other bottom bar: the last child, which rides the keyboard. */
  private fun findBottomBar(): View? {
    for (i in childCount - 1 downTo 0) {
      val child = getChildAt(i)
      if (child === scrollToEndButton) continue
      val isBar =
        child !is HybridListView.ListViewShell && child.visibility != View.GONE && child.height > 0 &&
          child.height < height - (48 * density).roundToInt() &&
          // A child floating nearer the top covers none of the list's end.
          height - child.bottom < child.top
      return if (isBar) child else null
    }
    return null
  }

  // The bar lifts just far enough to rest 8 dp above the keyboard. Resting at the navigation inset
  // plus 8 dp that is the keyboard's overlap past the navigation bar; a composer resting lower,
  // beside an expanded split's sidebar tab bar, travels further.
  private fun keyboardLiftPx(bar: View?): Int {
    if (imeWindowPx <= navWindowPx) return 0
    if (bar == null) return imeWindowPx - navWindowPx
    val location = IntArray(2)
    getLocationInWindow(location)
    val belowView = (rootView.height - location[1] - height).coerceAtLeast(0)
    val restingGap = height - bar.bottom
    return (imeWindowPx - belowView - restingGap + (8 * density).roundToInt()).coerceAtLeast(0)
  }

  private fun findListShell(root: ViewGroup): HybridListView.ListViewShell? {
    for (i in 0 until root.childCount) {
      val child = root.getChildAt(i)
      if (child === scrollToEndButton) continue
      if (child is HybridListView.ListViewShell) return child
      if (child is ViewGroup) {
        val found = findListShell(child)
        if (found != null) return found
      }
    }
    return null
  }

  private fun syncBoundList() {
    val shell = findListShell(this)
    val found = shell?.endAnchoredList
    if (found === boundList) return
    boundList?.setOnScrollDistanceFromEndChanged(null)
    rows?.removeOnLayoutChangeListener(holdEndAfterLayout)
    listShell = shell
    boundList = found
    rows = shell?.getChildAt(0) as? ViewGroup
    distanceFromEndPx = 0
    tappedRow = null
    if (found == null) return
    found.anchorsToEnd = anchorsToEnd
    found.setOnScrollDistanceFromEndChanged { distPx ->
      // A list resting at its end is brought back there right after its padding changes.
      if (!isPaddingList || !found.isPinnedToEnd) {
        distanceFromEndPx = distPx
        setScrollToEndVisible(anchorsToEnd && distPx > scrollToEndThresholdPx)
        followEndWhenReached()
      }
    }
    rows?.addOnLayoutChangeListener(holdEndAfterLayout)
  }

  /** A page that only scrolls, unlike a chat or a screen whose composer rides on the keyboard. */
  private val isPage: Boolean
    get() = !anchorsToEnd && findBottomBar() == null

  fun releaseKeyboard() {
    val focus = rootView.findFocus()?.takeIf { it.onCheckIsTextEditor() } ?: return
    focus.clearFocus()
    ContextCompat.getSystemService(context, InputMethodManager::class.java)
      ?.hideSoftInputFromWindow(windowToken, 0)
  }

  private fun scrollsText(x: Float, y: Float): Boolean =
    viewsAt(x, y).any { it is EditText && (it.canScrollVertically(1) || it.canScrollVertically(-1)) }

  private fun isEmptyAt(x: Float, y: Float): Boolean =
    viewsAt(x, y).none { it.isClickable || it is EditText }

  /** The views under a point, outermost first. */
  private fun viewsAt(x: Float, y: Float): List<View> {
    val found = ArrayList<View>()
    var group: ViewGroup? = this
    var localX = x
    var localY = y
    while (group != null) {
      val parent = group
      group = null
      for (index in parent.childCount - 1 downTo 0) {
        val child = parent.getChildAt(index)
        val childX = localX + parent.scrollX - child.x
        val childY = localY + parent.scrollY - child.y
        if (child.visibility != View.VISIBLE || childX < 0 || childY < 0 || childX >= child.width || childY >= child.height) {
          continue
        }
        found += child
        localX = childX
        localY = childY
        group = child as? ViewGroup
        break
      }
    }
    return found
  }

  /**
   * Keeps a chat resting at its end there when its last row grows, such as a streamed reply. The list
   * itself follows only new rows. A row it is anchored to still wins, since it aligns that afterwards.
   * Moving back down can bind rows above, which calls into JS, so `bindsRows` must be false during a
   * layout that a React update may be running.
   */
  private fun holdEnd(bindsRows: Boolean = true) {
    val list = boundList ?: return
    val rows = rows ?: return
    if (!list.isPinnedToEnd || distanceFromEndPx > endSlopPx || ListScrollActivity.isScrolling) return
    var end = Int.MIN_VALUE
    for (i in 0 until rows.childCount) end = max(end, rows.getChildAt(i).bottom)
    if (end == Int.MIN_VALUE) return
    val past = end - (rows.height - rows.paddingBottom)
    if (past > 0 || past < 0 && bindsRows) rows.scrollBy(0, past)
  }

  /** How much of the list the bar and the keyboard cover, up to the bar's top edge. */
  private fun coveredListPx(coveredPx: Int): Int {
    val shell = listShell ?: return 0
    if (shell.height == 0) return coveredPx
    val bounds = Rect(0, 0, shell.width, shell.height)
    offsetDescendantRectToMyCoords(shell, bounds)
    return coveredPx - (height - bounds.bottom)
  }

  private fun applyInsetsToChildren() {
    syncBoundList()
    val bar = findBottomBar()
    imeBottomPx = keyboardLiftPx(bar)
    bar?.translationY = -imeBottomPx.toFloat()
    val coveredPx = if (bar == null) imeBottomPx else height - bar.top + imeBottomPx

    // Content placed part-way down keeps that place in the space the composer and keyboard leave.
    val rise = -coveredPx * contentRise
    for (i in 0 until childCount) {
      val child = getChildAt(i)
      if (child === bar || child === scrollToEndButton || child is HybridListView.ListViewShell) continue
      child.translationY = rise
    }

    isPaddingList = true
    boundList?.setExtraBottomPaddingPx(coveredListPx(coveredPx))
    isPaddingList = false

    positionScrollToEndButton(coveredPx)
  }

  private fun positionScrollToEndButton(coveredPx: Int) {
    if (width <= 0 || height <= 0) return
    val left = width - scrollToEndSizePx - scrollToEndMarginPx
    val bottomClearance = coveredPx + (8 * density).roundToInt()
    val top = (height - bottomClearance - scrollToEndSizePx).coerceAtLeast(0)
    scrollToEndButton.measure(
      MeasureSpec.makeMeasureSpec(scrollToEndSizePx, MeasureSpec.EXACTLY),
      MeasureSpec.makeMeasureSpec(scrollToEndSizePx, MeasureSpec.EXACTLY),
    )
    scrollToEndButton.layout(left, top, left + scrollToEndSizePx, top + scrollToEndSizePx)
    if (indexOfChild(scrollToEndButton) != childCount - 1) {
      scrollToEndButton.bringToFront()
    }
  }

  override fun onAttachedToWindow() {
    super.onAttachedToWindow()
    ViewCompat.requestApplyInsets(this)
    post { applyInsetsToChildren() }
  }

  override fun onViewAdded(child: View?) {
    super.onViewAdded(child)
    if (child !== scrollToEndButton) {
      post { applyInsetsToChildren() }
    }
  }

  override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
    val state = tag as? ViewState
    val desiredWidth = state?.layoutFrame?.width ?: 0.0
    val desiredHeight = state?.layoutFrame?.height ?: 0.0
    val w =
      if (MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.UNSPECIFIED)
        (desiredWidth * density).roundToInt()
      else MeasureSpec.getSize(widthMeasureSpec)
    val h =
      if (MeasureSpec.getMode(heightMeasureSpec) == MeasureSpec.UNSPECIFIED)
        (desiredHeight * density).roundToInt()
      else MeasureSpec.getSize(heightMeasureSpec)
    setMeasuredDimension(w, h)
    for (index in 0 until childCount) {
      val child = getChildAt(index)
      if (child === scrollToEndButton) {
        child.measure(
          MeasureSpec.makeMeasureSpec(scrollToEndSizePx, MeasureSpec.EXACTLY),
          MeasureSpec.makeMeasureSpec(scrollToEndSizePx, MeasureSpec.EXACTLY),
        )
        continue
      }
      val childState = child.tag as? ViewState ?: continue
      val pixelWidth = (childState.layoutFrame.width * childState.density).roundToInt().coerceAtLeast(0)
      val pixelHeight = (childState.layoutFrame.height * childState.density).roundToInt().coerceAtLeast(0)
      child.measure(
        MeasureSpec.makeMeasureSpec(pixelWidth, MeasureSpec.EXACTLY),
        MeasureSpec.makeMeasureSpec(pixelHeight, MeasureSpec.EXACTLY),
      )
    }
  }

  override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
    for (index in 0 until childCount) {
      val child = getChildAt(index)
      if (child === scrollToEndButton) continue
      val childState = child.tag as? ViewState ?: continue
      val x = (childState.layoutFrame.x * childState.density).roundToInt()
      val y = (childState.layoutFrame.y * childState.density).roundToInt()
      child.layout(x, y, x + child.measuredWidth, y + child.measuredHeight)
    }
    applyInsetsToChildren()
    holdEnd(bindsRows = false)
  }

  companion object {
    /** The page a view is on, or null on a screen with a composer. */
    fun pageAround(view: View): KeyboardInsetHostView? =
      generateSequence(view.parent) { it.parent }
        .filterIsInstance<KeyboardInsetHostView>()
        .firstOrNull()
        ?.takeIf { it.isPage }
  }
}
