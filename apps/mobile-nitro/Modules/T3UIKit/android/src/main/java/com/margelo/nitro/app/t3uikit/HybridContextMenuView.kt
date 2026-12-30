package com.margelo.nitro.app.t3uikit

import android.content.Context
import android.graphics.Point
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.HapticFeedbackConstants
import android.view.InputDevice
import android.view.MotionEvent
import android.view.ViewConfiguration
import com.margelo.nitro.core.Callback
import com.margelo.nitro.core.callAndForget
import com.margelo.nitro.core.callSync
import com.margelo.nitro.renderer.AndroidHost
import com.margelo.nitro.renderer.NativeView
import com.margelo.nitro.renderer.NitroViewGroup
import com.margelo.nitro.renderer.ViewOperations
import com.margelo.nitro.renderer.ViewState
import kotlin.math.hypot
import kotlin.math.roundToInt

class HybridContextMenuView
private constructor(
  private val host: ContextMenuHostView,
  override val nativeState: ViewState,
) : HybridContextMenuViewSpec(), NativeView, ViewOperations by nativeState {
  override var items: Array<MenuItem> = emptyArray()
  override var menuTitle: String = ""

  private var itemProvider: Callback<() -> Array<MenuItem>>? = null
  private var onSelectListener: Callback<(id: String) -> Unit>? = null

  override fun setItemProvider(provider: Callback<() -> Array<MenuItem>>?) {
    itemProvider = provider
  }

  override fun setOnSelect(listener: Callback<(id: String) -> Unit>?) {
    onSelectListener = listener
  }

  private fun resolveItems(): Array<MenuItem> {
    val provider = itemProvider
    return if (provider != null) {
      runCatching { provider.callSync() }.getOrDefault(emptyArray())
    } else {
      items
    }
  }

  private fun prepareMenu(): ((rawX: Float, rawY: Float) -> Unit)? {
    val entries = resolveItems()
    if (entries.isEmpty()) return null
    return { rawX, rawY ->
      val window = IntArray(2).also(host.rootView::getLocationOnScreen)
      val press = Point(rawX.roundToInt() - window[0], rawY.roundToInt() - window[1])
      val sections = contextMenuSections(entries.toList())
      T3Menu.show(host, sections, title = menuTitle, press = press) { id -> onSelectListener?.callAndForget(id) }
      host.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
    }
  }

  init {
    nativeState.bind(this)
    host.prepareMenu = ::prepareMenu
  }

  companion object : HybridContextMenuViewSpec.Companion {
    override fun constructor(): HybridContextMenuView {
      val host = ContextMenuHostView(AndroidHost.context)
      return HybridContextMenuView(host, ViewState(host))
    }
  }
}

/** Opens a menu when one finger rests on it for the system's long press time. */
private class ContextMenuHostView(context: Context) : NitroViewGroup(context) {
  /** Gives what opens the menu for a press at a point of the screen, or null without a menu. */
  var prepareMenu: (() -> ((rawX: Float, rawY: Float) -> Unit)?)? = null
  private var openMenu: ((rawX: Float, rawY: Float) -> Unit)? = null
  private val handler = Handler(Looper.getMainLooper())
  private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
  private val longPressTimeout = ViewConfiguration.getLongPressTimeout().toLong()
  private var waiting = false
  // Points of the screen: a swipe moves this view along with the finger, which then stands still in it.
  private var downX = 0f
  private var downY = 0f
  private var restX = 0f
  private var restY = 0f
  private var restAt = 0L

  // JavaScript shares the main thread, so moves can still be queued when the time is up. They are
  // handled before the next frame's animations, and only then is it known that the finger rests.
  private val rested = Runnable {
    openMenu = prepareMenu?.invoke()
    if (openMenu == null) return@Runnable stopWaiting()
    // Or a link inside would open its own menu meanwhile.
    cancelChildren()
    postOnAnimation(open)
  }
  private val open = Runnable {
    if (!waiting) return@Runnable
    stopWaiting()
    openMenu?.invoke(downX, downY)
    endGesture()
  }

  private fun startWaiting(event: MotionEvent) {
    restX = event.rawX
    restY = event.rawY
    restAt = event.eventTime
    handler.removeCallbacks(rested)
    removeCallbacks(open)
    handler.postAtTime(rested, restAt + longPressTimeout)
  }

  private fun stopWaiting() {
    waiting = false
    handler.removeCallbacks(rested)
    removeCallbacks(open)
  }

  private fun cancelChildren() = withCancel { super.dispatchTouchEvent(it) }

  // Ends the touch for the whole window, or the same finger would go on to slide the row or scroll
  // the list behind the menu.
  private fun endGesture() = withCancel { rootView.dispatchTouchEvent(it) }

  private inline fun withCancel(dispatch: (MotionEvent) -> Unit) {
    val now = SystemClock.uptimeMillis()
    val cancel = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, 0f, 0f, 0)
    cancel.source = InputDevice.SOURCE_TOUCHSCREEN
    dispatch(cancel)
    cancel.recycle()
  }

  override fun dispatchTouchEvent(event: MotionEvent): Boolean {
    if (!isEnabled) return false
    when (event.actionMasked) {
      MotionEvent.ACTION_DOWN -> {
        waiting = true
        downX = event.rawX
        downY = event.rawY
        startWaiting(event)
      }
      MotionEvent.ACTION_MOVE ->
        if (waiting) {
          if (hypot(event.rawX - downX, event.rawY - downY) > touchSlop) stopWaiting()
          // A slow slide is still under way when the time is up, so the wait starts over as it moves.
          else if (hypot(event.rawX - restX, event.rawY - restY) > touchSlop / 3) startWaiting(event)
        }
      MotionEvent.ACTION_UP -> {
        // A busy main thread can take the release before the timer.
        val held = waiting && event.eventTime - restAt >= longPressTimeout
        stopWaiting()
        val menu = if (held) prepareMenu?.invoke() else null
        if (menu != null) {
          menu(downX, downY)
          cancelChildren()
          return true
        }
      }
      MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_CANCEL -> stopWaiting()
    }
    super.dispatchTouchEvent(event)
    // Plain text takes no touch, and a view that takes none hears nothing of the slide that follows.
    return true
  }

  // Android sends the move, release or cancel that stops the timer only to a view that took the press.
  override fun onTouchEvent(event: MotionEvent): Boolean =
    super.onTouchEvent(event) || event.actionMasked == MotionEvent.ACTION_DOWN

  override fun onDetachedFromWindow() {
    stopWaiting()
    super.onDetachedFromWindow()
  }
}
