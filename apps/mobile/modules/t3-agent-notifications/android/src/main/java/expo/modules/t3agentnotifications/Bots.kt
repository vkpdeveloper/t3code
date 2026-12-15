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
  val name: String,
  /** The thread's deep link, as agent activity pushes carry it in `alert_path`. */
  val path: String,
  val muted: Boolean,
  val unread: Int,
  val petKey: String?
)

/** Copy comes from JS so it follows the app language; English until the app first publishes. */
internal class BotCopy(json: JSONObject?) {
  val channelName = json.text("channelName", "Bot updates")
  val needsYouChannelName = json.text("needsYouChannelName", "Bot needs you")
  val open = json.text("open", "Open")
  val mute = json.text("mute", "Mute")
  val you = json.text("you", "You")
  val reply = json.text("reply", "Reply")
  val notSent = json.text("notSent", "Not sent yet")
  val failed = json.text("failed", "Couldn't send")
  val empty = json.text("empty", "No bots yet")
  val create = json.text("create", "Create a bot")
}

internal fun JSONObject?.text(key: String, fallback: String) =
  this?.optString(key)?.takeIf { it.isNotBlank() } ?: fallback

class BotReplyReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val path = intent.data?.path ?: return
    val text = RemoteInput.getResultsFromIntent(intent)
      ?.getCharSequence(Bots.REPLY_KEY)?.toString()?.trim().orEmpty()
    Bots.receiveReply(context, path, text)
  }
}

class BotMuteReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val path = intent.data?.path ?: return
    Bots.receiveMute(context, path)
  }
}

/** Runs the JS task that queues replies and mutes to send, starting JS if the app was killed. */
class BotReplyTaskService : HeadlessJsTaskService() {
  override fun getTaskConfig(intent: Intent?): HeadlessJsTaskConfig? =
    HeadlessJsTaskConfig(Bots.REPLY_TASK, Arguments.createMap(), 60_000, true)
}

/**
 * The bots the app last published, so pushes, replies and the home screen widget know them
 * while JS is not running. Each bot's pet is a still frame cropped once into app storage.
 */
object Bots {
  /** What the bot says. Made at default importance; a channel an older build made keeps its own. */
  const val CHANNEL = "bots"
  /** A request in its chat, or a session it watches that waits on the user. */
  const val NEEDS_YOU_CHANNEL = "bots-needs-you"
  internal const val TAG = "t3-bot:"
  // Starts with TAG, so signing out clears these with the conversations.
  private const val NEEDS_YOU_TAG = "t3-bot:needs:"
  internal const val REPLY_KEY = "t3-bot-reply"
  // Registered in JS by androidBots.ts.
  internal const val REPLY_TASK = "T3BotReply"
  private const val STORE = "t3-bots"
  private const val MESSAGES_KEPT = 6

  private fun prefs(context: Context) =
    context.getSharedPreferences(STORE, Context.MODE_PRIVATE)

  private fun manager(context: Context) =
    context.getSystemService(NotificationManager::class.java)

  @Synchronized
  fun publish(context: Context, json: String) {
    val published = JSONObject(json)
    val bots = published.optJSONArray("bots") ?: JSONArray()
    prefs(context).edit()
      .putString("bots", bots.toString())
      .putString("copy", published.optJSONObject("copy")?.toString())
      .putString("scheme", published.optString("scheme").ifBlank { "t3code" })
      .apply()
    // Shows the channel in system settings once there is a bot, renamed with the language.
    if (bots.length() > 0) channel(context)
    BotsWidget.update(context)
  }

  @Synchronized
  internal fun entries(context: Context): List<BotEntry> {
    val array = storedBots(context) ?: return emptyList()
    return (0 until array.length()).mapNotNull { index ->
      val bot = array.optJSONObject(index)
      val path = bot?.optString("path")?.takeIf { it.startsWith("/threads/") }
      if (bot == null || path == null) {
        null
      } else {
        BotEntry(
          name = bot.optString("name").take(48),
          path = path,
          muted = bot.optBoolean("muted"),
          unread = bot.optInt("unread").coerceAtLeast(0),
          petKey = if (bot.isNull("petKey")) null else bot.optString("petKey")
        )
      }
    }
  }

