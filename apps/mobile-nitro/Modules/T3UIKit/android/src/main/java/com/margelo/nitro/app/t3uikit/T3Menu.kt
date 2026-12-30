package com.margelo.nitro.app.t3uikit

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Point
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.LayerDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.view.animation.PathInterpolator
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.PopupWindow
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.graphics.Insets
import androidx.core.view.ScrollingView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.findViewTreeLifecycleOwner
import com.margelo.nitro.navigation.AndroidNavigationChrome
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.min
import kotlin.math.roundToInt

/** One row of a [T3Menu]. A row with [children] opens them as a submenu in place. */
internal data class T3MenuItem(
  val id: String,
  val title: String,
  val subtitle: String? = null,
  /** An SF Symbol name; rows whose symbol has an Android drawable show it before the title. */
  val systemImage: String? = null,
  val destructive: Boolean = false,
  val disabled: Boolean = false,
  val checked: Boolean = false,
  /** Toggles its check in place and leaves the menu open. */
  val keepsOpen: Boolean = false,
  /** Draws [children] side by side in this row, by icon or by an emoji title. */
  val palette: Boolean = false,
  val children: List<T3MenuSection> = emptyList(),
)

/** Rows drawn together, with an optional heading and a divider from the section above. */
internal data class T3MenuSection(val title: String? = null, val items: List<T3MenuItem>)

/**
 * The app's popup menu, themed from the chrome config like the rest of the native chrome: a
 * rounded card in the theme's grouped-card color, the checked row as an accent pill, the app
 * font, and submenus that slide in over their parent with a row back.
 */
