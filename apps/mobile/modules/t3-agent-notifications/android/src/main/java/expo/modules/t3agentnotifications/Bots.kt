package expo.modules.t3agentnotifications

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.core.graphics.drawable.IconCompat
import com.facebook.react.HeadlessJsTaskService
import com.facebook.react.bridge.Arguments
import com.facebook.react.jstasks.HeadlessJsTaskConfig
import java.io.File
import java.io.FileOutputStream
import java.security.MessageDigest
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject

internal data class BotEntry(
  val environmentId: String,
  val threadId: String,
  val name: String,
  /** The thread's deep link, as agent activity pushes carry it in `alert_path`. */
  val path: String,
  val muted: Boolean,
  val unread: Int,
  val petKey: String?
)

/** Copy comes from JS so it follows the app language; English until the app first publishes. */
internal class BotCopy(json: JSONObject?) {
  val channelName = json.text("channelName", "Bots")
  val you = json.text("you", "You")
  val reply = json.text("reply", "Reply")
  val notSent = json.text("notSent", "Not sent yet")
  val failed = json.text("failed", "Couldn't send")
  val empty = json.text("empty", "No bots yet")
  val create = json.text("create", "Create a bot")
}

private fun JSONObject?.text(key: String, fallback: String) =
  this?.optString(key)?.takeIf { it.isNotBlank() } ?: fallback

class BotReplyReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val path = intent.data?.path ?: return
    val text = RemoteInput.getResultsFromIntent(intent)
      ?.getCharSequence(Bots.REPLY_KEY)?.toString()?.trim().orEmpty()
    Bots.receiveReply(context, path, text)
  }
}

/** Runs the JS task that hands replies to the app's send queue, starting JS if the app was killed. */
class BotReplyTaskService : HeadlessJsTaskService() {
  override fun getTaskConfig(intent: Intent?): HeadlessJsTaskConfig? =
    HeadlessJsTaskConfig(Bots.REPLY_TASK, Arguments.createMap(), 60_000, true)
}

/**
 * The bots the app last published, so pushes, replies and the home screen widget know them while
 * JS is not running. Each bot's pet is a still frame cropped once into app storage.
 */
object Bots {
  const val CHANNEL = "bots"
  internal const val TAG = "t3-bot:"
  internal const val REPLY_KEY = "t3-bot-reply"
  // Registered in JS by androidBots.ts.
  internal const val REPLY_TASK = "T3BotReply"
  private const val STORE = "t3-bots"
  private const val MESSAGES_KEPT = 6

  private fun prefs(context: Context) = context.getSharedPreferences(STORE, Context.MODE_PRIVATE)

  private fun manager(context: Context) = context.getSystemService(NotificationManager::class.java)

  @Synchronized
  fun publish(context: Context, json: String) {
    val published = JSONObject(json)
    val bots = published.optJSONArray("bots") ?: JSONArray()
    prefs(context).edit()
      .putString("bots", bots.toString())
      .putString("copy", published.optJSONObject("copy")?.toString())
      .putString("scheme", published.optString("scheme").ifBlank { "t3code" })
      .apply()
    // Show the channel in system settings once there is a bot, and rename it with the language.
    if (bots.length() > 0) channel(context)
    BotsWidget.update(context)
  }

  @Synchronized
  internal fun entries(context: Context): List<BotEntry> {
    val array = runCatching { JSONArray(prefs(context).getString("bots", null) ?: "[]") }
      .getOrNull() ?: return emptyList()
    return (0 until array.length()).mapNotNull { index ->
      val bot = array.optJSONObject(index) ?: return@mapNotNull null
      val path = bot.optString("path").takeIf { it.startsWith("/threads/") }
        ?: return@mapNotNull null
      BotEntry(
        environmentId = bot.optString("environmentId"),
        threadId = bot.optString("threadId"),
        name = bot.optString("name").take(48),
        path = path,
        muted = bot.optBoolean("muted"),
        unread = bot.optInt("unread").coerceAtLeast(0),
        petKey = if (bot.isNull("petKey")) null else bot.optString("petKey")
      )
    }
  }

  internal fun forPath(context: Context, path: String?): BotEntry? =
    path?.let { entries(context).firstOrNull { bot -> bot.path == it } }

  internal fun copy(context: Context) =
    BotCopy(runCatching { prefs(context).getString("copy", null)?.let(::JSONObject) }.getOrNull())

  internal fun scheme(context: Context) = prefs(context).getString("scheme", null) ?: "t3code"

  // A still is a few kilobytes and its key names one revision of a pet, so stills are kept.
  private fun stillFile(context: Context, key: String): File {
    val digest = MessageDigest.getInstance("SHA-256").digest(key.toByteArray())
      .joinToString("") { "%02x".format(it) }
    return File(File(context.filesDir, "t3-bot-pets"), "${digest.take(32)}.png")
  }

  fun hasStill(context: Context, key: String) = stillFile(context, key).exists()