  private fun storedBots(context: Context) =
    runCatching { JSONArray(prefs(context).getString("bots", null) ?: "[]") }.getOrNull()

  internal fun forPath(context: Context, path: String?): BotEntry? =
    path?.let { entries(context).firstOrNull { bot -> bot.path == it } }

  /** The bot whose thread an alert's group names, as `["<environmentId>", "<threadId>"]`. */
  internal fun forGroup(context: Context, group: String?): BotEntry? {
    val ids = group?.let { runCatching { JSONArray(it) }.getOrNull() } ?: return null
    if (ids.length() != 2) return null
    return forPath(context, "/threads/${Uri.encode(ids.optString(0))}/${Uri.encode(ids.optString(1))}")
  }

  internal fun copy(context: Context) = BotCopy(
    runCatching { prefs(context).getString("copy", null)?.let(::JSONObject) }.getOrNull()
  )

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
    if (!file.exists()) {
      val still = runCatching { crop(context, sheetUri, column, row) }.getOrNull()
      val written = still != null && runCatching { write(still, file) }.getOrDefault(false)
      if (written) BotsWidget.update(context)
    }
    return file.exists()
  }

  private fun crop(context: Context, sheetUri: String, column: Int, row: Int): Bitmap? {
    val sheet = context.contentResolver.openInputStream(Uri.parse(sheetUri))
      ?.use { BitmapFactory.decodeStream(it) } ?: return null
    val cell = sheet.width / 8
    // Throws for a cell outside the sheet, which counts as no still.
    return Bitmap.createBitmap(sheet, column * cell, row * cell, cell, cell)
  }

  private fun write(still: Bitmap, file: File): Boolean {
    file.parentFile?.mkdirs()
    val partial = File(file.path + ".partial")
    FileOutputStream(partial).use { still.compress(Bitmap.CompressFormat.PNG, 100, it) }
    return partial.renameTo(file)
  }

  internal fun still(context: Context, key: String?): Bitmap? =
    key?.let { stillFile(context, it) }?.takeIf { it.exists() }
      ?.let { runCatching { BitmapFactory.decodeFile(it.path) }.getOrNull() }

  private fun channel(context: Context) {
    if (Build.VERSION.SDK_INT >= 26) {
      val copy = copy(context)
      manager(context).createNotificationChannels(
        listOf(
          NotificationChannel(CHANNEL, copy.channelName, NotificationManager.IMPORTANCE_DEFAULT),
          NotificationChannel(
            NEEDS_YOU_CHANNEL,
            copy.needsYouChannelName,
            NotificationManager.IMPORTANCE_HIGH
          ),
        )
      )
    }
  }

  /** Android drops posts to a blocked channel. */
  internal fun channelEnabled(context: Context, channel: String) =
    Build.VERSION.SDK_INT < 26 ||
      manager(context).getNotificationChannel(channel)?.importance !=
      NotificationManager.IMPORTANCE_NONE

  /**
   * Alert bodies read "<status>: <text>". What the bot said, or why its run matters, is the
   * message; a request in its chat shows what it needs, which a mute never silences.
   */
  internal fun message(context: Context, body: String): Pair<String, Boolean> {
    val phase = ActivityPhase.forStatus(body.substringBefore(": ", ""))
    return when {
      phase == ActivityPhase.COMPLETED || phase == ActivityPhase.FAILED ->
        body.substringAfter(": ") to false
      phase != null -> AgentNotifications.copy(context).heading(phase) to phase.needsUser
      else -> body to false
    }
  }

  /**
   * Posts a bot's alert and returns its channel, or null when a mute keeps it off the phone.
   * `path` is where the alert leads: the bot's thread, or a session it watches that needs the
   * user, which the server links instead.
   */
  @Synchronized
  internal fun postAlert(
    context: Context,
    bot: BotEntry,
    body: String,
    at: Long,
    path: String
  ): String? {
    val (text, needsUser) = message(context, body)
    val needsYou = needsUser || path != bot.path
    if (!needsYou && bot.muted) return null
    channel(context)
    if (needsYou) {
      postNeedsYou(context, bot, text, at, path)
      return NEEDS_YOU_CHANNEL
    }
    val style = conversation(context, bot)
    style.addMessage(text, at, botPerson(bot, still(context, bot.petKey)))
    post(context, bot, style, null, true)
    addUnread(context, bot.path)
    return CHANNEL
  }

  /** One notification per waiting thread, so answering one leaves the others. */
  private fun postNeedsYou(context: Context, bot: BotEntry, text: String, at: Long, path: String) {
    val pet = still(context, bot.petKey)
    val style = NotificationCompat.MessagingStyle(
      Person.Builder().setName(copy(context).you).setKey("t3-you").build()
    ).addMessage(text, at, botPerson(bot, pet))
    val open = openApp(context, scheme(context), path)
    val builder = NotificationCompat.Builder(context, NEEDS_YOU_CHANNEL)
      .setSmallIcon(R.drawable.agent_activity_mark)
      .setStyle(style)
      .setContentTitle(bot.name)
      .setContentText(text)
      .setLargeIcon(pet)
      .setCategory(NotificationCompat.CATEGORY_MESSAGE)
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      .setGroup(tag(bot.path))
      .setAutoCancel(true)
      .setDefaults(Notification.DEFAULT_ALL)
      .setContentIntent(open)
    if (open != null) builder.addAction(0, copy(context).open, open)
    manager(context).notify("$NEEDS_YOU_TAG$path", 0, builder.build())
  }

  private fun conversation(context: Context, bot: BotEntry): NotificationCompat.MessagingStyle {
    val showing = manager(context).activeNotifications.firstOrNull { it.tag == tag(bot.path) }
    return showing?.let {
      NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(it.notification)
    } ?: NotificationCompat.MessagingStyle(
      Person.Builder().setName(copy(context).you).setKey("t3-you").build()
    )
  }

  private fun botPerson(bot: BotEntry, pet: Bitmap?) = Person.Builder()
    .setName(bot.name)
    .setKey(bot.path)
    .setBot(true)
    .apply { if (pet != null) setIcon(IconCompat.createWithBitmap(pet)) }
    .build()

  private fun tag(path: String) = "$TAG$path"

  private fun post(
    context: Context,
    bot: BotEntry,
    style: NotificationCompat.MessagingStyle,
    status: String?,
    alert: Boolean
  ) {
    while (style.messages.size > MESSAGES_KEPT) style.messages.removeAt(0)
    val builder = NotificationCompat.Builder(context, CHANNEL)
      .setSmallIcon(R.drawable.agent_activity_mark)
      .setStyle(style)
      .setContentTitle(bot.name)
      .setContentText(style.messages.lastOrNull()?.text)
      .setLargeIcon(still(context, bot.petKey))
      .setSubText(status)
      .setCategory(NotificationCompat.CATEGORY_MESSAGE)
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      .setGroup(tag(bot.path))
      .setAutoCancel(true)
      .setContentIntent(openApp(context, scheme(context), bot.path))
      .addAction(replyAction(context, bot.path))
    val copy = copy(context)
    openApp(context, scheme(context), bot.path)?.let { builder.addAction(0, copy.open, it) }
    // A mute is the way out of a chatty bot, so it sits on its messages, not on what needs the user.
    builder.addAction(0, copy.mute, muteAction(context, bot.path))
    if (alert) builder.setDefaults(Notification.DEFAULT_ALL) else builder.setSilent(true)
    manager(context).notify(tag(bot.path), 0, builder.build())
  }

  private fun replyAction(context: Context, path: String): NotificationCompat.Action {
    val label = copy(context).reply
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
    return NotificationCompat.Action.Builder(0, label, pending)
      .addRemoteInput(RemoteInput.Builder(REPLY_KEY).setLabel(label).build())
      .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
      .setShowsUserInterface(false)
      .build()
  }

  private fun muteAction(context: Context, path: String): PendingIntent {
    val intent = Intent(context, BotMuteReceiver::class.java)
      .setData(Uri.Builder().scheme("t3-bot-mute").path(path).build())
    return PendingIntent.getBroadcast(
      context,
      path.hashCode(),
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )
  }

  /**
   * Mutes the bot here at once and keeps the mute until JS has told the server, which owns it.
   * Its conversation goes away; what needs the user still notifies.
   */
  @Synchronized
  internal fun receiveMute(context: Context, path: String) {
    manager(context).cancel(tag(path), 0)
    val ids = ids(path) ?: return
    val array = storedBots(context)
    if (array != null) {
      for (index in 0 until array.length()) {
        val bot = array.optJSONObject(index)
        if (bot?.optString("path") == path) bot.put("muted", true)
      }
      prefs(context).edit().putString("bots", array.toString()).apply()
    }
    val mute = JSONObject()
      .put("id", UUID.randomUUID().toString())
      .put("environmentId", ids.first)
      .put("threadId", ids.second)
    prefs(context).edit().putString("mutes", pendingMutes(context).put(mute).toString()).apply()
    startReplyTask(context)
  }

  private fun pendingMutes(context: Context) =
    runCatching { JSONArray(prefs(context).getString("mutes", null) ?: "[]") }.getOrNull()
      ?: JSONArray()

  /** Mutes JS has not sent yet, oldest first. */
  @Synchronized
  fun pendingMutesJson(context: Context): String = pendingMutes(context).toString()

  @Synchronized
  fun muteDone(context: Context, id: String) {
    val mutes = pendingMutes(context)
    val kept = JSONArray()
    for (index in 0 until mutes.length()) {
      val mute = mutes.optJSONObject(index)
      if (mute != null && mute.optString("id") != id) kept.put(mute)
    }
    prefs(context).edit().putString("mutes", kept.toString()).apply()
  }

  /** Opens `route` in the app the way a notification tap does. */
  internal fun openApp(context: Context, scheme: String, route: String): PendingIntent? {
    val intent = context.packageManager.getLaunchIntentForPackage(context.packageName)
      ?: return null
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
    val array = storedBots(context) ?: return
    for (index in 0 until array.length()) {
      val bot = array.optJSONObject(index)
      if (bot?.optString("path") == path) bot.put("unread", bot.optInt("unread") + 1)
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
    if (bot == null) {
      // A bot this phone no longer knows: still answer the action.
      manager(context).cancel(tag(path), 0)
    } else if (text.isEmpty() || ids == null) {
      repost(context, bot, null, null)
    } else {
      val reply = JSONObject()
        .put("id", UUID.randomUUID().toString())
        .put("commandId", UUID.randomUUID().toString())
        .put("environmentId", ids.first)
        .put("threadId", ids.second)
        .put("path", path)
        .put("text", text)
      val replies = pendingReplies(context).put(reply)
      prefs(context).edit().putString("replies", replies.toString()).apply()
      repost(context, bot, text, null)
      if (!startReplyTask(context)) repost(context, bot, null, copy(context).notSent)
    }
  }

  private fun startReplyTask(context: Context): Boolean = try {
    // A notification action puts the app on Android's allowlist for starting a service.
    context.startService(Intent(context, BotReplyTaskService::class.java))
    HeadlessJsTaskService.acquireWakeLockNow(context)
    true
  } catch (_: IllegalStateException) {
    false
  } catch (_: SecurityException) {
    false
  }

  private fun ids(path: String): Pair<String, String>? {
    val parts = path.split('/').map { Uri.decode(it) }
    val valid = parts.size == 4 && parts[1] == "threads" && parts[2].isNotEmpty()
    return if (valid && parts[3].isNotEmpty()) parts[2] to parts[3] else null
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
      val reply = replies.optJSONObject(index)
      if (reply != null && reply.optString("id") != id) kept.put(reply)
    }
    prefs(context).edit().putString("replies", kept.toString()).apply()
  }

  /**
   * `sent` leaves the conversation as it is; `queued` and `failed` say so under the bot's name.
   * A conversation the user dismissed stays dismissed: the chat shows what happened.
   */
  @Synchronized
  fun replyStatus(context: Context, path: String, status: String) {
    val bot = forPath(context, path)
    val showing = manager(context).activeNotifications.any { it.tag == tag(path) }
    if (bot != null && showing && status != "sent") {
      val copy = copy(context)
      repost(context, bot, null, if (status == "failed") copy.failed else copy.notSent)
    }
  }

  private fun repost(context: Context, bot: BotEntry, reply: String?, status: String?) {
    val style = conversation(context, bot)
    // A null person is the user.
    if (reply != null) style.addMessage(reply, System.currentTimeMillis(), null as Person?)
    post(context, bot, style, status, false)
  }
}