internal class T3Menu private constructor(
  private val anchor: View,
  private val title: String?,
  private val gravity: Int,
  private val press: Point?,
  private val onSelect: (String) -> Unit,
  private val onDismiss: (() -> Unit)?,
) {
  private val context: Context = anchor.context
  private val style = T3MenuStyle.resolve(context)
  private val density = context.resources.displayMetrics.density
  private fun dp(value: Float) = (value * density).roundToInt()

  private val card = FrameLayout(context)
  private var scrim: View? = null
  private val root = object : FrameLayout(context) {
    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
      if (event.actionMasked == MotionEvent.ACTION_DOWN) dismiss()
      return true
    }

    // In split screen the system keeps a popup off the bars, so it can start lower than the app's window.
    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
      super.onLayout(changed, left, top, right, bottom)
      val own = IntArray(2).also(this::getLocationOnScreen)
      val window = IntArray(2).also(anchor.rootView::getLocationOnScreen)
      scrollTo(own[0] - window[0], own[1] - window[1])
    }

    // The card is placed once, for the window it opened in.
    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
      if (oldw != 0) post { popup.dismiss() }
    }
  }
  private val popup: PopupWindow =
    PopupWindow(root, ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT, true)
  private val levels = ArrayList<View>()
  private var cardWidth = 0
  /** Where the card may be, in the window. */
  private val area = Rect()
  /** The card's edge nearest what it opened from: its bottom when it grows up from there, else its top. */
  private var rest = 0
  private var above = false
  private var dismissing = false
  private var heightAnimator: ValueAnimator? = null

  // The menu is a window of its own, so nothing else closes it when its page is covered or left.
  private val pageObserver = LifecycleEventObserver { _, event ->
    if (event == Lifecycle.Event.ON_PAUSE || event == Lifecycle.Event.ON_STOP) popup.dismiss()
  }

  private fun show(sections: List<T3MenuSection>) {
    // Otherwise the keyboard returns to a page's field as the menu closes. A composer keeps it.
    anchor.rootView.findFocus()?.let(KeyboardInsetHostView::pageAround)?.releaseKeyboard()
    val window = anchor.rootView
    val rootInsets = ViewCompat.getRootWindowInsets(anchor)
    val bars = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
    val insets = rootInsets?.getInsets(bars or WindowInsetsCompat.Type.ime()) ?: Insets.NONE
    val edge = dp(8f)
    area.set(
      insets.left + edge,
      insets.top + edge,
      window.width - insets.right - edge,
      window.height - insets.bottom - edge,
    )
    val maxWidth = min(dp(300f), area.width())

    val first = buildLevel(sections, header = title, submenu = false)
    // Every level is measured up front, so the card is as wide as the widest one needs.
    val all = ArrayList<View>()
    fun collect(level: View, entries: List<T3MenuSection>) {
      all += level
      for (item in entries.flatMap { it.items }) {
        if (item.children.isNotEmpty() && !item.palette) collect(buildLevel(item.children, item.title, submenu = true), item.children)
      }
    }
    collect(first, sections)
    val unspecified = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED)
    cardWidth = all.maxOf { it.measure(unspecified, unspecified); it.measuredWidth }
      .coerceIn(min(dp(180f), maxWidth), maxWidth)
    val firstHeight = measuredHeight(first)

    val source = boundsInWindow(anchor)
    val gap = dp(4f)
    val clear = dp(FINGER_CLEARANCE_DP)
    val near = dp(NEAR_FINGER_DP)
    // Beside what it opened from, but a tall message's far end is no place for a menu: over the
    // message then, clear of the finger.
    val under = if (press != null && source.bottom - press.y > near) press.y + clear else source.bottom + gap
    val over = if (press != null && press.y - source.top > near) press.y - clear else source.top - gap
    val spaceBelow = area.bottom - under
    val spaceAbove = over - area.top
    above = firstHeight > spaceBelow && spaceAbove > spaceBelow
    // Fits on neither side: it covers its row and uses the whole window, also where a keyboard is.
    val coversRow = press == null && firstHeight > maxOf(spaceAbove, spaceBelow)
    if (coversRow) {
      above = false
      area.bottom = window.height - (rootInsets?.getInsets(bars)?.bottom ?: 0) - edge
    }
    rest = if (above) over else under
    var x: Int
    if (press == null) {
      x = if (gravity == Gravity.START) source.left else source.right - cardWidth
      if (above) area.bottom = over else if (!coversRow) area.top = under
    } else {
      x = if (source.left - area.left <= area.right - source.right) source.left else source.right - cardWidth
      // A row can be much wider than its menu.
      x = x.coerceIn(press.x - cardWidth + clear, press.x - clear)
      // Too low a window for the card over or under the finger, as in landscape: next to it.
      if (firstHeight > maxOf(spaceAbove, spaceBelow)) {
        if (press.x + clear + cardWidth <= area.right) x = press.x + clear
        else if (press.x - clear - cardWidth >= area.left) x = press.x - clear - cardWidth
      }
    }
    x = x.coerceIn(area.left, area.right - cardWidth)
    val height = min(firstHeight, area.height())
    val top = topFor(height)

    card.background = GradientDrawable().apply {
      cornerRadius = dp(20f).toFloat()
      setColor(style.background)
    }
    // The hairline sits over the levels, which paint the card color edge to edge.
    if (style.dark) {
      card.foreground = GradientDrawable().apply {
        cornerRadius = dp(20f).toFloat()
        setStroke(dp(1f).coerceAtLeast(1), style.border)
      }
    }
    card.isClickable = true
    card.outlineProvider = ViewOutlineProvider.BACKGROUND
    card.clipToOutline = true
    card.elevation = dp(8f).toFloat()
    if (press != null) {
      val dim = if (style.dark) 0x80 else 0x3D
      // A card over the message has its color, so the message steps back a little too.
      val covers = Rect.intersects(source, Rect(x, top, x + cardWidth, top + height))
      scrim = MenuScrim(context, dim, shapeOnScreen(source, press), if (covers) dim / 2 else 0).also { root.addView(it) }
    }
    root.addView(
      card,
      FrameLayout.LayoutParams(cardWidth, height, Gravity.TOP or Gravity.LEFT).apply {
        leftMargin = x
        topMargin = top
      },
    )
    push(first, animate = false)

    popup.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
    popup.isOutsideTouchable = true
    // As in the platform's own menus: an open keyboard stays up, so the anchor stays where it was.
    popup.inputMethodMode = PopupWindow.INPUT_METHOD_NOT_NEEDED
    popup.isClippingEnabled = false
    popup.animationStyle = 0
    val page = anchor.findViewTreeLifecycleOwner()?.lifecycle
    popup.setOnDismissListener {
      page?.removeObserver(pageObserver)
      heightAnimator?.cancel()
      onDismiss?.invoke()
    }
    popup.showAtLocation(anchor, Gravity.NO_GRAVITY, 0, 0)
    page?.addObserver(pageObserver)

    val pivotX = press?.x ?: if (gravity == Gravity.START) x else x + cardWidth
    val pivotY = press?.y ?: rest
    card.pivotX = (pivotX - x).coerceIn(0, cardWidth).toFloat()
    card.pivotY = (pivotY - top).coerceIn(0, height).toFloat()
    card.alpha = 0f
    card.scaleX = 0.88f
    card.scaleY = 0.88f
    card.animate().alpha(1f).scaleX(1f).scaleY(1f).setDuration(200).setInterpolator(EMPHASIZED).start()
    scrim?.let {
      it.alpha = 0f
      it.animate().alpha(1f).setDuration(160).start()
    }
  }

  /** Where a card this tall goes: at [rest], or as far from it as it takes to fit. */
  private fun topFor(height: Int): Int =
    (if (above) rest - height else rest).coerceAtMost(area.bottom - height).coerceAtLeast(area.top)

  private fun boundsInWindow(view: View): Rect {
    val location = IntArray(2).also(view::getLocationInWindow)
    return Rect(location[0], location[1], location[0] + view.width, location[1] + view.height)
  }

  /** The pressed view's outline, without what its list has scrolled away or a bar covers. */
  private fun shapeOnScreen(bounds: Rect, press: Point): Path {
    val shown = Rect(bounds)
    val floating = Path()
    fun cutUnder(view: View) {
      if (view.visibility != View.VISIBLE || view.alpha == 0f) return
      val cover = boundsInWindow(view)
      if (!Rect.intersects(cover, shown)) return
      if (cover.contains(press.x, press.y)) {
        // The touch went through it, so it only holds what may cover the rest.
        if (view is ViewGroup) for (index in 0 until view.childCount) cutUnder(view.getChildAt(index))
      } else if (min(cover.right, shown.right) - maxOf(cover.left, shown.left) > shown.width() / 2) {
        if (cover.top > press.y) shown.bottom = min(shown.bottom, cover.top)
        else if (cover.bottom <= press.y) shown.top = maxOf(shown.top, cover.bottom)
      } else {
        val round = cornerRadius(view.background)
        if (round != null) floating.addRoundRect(RectF(cover), round, round, Path.Direction.CW)
        else if (view is ViewGroup) for (index in 0 until view.childCount) cutUnder(view.getChildAt(index))
      }
    }
    var child = anchor
    var scrolls = false
    while (true) {
      val parent = child.parent as? ViewGroup ?: break
      if (parent is ScrollingView || parent is HorizontalScrollView || parent is ScrollView) {
        scrolls = true
        shown.intersect(boundsInWindow(parent))
      } else if (scrolls) {
        for (index in parent.indexOfChild(child) + 1 until parent.childCount) cutUnder(parent.getChildAt(index))
      }
      child = parent
    }
    val radius = cornerRadius(anchor.background)?.takeIf { it > 0f } ?: dp(12f).toFloat()
    val shape = Path().apply { addRoundRect(RectF(bounds), radius, radius, Path.Direction.CW) }
    shape.op(Path().apply { addRect(RectF(shown), Path.Direction.CW) }, Path.Op.INTERSECT)
    shape.op(floating, Path.Op.DIFFERENCE)
    return shape
  }

  fun dismiss() {
    if (dismissing) return
    dismissing = true
    scrim?.animate()?.alpha(0f)?.setDuration(120)?.start()
    card.animate().cancel()
    card.animate()
      .alpha(0f)
      .scaleX(0.95f)
      .scaleY(0.95f)
      .setDuration(120)
      .setInterpolator(EMPHASIZED_ACCELERATE)
      .withEndAction { runCatching { popup.dismiss() } }
      .start()
  }

  private fun select(item: T3MenuItem) {
    dismiss()
    onSelect(item.id)
  }

  // Levels stack in the card: a submenu slides in from the end over its parent, and back reverses.
  private fun push(level: View, animate: Boolean) {
    val previous = levels.lastOrNull()
    levels += level
    card.addView(level, FrameLayout.LayoutParams(cardWidth, ViewGroup.LayoutParams.MATCH_PARENT))
    if (!animate || previous == null) return
    level.translationX = cardWidth.toFloat()
    level.animate().translationX(0f).setDuration(260).setInterpolator(EMPHASIZED).start()
    previous.animate()
      .translationX(-cardWidth * 0.25f)
      .alpha(0f)
      .setDuration(260)
      .setInterpolator(EMPHASIZED)
      .withEndAction { previous.visibility = View.INVISIBLE }
      .start()
    resizeCard(level)
  }

  private fun pop() {
    if (levels.size < 2) return
    val top = levels.removeAt(levels.lastIndex)
    val previous = levels.last()
    previous.visibility = View.VISIBLE
    previous.animate().translationX(0f).alpha(1f).setDuration(240).setInterpolator(EMPHASIZED).start()
    top.animate()
      .translationX(cardWidth.toFloat())
      .setDuration(240)
      .setInterpolator(EMPHASIZED)
      .withEndAction { card.removeView(top) }
      .start()
    resizeCard(previous)
  }

  private fun measuredHeight(level: View): Int {
    level.measure(
      View.MeasureSpec.makeMeasureSpec(cardWidth, View.MeasureSpec.EXACTLY),
      View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED),
    )
    return level.measuredHeight
  }

  private fun resizeCard(level: View) {
    val target = min(measuredHeight(level), area.height())
    val params = card.layoutParams as FrameLayout.LayoutParams
    heightAnimator?.cancel()
    heightAnimator = ValueAnimator.ofInt(params.height, target).apply {
      duration = 260
      interpolator = EMPHASIZED
      addUpdateListener {
        params.height = it.animatedValue as Int
        params.topMargin = topFor(params.height)
        card.layoutParams = params
      }
      start()
    }
  }

  private fun buildLevel(sections: List<T3MenuSection>, header: String?, submenu: Boolean): View {
    val list = LinearLayout(context).apply {
      orientation = LinearLayout.VERTICAL
      setPadding(dp(6f), dp(6f), dp(6f), dp(6f))
    }
    // Icons only when every row has one: a few Android drawables among unmapped symbols read as noise.
    val rows = sections.flatMap { it.items }.filterNot { it.palette }
    val showIcons = rows.isNotEmpty() && rows.all { menuIcon(it.systemImage) != null }
    if (submenu) {
      list.addView(backRow(header ?: ""))
      list.addView(divider())
    } else if (!header.isNullOrEmpty()) {
      list.addView(heading(header))
    }
    sections.forEachIndexed { index, section ->
      if (section.items.isEmpty()) return@forEachIndexed
      if (index > 0 && list.childCount > 0) list.addView(divider())
      section.title?.takeIf { it.isNotEmpty() }?.let { list.addView(heading(it)) }
      for (item in section.items) {
        if (item.palette) {
          list.addView(palette(item.children.flatMap { it.items }))
          list.addView(divider())
        } else {
          list.addView(row(item, showIcons))
        }
      }
    }
    return ScrollView(context).apply {
      // Opaque, so the level a submenu slides over doesn't show through it.
      setBackgroundColor(style.background)
      isVerticalScrollBarEnabled = false
      overScrollMode = View.OVER_SCROLL_NEVER
      addView(list)
    }
  }

  private fun palette(choices: List<T3MenuItem>): View {
    val row = LinearLayout(context).apply { orientation = LinearLayout.HORIZONTAL }
    for (choice in choices) {
      val icon = menuIcon(choice.systemImage)?.let(::drawable)
      val view =
        if (icon != null) {
          ImageView(context).apply {
            setImageDrawable(icon)
            imageTintList = ColorStateList.valueOf(style.muted)
            setPadding(dp(7f), dp(9f), dp(7f), dp(9f))
          }
        } else {
          text(choice.title, 22f, style.foreground, medium = false).apply {
            gravity = Gravity.CENTER
            // The largest that fits its cell, whatever the text size.
            setTextSize(TypedValue.COMPLEX_UNIT_PX, min(textSize, 28f * density))
          }
        }
      view.background = rowBackground(choice.checked)
      view.isSelected = choice.checked
      view.contentDescription = choice.title
      view.setOnClickListener { if (!dismissing) select(choice) }
      // Seven fit the widest card at a comfortable touch size.
      row.addView(view, LinearLayout.LayoutParams(dp(40f), dp(44f)))
    }
    return row
  }

  private fun row(item: T3MenuItem, showIcon: Boolean): View {
    var checked = item.checked
    val pill = !item.keepsOpen
    val row = LinearLayout(context).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      minimumHeight = dp(48f)
      setPadding(dp(12f), dp(8f), dp(12f), dp(8f))
      isEnabled = !item.disabled
      alpha = if (item.disabled) 0.38f else 1f
      contentDescription = item.title
    }
    val icon = ImageView(context)
    val titleView = text(item.title, 16f, style.foreground, medium = false).apply {
      maxLines = 2
      ellipsize = TextUtils.TruncateAt.END
    }
    val trailing = ImageView(context)
    fun paint() {
      val color = when {
        item.destructive -> style.danger
        checked -> style.accent
        else -> style.foreground
      }
      titleView.setTextColor(color)
      icon.imageTintList = ColorStateList.valueOf(if (item.destructive) style.danger else if (checked) style.accent else style.muted)
      row.background = rowBackground(checked && pill)
      row.isSelected = checked
      when {
        item.children.isNotEmpty() -> {
          trailing.setImageDrawable(drawable("ic_pierre_chevron_flat"))
          trailing.rotation = 0f
          trailing.imageTintList = ColorStateList.valueOf(style.muted)
          trailing.visibility = View.VISIBLE
        }
        checked -> {
          trailing.setImageDrawable(drawable("ic_pierre_check"))
          trailing.rotation = 0f
          trailing.imageTintList = ColorStateList.valueOf(style.accent)
          trailing.visibility = View.VISIBLE
        }
        else -> trailing.visibility = if (item.keepsOpen) View.INVISIBLE else View.GONE
      }
    }
    if (showIcon) {
      icon.setImageDrawable(menuIcon(item.systemImage)?.let(::drawable))
      row.addView(icon, iconParams(20f, start = 0f, end = 12f))
    }
    val labels = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    labels.addView(titleView)
    item.subtitle?.takeIf { it.isNotEmpty() }?.let {
      labels.addView(
        text(it, 13f, style.muted, medium = false).apply {
          maxLines = 2
          ellipsize = TextUtils.TruncateAt.END
          setPadding(0, dp(1f), 0, 0)
        },
      )
    }
    row.addView(labels, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
    row.addView(trailing, iconParams(20f, start = 12f, end = 0f))
    paint()
    if (!item.disabled) {
      row.setOnClickListener {
        when {
          dismissing -> Unit
          item.children.isNotEmpty() -> push(buildLevel(item.children, item.title, submenu = true), animate = true)
          item.keepsOpen -> {
            checked = !checked
            paint()
            onSelect(item.id)
          }
          else -> select(item)
        }
      }
    }
    return row
  }

  private fun backRow(label: String): View {
    val row = LinearLayout(context).apply {
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      minimumHeight = dp(44f)
      setPadding(dp(8f), dp(6f), dp(12f), dp(6f))
      background = rowBackground(false)
      contentDescription = label
      setOnClickListener { if (!dismissing) pop() }
    }
    row.addView(
      ImageView(context).apply {
        setImageDrawable(drawable("ic_pierre_chevron_flat"))
        rotation = 180f
        imageTintList = ColorStateList.valueOf(style.muted)
      },
      iconParams(20f, start = 0f, end = 8f),
    )
    row.addView(
      text(label, 15f, style.foreground, medium = true).apply {
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
      },
      LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
    )
    return row
  }

  // Pierre drawables keep a margin around their 24 grid for badges that overflow it, so the view
  // is that much larger and the margins take it back: the glyph lands where a [glyph]dp box would.
  private fun iconParams(glyph: Float, start: Float, end: Float): LinearLayout.LayoutParams {
    val pad = glyph * ICON_PAD / 24f
    return LinearLayout.LayoutParams(dp(glyph + 2 * pad), dp(glyph + 2 * pad)).apply {
      marginStart = dp(start - pad)
      marginEnd = dp(end - pad)
    }
  }

  private fun heading(label: String): View =
    text(label, 13f, style.muted, medium = true).apply {
      maxLines = 2
      ellipsize = TextUtils.TruncateAt.END
      setPadding(dp(12f), dp(8f), dp(12f), dp(4f))
    }

  private fun divider(): View =
    View(context).apply {
      setBackgroundColor(style.border)
      layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1f).coerceAtLeast(1)).apply {
        setMargins(dp(12f), dp(6f), dp(12f), dp(6f))
      }
    }

  private fun text(value: String, size: Float, color: Int, medium: Boolean): TextView =
    TextView(context).apply {
      text = value
      setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
      setTextColor(color)
      typeface = style.typeface(context, medium)
      includeFontPadding = false
    }

  private fun rowBackground(selected: Boolean): Drawable {
    val radius = dp(14f).toFloat()
    val fill = GradientDrawable().apply {
      cornerRadius = radius
      setColor(if (selected) style.accentBackground else Color.TRANSPARENT)
    }
    val mask = GradientDrawable().apply {
      cornerRadius = radius
      setColor(Color.WHITE)
    }
    return RippleDrawable(ColorStateList.valueOf(style.pressed), fill, mask)
  }

  private fun drawable(name: String): Drawable? {
    val id = context.resources.getIdentifier(name, "drawable", context.packageName)
    if (id == 0) return null
    return context.resources.getDrawable(id, context.theme)?.mutate()
  }

  companion object {
    private val EMPHASIZED = PathInterpolator(0.2f, 0f, 0f, 1f)
    /** scripts/pierre-symbols.ts's PAD: the viewport margin around each Pierre icon's 24 grid. */
    private const val ICON_PAD = 3f
    private val EMPHASIZED_ACCELERATE = PathInterpolator(0.3f, 0f, 0.8f, 0.15f)
    /** Kept free around the finger, which hides what is under it. */
    private const val FINGER_CLEARANCE_DP = 36f
    /** How far from the finger a long press menu may open to sit beside its message. */
    private const val NEAR_FINGER_DP = 120f

    /**
     * Opens [sections] under [anchor], above it, or over it when neither side has the room. A long
     * press gives the [press] point in the window: the menu then opens whole and near it, and dims
     * everything but the anchor.
     */
    fun show(
      anchor: View,
      sections: List<T3MenuSection>,
      title: String? = null,
      gravity: Int = Gravity.START,
      press: Point? = null,
      onDismiss: (() -> Unit)? = null,
      onSelect: (String) -> Unit,
    ): T3Menu? {
      if (sections.all { it.items.isEmpty() } || anchor.windowToken == null) return null
      val menu = T3Menu(anchor, title?.takeIf { it.isNotEmpty() }, gravity, press, onSelect, onDismiss)
      menu.show(sections)
      return menu
    }

    /** Sections from flat rows that name their section, in first-seen order. */
    fun <T> sectioned(
      rows: List<T>,
      section: (T) -> String,
      titled: Boolean,
      item: (T) -> T3MenuItem,
    ): List<T3MenuSection> {
      val order = LinkedHashMap<String, MutableList<T3MenuItem>>()
      for (row in rows) order.getOrPut(section(row)) { ArrayList() } += item(row)
      return order.map { (name, items) ->
        T3MenuSection(if (titled && order.size > 1 && name.isNotEmpty()) name else null, items)
      }
    }

    /** A tree from rows that name their parent by id, as ContextMenuView's items do. */
    fun <T> tree(
      rows: List<T>,
      id: (T) -> String,
      parent: (T) -> String,
      item: (T, List<T3MenuSection>) -> T3MenuItem,
    ): List<T3MenuSection> {
      val byParent = rows.groupBy(parent)
      fun level(parentId: String): List<T3MenuSection> {
        val children = byParent[parentId].orEmpty().filter { id(it) != parentId }
        if (children.isEmpty()) return emptyList()
        return listOf(
          T3MenuSection(
            items = children.map { row ->
              val key = id(row)
              item(row, if (key.isEmpty()) emptyList() else level(key))
            },
          ),
        )
      }
      return level("")
    }

    /** The Pierre drawable for an SF Symbol name; names without one draw no icon. */
    fun menuIcon(systemImage: String?): String? {
      val name = systemImage?.takeIf { it.isNotEmpty() } ?: return null
      return PIERRE_SYMBOLS[name] ?: PIERRE_SYMBOLS[name.removeSuffix(".fill")]
    }
  }
}

