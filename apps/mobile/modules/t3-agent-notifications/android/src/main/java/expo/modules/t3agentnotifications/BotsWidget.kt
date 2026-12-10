package expo.modules.t3agentnotifications

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.os.Bundle
import android.view.View
import android.widget.RemoteViews

class BotsWidgetProvider : AppWidgetProvider() {
  override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
    ids.forEach { BotsWidget.render(context, manager, it) }
  }

  override fun onAppWidgetOptionsChanged(
    context: Context,
    manager: AppWidgetManager,
    id: Int,
    options: Bundle
  ) {
    BotsWidget.render(context, manager, id)
  }
}

/**
 * The Bots home screen widget, drawn natively from what the app last published so a tap opens a
 * bot's chat even when the app is not running. Pets are still frames.
 */
internal object BotsWidget {
  // Cells, in dp, that fit a pet, its name and its badge.
  private const val CELL_WIDTH_DP = 72
  private const val CELL_HEIGHT_DP = 92
  private const val MAX_ROWS = 3

  fun update(context: Context) {
    val manager = AppWidgetManager.getInstance(context) ?: return
    manager.getAppWidgetIds(ComponentName(context, BotsWidgetProvider::class.java))
      .forEach { render(context, manager, it) }
  }

  fun render(context: Context, manager: AppWidgetManager, id: Int) {
    val options = manager.getAppWidgetOptions(id)
    // Portrait size: launchers report the narrowest width and the tallest height.
    val width = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH).takeIf { it > 0 } ?: 250
    val height =
      options.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT).takeIf { it > 0 } ?: 110
    val columns = (width / CELL_WIDTH_DP).coerceAtLeast(1)
    val rows = (height / CELL_HEIGHT_DP).coerceIn(1, MAX_ROWS)
    val bots = Bots.entries(context)
    val copy = Bots.copy(context)
    val scheme = Bots.scheme(context)
    val views = RemoteViews(context.packageName, R.layout.t3_bots_widget)
    views.removeAllViews(R.id.t3_bots_widget_grid)
    if (bots.isEmpty()) {
      views.setViewVisibility(R.id.t3_bots_widget_grid, View.GONE)
      views.setViewVisibility(R.id.t3_bots_widget_empty, View.VISIBLE)
      views.setTextViewText(R.id.t3_bots_widget_empty_title, copy.empty)
      views.setTextViewText(R.id.t3_bots_widget_empty_action, copy.create)
      views.setOnClickPendingIntent(
        R.id.t3_bots_widget_empty,
        Bots.openApp(context, scheme, "/bots/new")
      )
    } else {
      views.setViewVisibility(R.id.t3_bots_widget_empty, View.GONE)
      views.setViewVisibility(R.id.t3_bots_widget_grid, View.VISIBLE)
      bots.take(columns * rows).chunked(columns).forEach { chunk ->
        val row = RemoteViews(context.packageName, R.layout.t3_bots_widget_row)
        chunk.forEach { row.addView(R.id.t3_bots_widget_row, cell(context, scheme, it)) }
        // Blank cells keep every pet the same size in a short last row.
        repeat(columns - chunk.size) {
          val blank = RemoteViews(context.packageName, R.layout.t3_bots_widget_item)
          blank.setViewVisibility(R.id.t3_bots_item, View.INVISIBLE)
          row.addView(R.id.t3_bots_widget_row, blank)
        }
        views.addView(R.id.t3_bots_widget_grid, row)
      }
    }
    manager.updateAppWidget(id, views)
  }

  private fun cell(context: Context, scheme: String, bot: BotEntry): RemoteViews {
    val cell = RemoteViews(context.packageName, R.layout.t3_bots_widget_item)
    val pet = Bots.still(context, bot.petKey)
    if (pet != null) {
      cell.setImageViewBitmap(R.id.t3_bots_item_pet, pet)
    } else {
      cell.setImageViewResource(R.id.t3_bots_item_pet, R.drawable.t3_bots_widget_pet_placeholder)
    }
    cell.setTextViewText(R.id.t3_bots_item_name, bot.name)
    cell.setContentDescription(R.id.t3_bots_item, bot.name)
    if (bot.unread > 0) {
      cell.setViewVisibility(R.id.t3_bots_item_badge, View.VISIBLE)
      cell.setTextViewText(R.id.t3_bots_item_badge, if (bot.unread > 9) "9+" else "${bot.unread}")
    } else {
      cell.setViewVisibility(R.id.t3_bots_item_badge, View.GONE)
    }
    cell.setOnClickPendingIntent(R.id.t3_bots_item, Bots.openApp(context, scheme, bot.path))
    return cell
  }
}