  /**
   * Crops one cell of an 8-column pet sheet (a file or content URI) into the still for `key`.
   * A key names one revision of a pet, so an existing still is never redrawn.
   */
  fun cacheStill(context: Context, key: String, sheetUri: String, column: Int, row: Int): Boolean {
    val file = stillFile(context, key)
    if (file.exists()) return true
    return try {
      val sheet = context.contentResolver.openInputStream(Uri.parse(sheetUri))
        ?.use { BitmapFactory.decodeStream(it) } ?: return false
      val cell = sheet.width / 8
      if (cell <= 0 || column < 0 || row < 0 ||
        (column + 1) * cell > sheet.width || (row + 1) * cell > sheet.height
      ) {
        return false
      }
      val still = Bitmap.createBitmap(sheet, column * cell, row * cell, cell, cell)
      file.parentFile?.mkdirs()
      val partial = File(file.path + ".partial")
      FileOutputStream(partial).use { still.compress(Bitmap.CompressFormat.PNG, 100, it) }
      val written = partial.renameTo(file)
      if (written) BotsWidget.update(context)
      written
    } catch (_: Exception) {
      false
    }
  }

  internal fun still(context: Context, key: String?): Bitmap? =
    key?.let { stillFile(context, it) }?.takeIf { it.exists() }
      ?.let { runCatching { BitmapFactory.decodeFile(it.path) }.getOrNull() }

  private fun channel(context: Context) {
    if (Build.VERSION.SDK_INT >= 26) {
      manager(context).createNotificationChannel(
        NotificationChannel(CHANNEL, copy(context).channelName, NotificationManager.IMPORTANCE_HIGH)
      )
    }
  }

  /** Android drops posts to a blocked channel. */
  internal fun channelEnabled(context: Context) = Build.VERSION.SDK_INT < 26 ||
    manager(context).getNotificationChannel(CHANNEL)?.importance != NotificationManager.IMPORTANCE_NONE

  /**
   * Alert bodies read "<status>: <text>". A bot's reply is its message; a request shows what the
   * bot needs from the user, which a mute never silences.
   */
  internal fun message(body: String): Pair<String, Boolean> {
    val phase = ActivityPhase.forStatus(body.substringBefore(": ", ""))
    return when {
      phase == ActivityPhase.COMPLETED -> body.substringAfter(": ") to false
      phase?.needsUser == true -> phase.heading to true
      phase != null -> phase.heading to false
      else -> body to false
    }
  }

  /** Adds an alert to the bot's conversation. Returns false when a mute keeps it off the phone. */
  @Synchronized
  internal fun postAlert(context: Context, scheme: String, bot: BotEntry, body: String, at: Long): Boolean {
    val (text, needsUser) = message(body)
    if (bot.muted && !needsUser) return false
    channel(context)
    val pet = still(context, bot.petKey)
    val copy = copy(context)
    val style = conversation(context, bot, copy)
    style.addMessage(text, at, botPerson(bot, pet))
    post(context, scheme, bot, style, pet, copy, status = null, alert = true)
    if (!needsUser) addUnread(context, bot.path)
    return true
  }

  private fun conversation(context: Context, bot: BotEntry, copy: BotCopy) =
    manager(context).activeNotifications.firstOrNull { it.tag == tag(bot.path) }
      ?.let { NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(it.notification) }
      ?: NotificationCompat.MessagingStyle(Person.Builder().setName(copy.you).setKey("t3-you").build())

  private fun botPerson(bot: BotEntry, pet: Bitmap?) = Person.Builder()
    .setName(bot.name)
    .setKey(bot.path)
    .setBot(true)
    .apply { if (pet != null) setIcon(IconCompat.createWithBitmap(pet)) }
    .build()

  private fun tag(path: String) = "$TAG$path"

  private fun post(
    context: Context,
    scheme: String,
    bot: BotEntry,
    style: NotificationCompat.MessagingStyle,
    pet: Bitmap?,
    copy: BotCopy,
    status: String?,
    alert: Boolean
  ) {
    while (style.messages.size > MESSAGES_KEPT) style.messages.removeAt(0)
    val builder = NotificationCompat.Builder(context, CHANNEL)
      .setSmallIcon(R.drawable.agent_activity_mark)
      .setStyle(style)
      .setContentTitle(bot.name)
      .setContentText(style.messages.lastOrNull()?.text)
      .setLargeIcon(pet)
      .setSubText(status)
      .setCategory(NotificationCompat.CATEGORY_MESSAGE)
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      .setAutoCancel(true)
      .setContentIntent(openApp(context, scheme, bot.path))
      .addAction(replyAction(context, bot.path, copy))
    if (alert) builder.setDefaults(Notification.DEFAULT_ALL) else builder.setSilent(true)
    manager(context).notify(tag(bot.path), 0, builder.build())
  }