/** Dims the window behind a long press menu, the pressed view less than the rest. */
private class MenuScrim(context: Context, dim: Int, private val pressed: Path, pressedDim: Int) : View(context) {
  private val paint = Paint().apply { alpha = dim }
  private val pressedPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { alpha = pressedDim }

  override fun onDraw(canvas: Canvas) {
    canvas.drawPath(pressed, pressedPaint)
    canvas.clipOutPath(pressed)
    canvas.drawRect(0f, 0f, width.toFloat(), height.toFloat(), paint)
  }

  // Fades without a layer the size of the window.
  override fun hasOverlappingRendering() = false
}

// Nitro UI draws a view's rounded corners with a GradientDrawable background, possibly layered.
private fun cornerRadius(drawable: Drawable?): Float? = when (drawable) {
  is GradientDrawable -> drawable.cornerRadius
  is LayerDrawable ->
    (0 until drawable.numberOfLayers).firstNotNullOfOrNull { cornerRadius(drawable.getDrawable(it)) }
  else -> null
}

/** Menu colors and fonts from the theme's chrome config, with the navigation palette as fallback. */
internal object T3MenuStyle {
  class Resolved(
    val dark: Boolean,
    val background: Int,
    val foreground: Int,
    val muted: Int,
    val accent: Int,
    val accentBackground: Int,
    val danger: Int,
    val border: Int,
    val pressed: Int,
    private val font: String?,
    private val fontMedium: String?,
  ) {
    fun typeface(context: Context, medium: Boolean): Typeface {
      val asset = if (medium) fontMedium ?: font else font
      asset?.let { loadFontAsset(context, it) }?.let { return it }
      return if (medium) Typeface.create("sans-serif-medium", Typeface.NORMAL) else Typeface.DEFAULT
    }
  }

