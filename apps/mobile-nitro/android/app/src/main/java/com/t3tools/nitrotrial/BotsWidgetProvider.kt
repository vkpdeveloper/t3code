package com.t3tools.nitrotrial

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.os.Bundle
import android.view.View
import android.widget.RemoteViews
import com.margelo.nitro.app.t3platform.T3BotEntry
import com.margelo.nitro.app.t3platform.T3Bots

/**
 * The Bots widget, drawn from what the app last published so a tap opens a bot's chat even when
 * the app is not running. Pets are still frames.
 */
class BotsWidgetProvider : AppWidgetProvider() {
  override fun onUpdate(
    context: Context,
    appWidgetManager: AppWidgetManager,
    appWidgetIds: IntArray,
  ) = drawInBackground(context, appWidgetManager, appWidgetIds)

  override fun onAppWidgetOptionsChanged(
    context: Context,
    appWidgetManager: AppWidgetManager,
    appWidgetId: Int,
    newOptions: Bundle,
  ) = drawInBackground(context, appWidgetManager, intArrayOf(appWidgetId))

  // Reading a pet per bot would otherwise hold up JavaScript, which runs on the main thread.
  private fun drawInBackground(context: Context, manager: AppWidgetManager, widgetIds: IntArray) {
    val result = goAsync()
    Thread {
      try {
        for (widgetId in widgetIds) draw(context, manager, widgetId)
      } finally {
        // Null when a caller other than the system draws the widget.
        result?.finish()
      }
    }.start()
  }

  private fun draw(context: Context, manager: AppWidgetManager, widgetId: Int) {
    val options = manager.getAppWidgetOptions(widgetId)
    // Portrait size: launchers report the narrowest width and the tallest height.
    val width = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH).takeIf { it > 0 } ?: 250
    val height =
      options.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT).takeIf { it > 0 } ?: 110
    val columns = (width / CELL_WIDTH_DP).coerceAtLeast(1)
    val rows = (height / CELL_HEIGHT_DP).coerceIn(1, MAX_ROWS)
    val bots = T3Bots.entries(context)
    val views = RemoteViews(context.packageName, R.layout.widget_bots)
    views.removeAllViews(R.id.bots_widget_grid)
    if (bots.isEmpty()) {
      val copy = T3Bots.copy(context)
      views.setViewVisibility(R.id.bots_widget_grid, View.GONE)
      views.setViewVisibility(R.id.bots_widget_empty, View.VISIBLE)
      views.setTextViewText(R.id.bots_widget_empty_title, copy.empty)
      views.setTextViewText(R.id.bots_widget_empty_action, copy.create)
      views.setOnClickPendingIntent(R.id.bots_widget_empty, T3Bots.openApp(context, "/bots/new"))
    } else {
      views.setViewVisibility(R.id.bots_widget_empty, View.GONE)
      views.setViewVisibility(R.id.bots_widget_grid, View.VISIBLE)
      for (chunk in bots.take(columns * rows).chunked(columns)) {
        val row = RemoteViews(context.packageName, R.layout.widget_bots_row)
        for (bot in chunk) row.addView(R.id.bots_widget_row, cell(context, bot))
        // Blank cells keep every pet the same size in a short last row.
        repeat(columns - chunk.size) {
          val blank = RemoteViews(context.packageName, R.layout.widget_bots_item)
          blank.setViewVisibility(R.id.bots_item, View.INVISIBLE)
          row.addView(R.id.bots_widget_row, blank)
        }
        views.addView(R.id.bots_widget_grid, row)
      }
    }
    manager.updateAppWidget(widgetId, views)
  }

  private fun cell(context: Context, bot: T3BotEntry): RemoteViews {
    val cell = RemoteViews(context.packageName, R.layout.widget_bots_item)
    val pet = T3Bots.still(context, bot.petKey)
    if (pet != null) {
      cell.setImageViewBitmap(R.id.bots_item_pet, pet)
    } else {
      cell.setImageViewResource(R.id.bots_item_pet, R.drawable.widget_bots_pet_placeholder)
    }
    cell.setTextViewText(R.id.bots_item_name, bot.name)
    cell.setContentDescription(R.id.bots_item, bot.name)
    if (bot.unread > 0) {
      cell.setViewVisibility(R.id.bots_item_badge, View.VISIBLE)
      cell.setTextViewText(R.id.bots_item_badge, if (bot.unread > 9) "9+" else "${bot.unread}")
    } else {
      cell.setViewVisibility(R.id.bots_item_badge, View.GONE)
    }
    cell.setOnClickPendingIntent(R.id.bots_item, T3Bots.openApp(context, bot.path))
    return cell
  }

  companion object {
    // Cells, in dp, that fit a pet, its name and its badge.
    private const val CELL_WIDTH_DP = 72
    private const val CELL_HEIGHT_DP = 92
    private const val MAX_ROWS = 3
  }
}