  private fun replyAction(context: Context, path: String, copy: BotCopy): NotificationCompat.Action {
    // The path is the intent's data, so every bot gets its own PendingIntent.
    val intent = Intent(context, BotReplyReceiver::class.java)
      .setData(Uri.Builder().scheme("t3-bot-reply").path(path).build())
    // RemoteInput writes the typed text into the intent, so it has to stay mutable.
    val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
    val pending = PendingIntent.getBroadcast(
      context,
      path.hashCode(),
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or mutable
    )
    return NotificationCompat.Action.Builder(0, copy.reply, pending)
      .addRemoteInput(RemoteInput.Builder(REPLY_KEY).setLabel(copy.reply).build())
      .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
      .setShowsUserInterface(false)
      .build()
  }

  /** Opens `route` in the app the way a notification tap does. */
  internal fun openApp(context: Context, scheme: String, route: String): PendingIntent? {
    val intent = context.packageManager.getLaunchIntentForPackage(context.packageName) ?: return null
    intent.setAction(Intent.ACTION_VIEW).setData(Uri.parse("$scheme:/$route"))
      .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    return PendingIntent.getActivity(
      context,
      route.hashCode(),
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )
  }

  private fun addUnread(context: Context, path: String) {
    val array = runCatching { JSONArray(prefs(context).getString("bots", null) ?: "[]") }
      .getOrNull() ?: return
    for (index in 0 until array.length()) {
      val bot = array.optJSONObject(index) ?: continue
      if (bot.optString("path") == path) bot.put("unread", bot.optInt("unread") + 1)
    }
    prefs(context).edit().putString("bots", array.toString()).apply()
    BotsWidget.update(context)
  }

  /**
   * Keeps the typed text until JS has queued it, shows it in the conversation (which also ends
   * the action's spinner), and starts the task that sends it.
   */
  @Synchronized
  internal fun receiveReply(context: Context, path: String, text: String) {
    val bot = forPath(context, path)
    val ids = ids(path)
    if (text.isEmpty() || bot == null || ids == null) {
      // Nothing to send, or a bot this phone no longer knows: still answer the action.
      if (bot != null) repost(context, bot, null, null)
      else manager(context).cancel(tag(path), 0)
      return
    }
    val reply = JSONObject()
      .put("id", UUID.randomUUID().toString())
      .put("commandId", UUID.randomUUID().toString())
      .put("environmentId", ids.first)
      .put("threadId", ids.second)
      .put("path", path)
      .put("text", text)
    prefs(context).edit().putString("replies", pendingReplies(context).put(reply).toString()).apply()
    repost(context, bot, text, null)
    try {
      // A notification action puts the app on Android's allowlist for starting a service.
      context.startService(Intent(context, BotReplyTaskService::class.java))
      HeadlessJsTaskService.acquireWakeLockNow(context)
    } catch (_: IllegalStateException) {
      repost(context, bot, null, copy(context).notSent)
    } catch (_: SecurityException) {
      repost(context, bot, null, copy(context).notSent)
    }
  }

  private fun ids(path: String): Pair<String, String>? {
    val parts = path.split('/')
    if (parts.size != 4 || parts[1] != "threads") return null
    val environmentId = Uri.decode(parts[2])
    val threadId = Uri.decode(parts[3])
    return if (environmentId.isEmpty() || threadId.isEmpty()) null else environmentId to threadId
  }

  private fun pendingReplies(context: Context) =
    runCatching { JSONArray(prefs(context).getString("replies", null) ?: "[]") }.getOrNull()
      ?: JSONArray()

  /** Replies JS has not queued yet, oldest first. */
  @Synchronized
  fun pendingRepliesJson(context: Context): String = pendingReplies(context).toString()

  /** The app's send queue holds the reply now and keeps it across restarts. */
  @Synchronized
  fun replyQueued(context: Context, id: String) {
    val replies = pendingReplies(context)
    val kept = JSONArray()
    for (index in 0 until replies.length()) {
      val reply = replies.optJSONObject(index) ?: continue
      if (reply.optString("id") != id) kept.put(reply)
    }
    prefs(context).edit().putString("replies", kept.toString()).apply()
  }

  /**
   * `sent` leaves the conversation as it is; `queued` and `failed` say so under the bot's name.
   * A conversation the user dismissed stays dismissed: the chat shows what happened.
   */
  @Synchronized
  fun replyStatus(context: Context, path: String, status: String) {
    if (status == "sent") return
    val bot = forPath(context, path) ?: return
    if (manager(context).activeNotifications.none { it.tag == tag(path) }) return
    val copy = copy(context)
    repost(context, bot, null, if (status == "failed") copy.failed else copy.notSent)
  }

  private fun repost(context: Context, bot: BotEntry, reply: String?, status: String?) {
    val copy = copy(context)
    val style = conversation(context, bot, copy)
    // A null person is the user.
    if (reply != null) style.addMessage(reply, System.currentTimeMillis(), null as Person?)
    post(context, scheme(context), bot, style, still(context, bot.petKey), copy, status, alert = false)
  }
}