  @Volatile private var configured: Resolved? = null

  fun update(json: JSONObject) {
    fun color(key: String): Int? =
      json.optString(key).takeIf { it.isNotEmpty() }?.let(HybridComposerEditorView::parseColor)
    val background = color("menuBg") ?: return
    configured = Resolved(
      dark = json.optBoolean("dark"),
      background = background,
      foreground = color("menuFg") ?: return,
      muted = color("menuMuted") ?: return,
      accent = color("menuAccent") ?: return,
      accentBackground = color("menuAccentBg") ?: return,
      danger = color("menuDanger") ?: return,
      border = color("menuBorder") ?: return,
      pressed = color("menuPressed") ?: return,
      font = json.optString("uiFont").takeIf { it.isNotEmpty() },
      fontMedium = json.optString("uiFontMedium").takeIf { it.isNotEmpty() },
    )
  }

  fun resolve(context: Context): Resolved {
    configured?.let { return it }
    val palette = AndroidNavigationChrome.paletteFor(context)
    val background = liftColor(palette.screenBg, palette.headerFg, if (palette.dark) 0.08f else 0f)
    return Resolved(
      dark = palette.dark,
      background = if (palette.dark) background else Color.WHITE,
      foreground = palette.headerFg,
      muted = palette.headerMuted,
      accent = palette.actionBg,
      accentBackground = (palette.actionBg and 0x00FFFFFF) or (0x29 shl 24),
      danger = if (palette.dark) 0xFFF87171.toInt() else 0xFFDC2626.toInt(),
      border = palette.borderColor,
      pressed = (palette.headerFg and 0x00FFFFFF) or (0x1A shl 24),
      font = null,
      fontMedium = null,
    )
  }
}

