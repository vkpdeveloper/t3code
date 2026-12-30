package com.margelo.nitro.app.t3uikit

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.Menu
import android.view.MenuItem
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.view.ViewTreeObserver
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.Button
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toolbar
import androidx.activity.OnBackPressedCallback
import androidx.fragment.app.FragmentActivity
import com.margelo.nitro.core.Callback
import com.margelo.nitro.core.callAndForget
import com.margelo.nitro.navigation.AndroidNavigationChrome
import com.margelo.nitro.renderer.ActivityAttachment
import com.margelo.nitro.renderer.AndroidHost
import com.margelo.nitro.renderer.HybridImageSpec
import com.margelo.nitro.renderer.NativeImage
import com.margelo.nitro.renderer.NativeView
import com.margelo.nitro.renderer.NitroViewGroup
import com.margelo.nitro.renderer.ViewOperations
import com.margelo.nitro.renderer.ViewState
import java.util.WeakHashMap
import kotlin.math.roundToInt

// Configures the hosting NavigationStack's native Android Toolbar (brand title, dropdown switcher,
// connection status, subtitle, search, filter menu, actions, and overflow menu).
class HybridNavigationBarItems
private constructor(
  override val nativeState: ViewState,
) : HybridNavigationBarItemsSpec(), NativeView, ViewOperations by nativeState, ActivityAttachment {
  private var dirty = true

  override var searchPlaceholder: String? = null
    set(value) {
      if (field != value) {
        field = value
        dirty = true
      }
    }

  override var filters: Array<NavigationFilter> = emptyArray()
    set(value) {
      field = value
      dirty = true
    }

  override var actions: Array<NavigationAction> = emptyArray()
    set(value) {
      field = value
      dirty = true
    }

  override var menuItems: Array<NavigationMenuItem> = emptyArray()
    set(value) {
      field = value
      dirty = true
    }

  override var menuTitle: String? = null
    set(value) {
      if (field != value) {
        field = value
        dirty = true
      }
    }

  override var leadingTitle: String? = null
    set(value) {
      if (field != value) {
        field = value
        dirty = true
      }
    }

  override var leadingTitleBrand: Boolean = false
    set(value) {
      if (field != value) {
        field = value
        dirty = true
      }
    }

  override var leadingSubtitle: String? = null
    set(value) {
      if (field != value) {
        field = value
        dirty = true
      }
    }

  override var titleMenu: Array<NavigationFilter> = emptyArray()
    set(value) {
      field = value
      dirty = true
    }

  override var titleButton: String? = null
    set(value) {
      if (field != value) {
        field = value
        dirty = true
      }
    }

  override var titleImage: HybridImageSpec? = null
    set(value) {
      if (field !== value) {
        field = value
        dirty = true
      }
    }

  // Android places Compose in the floating FAB or Material NavigationRail, never in the top header.
  override var railCompose: Boolean = false
  override var materialBackground: Boolean = false
  override var minimization: String = "never"

  override var statusTitle: String? = null
    set(value) {
      if (field != value) {
        field = value
        dirty = true
      }
    }

  override var statusProgress: Boolean = false
    set(value) {
      if (field != value) {
        field = value
        dirty = true
      }
    }

  // Android's status title draws no symbol, only the spinner.
  override var statusSymbol: String = ""
  override var statusColor: String = ""
  override var statusIconColor: String = ""

  private var onTitlePressed: Callback<() -> Unit>? = null
  private var onTitleMenuSelected: Callback<(id: String) -> Unit>? = null
  private var onSearchTextChanged: Callback<(text: String) -> Unit>? = null
  private var onSearchActiveChanged: Callback<(active: Boolean) -> Unit>? = null
  private var onSearchSubmitted: Callback<(text: String) -> Unit>? = null
  private var onFilterSelected: Callback<(id: String) -> Unit>? = null
  private var onActionSelected: Callback<(id: String) -> Unit>? = null
  private var onStatusTitlePressed: Callback<() -> Unit>? = null
  private var configuredToolbar: Toolbar? = null
  private var lastSignature: String? = null
  private var buttonMenu: T3Menu? = null
  private var lastTitleSignature: String? = null
  private var wasShown = false
  // A plain Toolbar has no action bar to collapse an open search on back, so this does.
  private var searchBack: OnBackPressedCallback? = null
  private var pendingSearchText = ""

  private val chromeListener: () -> Unit = {
    lastSignature = null
    lastTitleSignature = null
    applyToToolbar()
  }

  private val titleGuardListener = ViewTreeObserver.OnPreDrawListener {
    val shown = isHostFragmentVisible()
    if (shown && !wasShown) {
      wasShown = true
      lastSignature = null
      lastTitleSignature = null
      applyToToolbar()
    } else if (!shown && wasShown) {
      clearToolbar()
    } else if (shown) {
      val toolbar = configuredToolbar
      if (toolbar != null && !usesCustomTitleView()) {
        val expected = leadingTitle
        if (!expected.isNullOrEmpty() && toolbar.title?.toString() != expected) {
          toolbar.title = expected
        }
        val expectedSub = leadingSubtitle
        if (toolbar.subtitle?.toString() != expectedSub) {
          toolbar.subtitle = expectedSub
        }
        // The navigation library restyles its title in the system font on every header update.
        styleTitleText(toolbar)
      }
    }
    true
  }

  private fun usesCustomTitleView(): Boolean =
    !statusTitle.isNullOrEmpty() || leadingTitleBrand || titleMenu.isNotEmpty() || titleButton != null

  private fun isHostFragmentVisible(): Boolean {
    if (!nativeState.view.isAttachedToWindow) return false
    var current = nativeState.view.parent
    while (current is View) {
      if (current.visibility != View.VISIBLE) return false
      current = current.parent
    }
    return true
  }

  override fun onActivityAttached(activity: FragmentActivity) {
    configuredToolbar = null
    lastSignature = null
    lastTitleSignature = null
    nativeState.view.post {
      applyToToolbar()
      AndroidNavigationChrome.applyWindowChrome(activity)
    }
  }

  override fun onActivityDetached() {
    configuredToolbar = null
    lastSignature = null
    lastTitleSignature = null
  }

  override fun setOnTitlePressed(listener: Callback<() -> Unit>?) {
    onTitlePressed = listener
  }

  override fun setOnTitleMenuSelected(listener: Callback<(id: String) -> Unit>?) {
    onTitleMenuSelected = listener
  }

  override fun setOnSearchTextChanged(listener: Callback<(text: String) -> Unit>?) {
    onSearchTextChanged = listener
  }

  override fun setOnSearchActiveChanged(listener: Callback<(active: Boolean) -> Unit>?) {
    onSearchActiveChanged = listener
  }

  override fun setOnSearchSubmitted(listener: Callback<(text: String) -> Unit>?) {
    onSearchSubmitted = listener
  }

  override fun setSearchText(text: String) {
    val search = configuredToolbar?.let { searchByToolbar[it] }
    if (search?.isOpen == true) {
      search.setText(text)
    } else {
      pendingSearchText = text
    }
  }

  override fun setOnFilterSelected(listener: Callback<(id: String) -> Unit>?) {
    onFilterSelected = listener
  }

  override fun setOnActionSelected(listener: Callback<(id: String) -> Unit>?) {
    onActionSelected = listener
  }

  override fun setOnStatusTitlePressed(listener: Callback<() -> Unit>?) {
    onStatusTitlePressed = listener
  }

  override fun afterUpdate() {
    nativeState.afterUpdate()
    if (dirty) {
      dirty = false
      applyToToolbar()
    }
  }

  private fun findHostingToolbar(): Toolbar? {
    var current = nativeState.view.parent
    while (current is ViewGroup) {
      if (current is LinearLayout && current.childCount > 0) {
        val first = current.getChildAt(0)
        if (first is Toolbar) return first
      }
      current = current.parent
    }
    return null
  }

  private fun tintedIcon(context: Context, name: String, tint: Int): Drawable? {
    val id = context.resources.getIdentifier(name, "drawable", context.packageName)
    if (id == 0) return null
    return context.resources.getDrawable(id, context.theme)?.mutate()?.apply {
      setTint(tint)
    }
  }

  // apps/mobile's AndroidAnchoredMenu: the menu's name, then rows that keep their second line.
  private fun showButtonMenu(anchor: View, action: NavigationAction) {
    val rows = menuItems.filter { it.id.startsWith(action.id + ":") }
    if (rows.isEmpty()) return
    val items = rows.map { row ->
      T3MenuItem(
        id = row.id.removePrefix(action.id + ":"),
        title = row.title,
        subtitle = row.subtitle,
        systemImage = row.systemImage,
        destructive = row.destructive,
        disabled = row.disabled,
        checked = row.on,
      )
    }
    buttonMenu = T3Menu.show(anchor, listOf(T3MenuSection(items = items)), title = action.title, gravity = Gravity.END) { id ->
      onActionSelected?.callAndForget(id)
    }
  }

  private fun removeCustomTitleView(toolbar: Toolbar) {
    for (i in toolbar.childCount - 1 downTo 0) {
      if (toolbar.getChildAt(i).tag == CUSTOM_TITLE_TAG) {
        toolbar.removeViewAt(i)
      }
    }
  }

  /** This screen's own title button; another screen's would keep calling that screen. */
  private fun titleButtonIn(toolbar: Toolbar): TitleButtonView? {
    for (i in 0 until toolbar.childCount) {
      val child = toolbar.getChildAt(i)
      if (child is TitleButtonView && child.isOwnedBy(this)) return child
    }
    return null
  }

  private fun dp(context: Context, value: Float): Int =
    (value * context.resources.displayMetrics.density).roundToInt()

  private fun buildBrandTitleView(
    context: Context,
    palette: AndroidNavigationChrome.Palette,
  ): View {
    val row = LinearLayout(context).apply {
      tag = CUSTOM_TITLE_TAG
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      contentDescription = "T3 Code"
    }
    val wordmarkId = context.resources.getIdentifier("ic_t3_wordmark", "drawable", context.packageName)
    if (wordmarkId != 0) {
      val mark = ImageView(context).apply {
        setImageResource(wordmarkId)
        setColorFilter(palette.headerFg)
        scaleType = ImageView.ScaleType.FIT_CENTER
      }
      row.addView(mark, LinearLayout.LayoutParams(dp(context, 25f), dp(context, 15f)))
    }
    val codeLabel = TextView(context).apply {
      text = "Code"
      setTextColor(palette.headerMuted)
      styleHeaderText(21f, medium = true)
      letterSpacing = -0.024f
      includeFontPadding = false
      maxLines = 1
    }
    row.addView(
      codeLabel,
      LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.WRAP_CONTENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
      ).apply { marginStart = dp(context, 5.25f) },
    )
    val badge = TextView(context).apply {
      text = "BETA"
      setTextColor(palette.headerMuted)
      styleHeaderText(9f, medium = true)
      letterSpacing = 0.1f
      maxLines = 1
      setPadding(dp(context, 5.25f), dp(context, 1.75f), dp(context, 5.25f), dp(context, 1.75f))
      background = GradientDrawable().apply {
        shape = GradientDrawable.RECTANGLE
        cornerRadius = dp(context, 99f).toFloat()
        setColor(palette.subtleBg)
      }
    }
    row.addView(
      badge,
      LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.WRAP_CONTENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
      ).apply { marginStart = dp(context, 5.25f) },
    )
    return row
  }

  private fun buildStatusTitleView(
    context: Context,
    palette: AndroidNavigationChrome.Palette,
    label: String,
    progress: Boolean,
  ): View {
    val row = LinearLayout(context).apply {
      tag = CUSTOM_TITLE_TAG
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      contentDescription = label
      setOnClickListener { onStatusTitlePressed?.callAndForget() }
    }
    if (progress) {
      val spinner = ProgressBar(context, null, android.R.attr.progressBarStyleSmall).apply {
        indeterminateTintList = ColorStateList.valueOf(palette.headerMuted)
      }
      row.addView(spinner, LinearLayout.LayoutParams(dp(context, 18f), dp(context, 18f)))
    }
    val text = TextView(context).apply {
      this.text = label
      setTextColor(palette.headerMuted)
      styleHeaderText(16f, medium = true)
      maxLines = 1
      ellipsize = TextUtils.TruncateAt.END
    }
    row.addView(
      text,
      LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.WRAP_CONTENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
      ).apply { if (progress) marginStart = dp(context, 7f) },
    )
    return row
  }

  private fun buildTitleDropdownView(
    context: Context,
    palette: AndroidNavigationChrome.Palette,
    label: String,
  ): View {
    val subtitle = leadingSubtitle
    val row = LinearLayout(context).apply {
      tag = CUSTOM_TITLE_TAG
      orientation = LinearLayout.HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      contentDescription = when (subtitle) {
        null -> "$label, switch list"
        "" -> label
        else -> "$label, $subtitle"
      }
      minimumHeight = dp(context, 48f)
      setPadding(0, 0, dp(context, 8f), 0)
      setOnClickListener { anchor ->
        T3Menu.show(anchor, filterMenuSections(titleMenu.toList())) { id ->
          onTitleMenuSelected?.callAndForget(id)
        }
      }
    }
    val text = TextView(context).apply {
      this.text = label
      setTextColor(palette.headerFg)
      styleHeaderText(TITLE_SP, medium = true, titleMaxScale(subtitle))
      maxLines = 1
      ellipsize = TextUtils.TruncateAt.END
    }
    if (subtitle == null) {
      row.addView(text)
    } else {
      val titles = if (subtitle.isEmpty()) text else LinearLayout(context).apply {
        orientation = LinearLayout.VERTICAL
        addView(text)
        addView(
          TextView(context).apply {
            this.text = subtitle
            setTextColor(palette.headerMuted)
            styleHeaderText(SUBTITLE_SP, medium = false, titleMaxScale(subtitle))
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
          },
        )
      }
      row.addView(
        titles,
        LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
      )
    }
    val chevronId = context.resources.getIdentifier("ic_t3_chevron_down", "drawable", context.packageName)
    if (chevronId != 0) {
      val chevron = ImageView(context).apply {
        setImageResource(chevronId)
        setColorFilter(palette.headerMuted)
      }
      row.addView(
        chevron,
        LinearLayout.LayoutParams(dp(context, 18f), dp(context, 18f)).apply {
          marginStart = dp(context, 4f)
        },
      )
    }
    return row
  }

  /** The title as a button with its picture, kept across updates so a status change never drops TalkBack's focus. */
  private inner class TitleButtonView(context: Context) : LinearLayout(context) {
    private val picture = ImageView(context).apply {
      scaleType = ImageView.ScaleType.FIT_CENTER
      outlineProvider = ViewOutlineProvider.BACKGROUND
      clipToOutline = true
    }
    private val title = line()
    private val subtitle = line()

    init {
      tag = CUSTOM_TITLE_TAG
      orientation = HORIZONTAL
      gravity = Gravity.CENTER_VERTICAL
      minimumHeight = dp(context, 48f)
      setPadding(dp(context, 4f), 0, dp(context, 12f), 0)
      addView(picture, LayoutParams(dp(context, 32f), dp(context, 32f)).apply { marginEnd = dp(context, 10f) })
      val titles = LinearLayout(context).apply {
        orientation = VERTICAL
        // In the default full width a longer text is cut: TextView then skips the new layout.
        addView(title, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
        addView(subtitle, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT))
      }
      addView(titles, LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
    }

    private fun line() = TextView(context).apply {
      maxLines = 1
      ellipsize = TextUtils.TruncateAt.END
      importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    fun isOwnedBy(items: HybridNavigationBarItems) = items === this@HybridNavigationBarItems

    fun update(palette: AndroidNavigationChrome.Palette, pressLabel: String) {
      val titleText = leadingTitle ?: ""
      val subtitleText = leadingSubtitle ?: ""
      title.text = titleText
      title.setTextColor(palette.headerFg)
      title.styleHeaderText(TITLE_SP, medium = true, titleMaxScale(subtitleText))
      subtitle.text = subtitleText
      subtitle.setTextColor(palette.headerMuted)
      subtitle.styleHeaderText(SUBTITLE_SP, medium = false, titleMaxScale(subtitleText))
      subtitle.visibility = if (subtitleText.isEmpty()) GONE else VISIBLE
      picture.background = GradientDrawable().apply {
        shape = GradientDrawable.OVAL
        setColor(palette.subtleBg)
      }
      picture.setImageBitmap((titleImage as? NativeImage)?.bitmap)
      background = RippleDrawable(
        ColorStateList.valueOf((palette.headerFg and 0x00FFFFFF) or 0x1F000000),
        null,
        GradientDrawable().apply {
          cornerRadius = dp(context, 24f).toFloat()
          setColor(Color.WHITE)
        },
      )
      contentDescription = if (subtitleText.isEmpty()) titleText else "$titleText, $subtitleText"
      setOnClickListener { onTitlePressed?.callAndForget() }
      accessibilityDelegate = object : View.AccessibilityDelegate() {
        override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
          super.onInitializeAccessibilityNodeInfo(host, info)
          info.className = Button::class.java.name
          info.addAction(
            AccessibilityNodeInfo.AccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, pressLabel),
          )
        }
      }
    }
  }

  private fun styleToolbar(toolbar: Toolbar, palette: AndroidNavigationChrome.Palette) {
    val headerBg = AndroidNavigationChrome.headerBackground(toolbar, palette)
    toolbar.setBackgroundColor(headerBg)
    toolbar.setTitleTextColor(palette.headerFg)
    toolbar.setSubtitleTextColor(palette.headerMuted)
    toolbar.navigationIcon?.mutate()?.setTint(palette.headerFg)
    toolbar.overflowIcon = tintedIcon(toolbar.context, "ic_t3_more", palette.headerFg) ?: toolbar.overflowIcon
    (toolbar.parent as? View)?.setBackgroundColor(headerBg)
    styleTitleText(toolbar)
  }

  private fun styleTitleText(toolbar: Toolbar) {
    val subtitle = toolbar.subtitle
    for (i in 0 until toolbar.childCount) {
      val child = toolbar.getChildAt(i)
      if (child !is TextView || child.tag == CUSTOM_TITLE_TAG) continue
      child.includeFontPadding = subtitle.isNullOrEmpty()
      if (!subtitle.isNullOrEmpty() && child.text == subtitle) {
        child.styleHeaderText(SUBTITLE_SP, medium = false, titleMaxScale(subtitle))
      } else if (child.text == toolbar.title) {
        child.styleHeaderText(TITLE_SP, medium = true, titleMaxScale(subtitle))
      }
    }
  }

  // Two lines at 1.15 fill the 56dp header; at 1.25 the subtitle loses its descenders.
  private fun titleMaxScale(subtitle: CharSequence?): Float = if (subtitle.isNullOrEmpty()) 1.4f else 1.15f

  private fun openSearch(toolbar: Toolbar, segment: View, palette: AndroidNavigationChrome.Palette) {
    if (searchByToolbar[toolbar]?.isOpen == true) return
    val activity = runCatching { AndroidHost.activity }.getOrNull() ?: return
    lateinit var opened: ToolbarSearch
    opened = ToolbarSearch(
      toolbar,
      palette,
      searchPlaceholder ?: "",
      onText = { onSearchTextChanged?.callAndForget(it) },
      onSubmit = { onSearchSubmitted?.callAndForget(it) },
      onClosed = { onSearchClosed(toolbar, opened) },
    )
    searchByToolbar[toolbar] = opened
    searchBack?.remove()
    searchBack = object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        opened.close()
      }
    }.also { activity.onBackPressedDispatcher.addCallback(it) }
    val initialText = pendingSearchText
    pendingSearchText = ""
    opened.open(segment, initialText)
    onSearchActiveChanged?.callAndForget(true)
    toolbar.post { if (opened.isOpen) AndroidNavigationChrome.setSearchActive(true) }
  }

  private fun onSearchClosed(toolbar: Toolbar, closed: ToolbarSearch) {
    if (searchByToolbar[toolbar] !== closed) return
    searchByToolbar.remove(toolbar)
    searchBack?.remove()
    searchBack = null
    onSearchActiveChanged?.callAndForget(false)
    // The header rebuilds itself from the chrome listener once it is no longer searching.
    AndroidNavigationChrome.setSearchActive(false)
  }

  private fun dismissSearch(toolbar: Toolbar) {
    val open = searchByToolbar.remove(toolbar) ?: return
    open.dismissNow()
    searchBack?.remove()
    searchBack = null
    onSearchActiveChanged?.callAndForget(false)
    AndroidNavigationChrome.setSearchActive(false)
  }

  // A group narrows the list once its first choice, its "all", is off and another one is on.
  // Settings also checks every environment while "all" is on.
  private fun isFilterCustomized(): Boolean =
    filters.groupBy { it.group }.values.any { group -> !group.first().on && group.any { it.on } }

  private fun clearToolbar() {
    buttonMenu?.dismiss()
    val toolbar = configuredToolbar ?: return
    configuredToolbar = null
    lastSignature = null
    lastTitleSignature = null
    wasShown = false
    if (activeOwnerByToolbar[toolbar] === this) {
      activeOwnerByToolbar.remove(toolbar)
      removeCustomTitleView(toolbar)
      toolbar.subtitle = null
      dismissSearch(toolbar)
      toolbar.menu.clear()
      toolbar.setOnMenuItemClickListener(null)
      toolbar.setOnClickListener(null)
    }
  }

  private fun applyToToolbar() {
    if (!isHostFragmentVisible()) return
    val toolbar = findHostingToolbar() ?: return
    // Rebuilding the header under an open search would tear it out, whichever screen's items ask;
    // the search's close notifies the chrome listeners, so they catch up then.
    if (searchByToolbar[toolbar]?.isOpen == true) return
    if (configuredToolbar != null && configuredToolbar !== toolbar) {
      clearToolbar()
    }
    configuredToolbar = toolbar
    wasShown = true
    activeOwnerByToolbar[toolbar] = this
    val palette = AndroidNavigationChrome.paletteFor(toolbar.context)

    val titleSig = buildString {
      append(palette.headerBg).append('|').append(palette.headerFg).append('|')
      append(palette.headerMuted).append('|').append(palette.subtleBg).append('|')
      append(statusTitle ?: "").append('|').append(statusProgress).append('|')
      append(leadingTitleBrand).append('|').append(leadingTitle ?: "").append('|')
      append(leadingSubtitle ?: "").append('|')
      titleMenu.forEach { append(it.id).append(':').append(it.on).append(',') }
      append('|').append(titleButton).append('|').append(System.identityHashCode(titleImage))
    }
    if (titleSig != lastTitleSignature) {
      lastTitleSignature = titleSig
      val status = statusTitle
      val pressLabel = titleButton
      val isTitleButton =
        pressLabel != null && status.isNullOrEmpty() && !leadingTitleBrand && titleMenu.isEmpty()
      val shownButton = if (isTitleButton) titleButtonIn(toolbar) else null
      if (shownButton == null) removeCustomTitleView(toolbar)
      toolbar.setOnClickListener(null)
      when {
        !status.isNullOrEmpty() -> {
          toolbar.title = ""
          toolbar.subtitle = null
          toolbar.addView(
            buildStatusTitleView(toolbar.context, palette, status, statusProgress),
            Toolbar.LayoutParams(
              ViewGroup.LayoutParams.WRAP_CONTENT,
              ViewGroup.LayoutParams.WRAP_CONTENT,
              Gravity.CENTER_VERTICAL or Gravity.START,
            ),
          )
        }
        leadingTitleBrand -> {
          toolbar.title = ""
          toolbar.subtitle = null
          toolbar.addView(
            buildBrandTitleView(toolbar.context, palette),
            Toolbar.LayoutParams(
              ViewGroup.LayoutParams.WRAP_CONTENT,
              ViewGroup.LayoutParams.WRAP_CONTENT,
              Gravity.CENTER_VERTICAL or Gravity.START,
            ),
          )
        }
        titleMenu.isNotEmpty() -> {
          toolbar.title = ""
          toolbar.subtitle = null
          toolbar.addView(
            buildTitleDropdownView(toolbar.context, palette, leadingTitle ?: ""),
            Toolbar.LayoutParams(
              ViewGroup.LayoutParams.WRAP_CONTENT,
              ViewGroup.LayoutParams.WRAP_CONTENT,
              Gravity.CENTER_VERTICAL or Gravity.START,
            ),
          )
        }
        pressLabel != null -> {
          toolbar.title = ""
          toolbar.subtitle = null
          val button = shownButton ?: TitleButtonView(toolbar.context)
          button.update(palette, pressLabel)
          if (shownButton == null) {
            toolbar.addView(
              button,
              Toolbar.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.CENTER_VERTICAL or Gravity.START,
              ),
            )
          }
        }
        else -> {
          if (!leadingTitle.isNullOrEmpty()) {
            toolbar.title = leadingTitle
          }
          toolbar.subtitle = leadingSubtitle
        }
      }
    }
    styleToolbar(toolbar, palette)

    val iconTint = palette.headerFg
    val filterCustomized = isFilterCustomized()
    val signature = buildString {
      append(iconTint).append('|').append(palette.headerBg).append('|')
      append(searchPlaceholder ?: "").append('|')
      append(filterCustomized).append('|')
      filters.forEach { append(it.id).append(':').append(it.on).append(',') }
      append('|')
      actions.forEach { append(it.id).append(':').append(it.title).append(':').append(it.systemImage).append(',') }
      append('|')
      menuItems.forEach {
        append(it.id).append(':').append(it.title).append(':').append(it.subtitle ?: "").append(':')
        append(it.on).append(':').append(it.disabled).append(',')
      }
    }
    if (signature == lastSignature) return
    lastSignature = signature
    // An open button menu shows the rows it opened with; a row could then run a newer action.
    buttonMenu?.dismiss()

    val menu = toolbar.menu
    menu.clear()

    // Claude's header: every action in one split button, search first and the overflow last.
    val context = toolbar.context
    val group = SplitButtonGroup(context, palette)
    val searchText = searchPlaceholder
    if (searchText != null) {
      tintedIcon(context, "ic_t3_search", iconTint)?.let { icon ->
        group.addIcon(icon, searchText) { segment -> openSearch(toolbar, segment, palette) }
      }
    }
    val (closing, leading) = actions.partition { it.id == "inspector-close" || it.id == "__inspector_close__" }
    fun addAction(action: NavigationAction) {
      val onPress: (View) -> Unit = { segment ->
        if (action.id.startsWith(BUTTON_MENU_PREFIX)) {
          showButtonMenu(segment, action)
        } else {
          onActionSelected?.callAndForget(action.id)
        }
      }
      val icon = actionIconName(action.systemImage)?.let { tintedIcon(context, it, iconTint) }
      if (icon != null) group.addIcon(icon, action.title, onPress) else group.addText(action.title, onPress)
    }
    leading.forEach(::addAction)
    if (filters.isNotEmpty()) {
      val filterIconName = if (filterCustomized) "ic_t3_filter_filled" else "ic_t3_filter"
      tintedIcon(context, filterIconName, iconTint)?.let { icon ->
        group.addIcon(icon, "Filter") { segment ->
          T3Menu.show(segment, filterMenuSections(filters.toList()), gravity = Gravity.END) { id ->
            onFilterSelected?.callAndForget(id)
          }
        }
      }
    }
    closing.forEach(::addAction)
    // A button menu's rows open from its own button, not the overflow.
    val overflow = menuItems.filter { !it.id.startsWith(BUTTON_MENU_PREFIX) }
    if (overflow.isNotEmpty()) {
      tintedIcon(context, "ic_t3_more", iconTint)?.let { icon ->
        group.addIcon(icon, "More options") { segment ->
          val items = overflow.map { entry ->
            T3MenuItem(
              id = entry.id,
              title = entry.title,
              subtitle = entry.subtitle,
              systemImage = entry.systemImage,
              destructive = entry.destructive,
              disabled = entry.disabled,
              checked = entry.on,
            )
          }
          T3Menu.show(segment, listOf(T3MenuSection(title = menuTitle, items = items)), gravity = Gravity.END) { id ->
            onActionSelected?.callAndForget(id)
          }
        }
      }
    }
    if (group.childCount > 0) {
      val item = menu.add(Menu.NONE, ID_GROUP, 0, "")
      item.actionView = group
      item.setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
    }
    toolbar.setOnMenuItemClickListener(null)
  }

  private fun actionIconName(systemImage: String?): String? = when (systemImage) {
    "plus" -> "ic_t3_plus"
    "checkmark" -> "ic_t3_check"
    "arrow.clockwise" -> "ic_t3_refresh"
    "folder" -> "ic_t3_folder"
    "person.2" -> "ic_t3_users"
    "globe" -> "ic_t3_globe"
    "xmark" -> "ic_t3_close"
    "sidebar.right" -> "ic_t3_sidebar_right"
    "sidebar.left" -> "ic_t3_sidebar_left"
    "list.bullet" -> "ic_t3_list"
    "arrow.up.left.and.arrow.down.right" -> "ic_t3_expand"
    "iphone" -> "ic_t3_iphone"
    "terminal" -> "ic_t3_terminal"
    "keyboard" -> "ic_t3_keyboard"
    "info.circle" -> "ic_t3_info"
    "chevron.left" -> "ic_t3_chevron_left"
    "doc.text" -> "ic_t3_doc_text"
    "arrow.triangle.branch" -> "ic_t3_git_branch"
    "point.topleft.down.curvedto.point.bottomright.up" -> "ic_t3_git_merge"
    "exclamationmark.triangle" -> "ic_t3_warning"
    else -> null
  }

  init {
    AndroidHost.register(this)
    nativeState.bind(this)
    nativeState.view.visibility = View.GONE
    nativeState.view.addOnAttachStateChangeListener(
      object : View.OnAttachStateChangeListener {
        override fun onViewAttachedToWindow(v: View) {
          dirty = false
          AndroidNavigationChrome.addListener(chromeListener)
          v.viewTreeObserver.addOnPreDrawListener(titleGuardListener)
          v.post { applyToToolbar() }
        }

        override fun onViewDetachedFromWindow(v: View) {
          AndroidNavigationChrome.removeListener(chromeListener)
          v.viewTreeObserver.removeOnPreDrawListener(titleGuardListener)
          clearToolbar()
        }
      },
    )
  }

  companion object : HybridNavigationBarItemsSpec.Companion {
    private val activeOwnerByToolbar = WeakHashMap<Toolbar, HybridNavigationBarItems>()
    private const val CUSTOM_TITLE_TAG = "t3_custom_title"
    private const val ID_GROUP = 1001
    private const val TITLE_SP = 20f
    private const val SUBTITLE_SP = 13f
    // One open search per toolbar, which several screens' items can share.
    private val searchByToolbar = WeakHashMap<Toolbar, ToolbarSearch>()
    // NavigationBar.tsx's id for a menu's own header button; its rows are `<that id>:<row id>`.
    private const val BUTTON_MENU_PREFIX = "__menu__:"

    override fun constructor(): HybridNavigationBarItems {
      val view = NitroViewGroup(AndroidHost.context)
      return HybridNavigationBarItems(ViewState(view))
    }
  }
}