/** A filter menu's rows: those sharing a `group` form one section, titled when there are several. */
internal fun filterMenuSections(filters: List<NavigationFilter>): List<T3MenuSection> =
  T3Menu.sectioned(filters, { it.group }, titled = true) { filter ->
    T3MenuItem(
      id = filter.id,
      title = filter.title,
      subtitle = filter.subtitle,
      systemImage = filter.systemImage,
      destructive = filter.destructive == true,
      disabled = filter.disabled == true,
      checked = filter.on,
      keepsOpen = filter.keepsMenuOpen == true,
    )
  }

/** ContextMenuView's rows: an item that others name as `parent` opens them as a submenu. */
internal fun contextMenuSections(entries: List<MenuItem>): List<T3MenuSection> =
  T3Menu.tree(entries, { it.id }, { it.parent }) { entry, children ->
    T3MenuItem(
      id = entry.id,
      title = entry.title,
      subtitle = entry.subtitle,
      systemImage = entry.systemImage,
      destructive = entry.destructive,
      disabled = entry.disabled,
      checked = entry.on,
      keepsOpen = entry.keepsMenuOpen == true,
      palette = entry.palette == true,
      children = children,
    )
  }

/**
 * Material feedback for an invisible menu trigger laid over a view drawn in JS: a ripple while
 * pressed and a held state layer while its menu is open, both clipped to the parent's rounded
 * outline so a pill chip or a card row gets its own shape, or to a circle over a bare icon.
 */
internal class MenuTriggerFeedback(private val view: View) {
  private val palette get() = AndroidNavigationChrome.paletteFor(view.context)
  private val stateLayer = GradientDrawable()
  private val mask = GradientDrawable().apply { setColor(Color.WHITE) }
  private val ripple = RippleDrawable(ColorStateList.valueOf(Color.TRANSPARENT), stateLayer, mask)
  val drawable: Drawable get() = ripple

  var open = false
    set(value) {
      field = value
      paint()
    }

  init {
    // Nitro UI owns a view's outline and clipping, so the drawables carry the shape themselves: the
    // trigger fills its parent, whose rounded corners (a pill chip, a card row) they take on.
    view.addOnLayoutChangeListener { v, _, _, _, _, _, _, _, _ ->
      val radius = parentCornerRadius(v)
      mask.cornerRadius = radius
      stateLayer.cornerRadius = radius
    }
    paint()
  }

  private fun parentCornerRadius(target: View): Float {
    val round = minOf(target.width, target.height) / 2f
    val parent = target.parent as? View ?: return 0f
    val radius = cornerRadius(parent.background) ?: 0f
    // A square trigger over an unfilled view is an icon button, whose press is a circle.
    if (radius == 0f && abs(target.width - target.height) <= 2) return round
    return radius.coerceAtMost(round)
  }

  private fun overlay(alpha: Int): Int = (palette.headerFg and 0x00FFFFFF) or (alpha shl 24)

  private fun paint() {
    ripple.setColor(ColorStateList.valueOf(overlay(0x29)))
    stateLayer.setColor(if (open) overlay(0x1F) else Color.TRANSPARENT)
  }
}
