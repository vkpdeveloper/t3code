package com.margelo.nitro.app.t3platform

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
import android.os.Handler
import android.os.Looper
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.core.graphics.drawable.IconCompat
import com.margelo.nitro.core.Callback
import com.margelo.nitro.core.callAndForget
import com.margelo.nitro.renderer.AndroidHost
import java.io.File
import java.security.MessageDigest
import java.util.UUID
import org.json.JSONArray
import org.json.JSONObject

data class T3BotEntry(
  val name: String,
  /** The thread's deep link, as agent activity pushes carry it in `alert_path`. */
  val path: String,
  val muted: Boolean,
  val unread: Int,
  val petKey: String?,
)

/** Copy comes from JS so it follows the app language; English until the app first publishes. */
class T3BotCopy internal constructor(json: JSONObject?) {
  internal val channelName = json.text("channelName", "Bot updates")
  internal val needsYouChannelName = json.text("needsYouChannelName", "Bot needs you")
  internal val open = json.text("open", "Open")
  internal val mute = json.text("mute", "Mute")
  internal val you = json.text("you", "You")
  internal val reply = json.text("reply", "Reply")
  internal val notSent = json.text("notSent", "Not sent yet")
  internal val failed = json.text("failed", "Couldn't send")
  val empty = json.text("empty", "No bots yet")
  val create = json.text("create", "Create a bot")
  private val headings = json?.optJSONObject("headings")

  /** JS keys these by the English status the relay puts before an alert's text. */
  internal fun heading(phase: ActivityPhase) = headings.text(phase.status, phase.heading)
}

private fun JSONObject?.text(key: String, fallback: String) =
  this?.optString(key)?.takeIf { it.isNotBlank() } ?: fallback

private fun JSONArray.objects() = (0 until length()).mapNotNull { optJSONObject(it) }

class T3BotReplyReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val path = intent.data?.path ?: return
    val text = RemoteInput.getResultsFromIntent(intent)
      ?.getCharSequence(T3Bots.REPLY_KEY)?.toString()?.trim().orEmpty()
    T3Bots.receiveReply(context.applicationContext, path, text) { goAsync() }
  }
}

class T3BotMuteReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val path = intent.data?.path ?: return
    T3Bots.receiveMute(context.applicationContext, path) { goAsync() }
  }
}

/**
 * The bots the app last published, so pushes, replies and the home screen widget know them while
 * JS is not running. Nitro UI runs JS only while the app's activity exists, with nothing like
 * React Native's headless task, so a reply or mute made without it waits here for the next launch.
 */
object T3Bots {
  /** What the bot says. */
  internal const val CHANNEL = "bots"
  /** A request in its chat, or a session it watches that waits on the user. */
  internal const val NEEDS_YOU_CHANNEL = "bots-needs-you"
  internal const val TAG = "t3-bot:"
  // Starts with TAG, so signing out clears these with the conversations.
  private const val NEEDS_YOU_TAG = "t3-bot:needs:"
  internal const val REPLY_KEY = "t3-bot-reply"
  internal const val WIDGET_KIND = "Bots"
  private const val STORE = "t3-bots"
  private const val REPLIES = "replies"
  private const val MUTES = "mutes"
  private const val MESSAGES_KEPT = 6
  // Android stops a receiver that has not finished after 10 seconds.
  private const val HOLD_MS = 8_000L

  private val mainHandler = Handler(Looper.getMainLooper())
  private val holds = HashMap<String, BroadcastReceiver.PendingResult>()
  @Volatile private var actionListener: Callback<() -> Unit>? = null

  private fun prefs(context: Context) = context.getSharedPreferences(STORE, Context.MODE_PRIVATE)

  private fun manager(context: Context) = context.getSystemService(NotificationManager::class.java)

  @Synchronized
  fun publish(context: Context, json: String) {
    val published = JSONObject(json)
    val bots = published.optJSONArray("bots") ?: JSONArray()
    prefs(context).edit().putString("copy", published.optJSONObject("copy")?.toString()).apply()
    saveBots(context, bots)
    // Shows the channels in system settings once there is a bot, renamed with the language.
    if (bots.length() > 0) channels(context)
    T3AndroidWidgetStore.refreshWidget(context, WIDGET_KIND)
  }

  @Synchronized
  fun entries(context: Context): List<T3BotEntry> = storedBots(context).objects().mapNotNull { bot ->
    val path = bot.optString("path").takeIf { it.startsWith("/threads/") } ?: return@mapNotNull null
    T3BotEntry(
      name = bot.optString("name").take(48),
      path = path,
      muted = bot.optBoolean("muted"),
      unread = bot.optInt("unread").coerceAtLeast(0),
      petKey = if (bot.isNull("petKey")) null else bot.optString("petKey"),
    )
  }

  private fun storedBots(context: Context) =
    runCatching { JSONArray(prefs(context).getString("bots", null) ?: "[]") }.getOrNull()
      ?: JSONArray()

  /** A mute the server has not heard of yet holds, whatever the list JS last read says. */
  private fun saveBots(context: Context, bots: JSONArray) {
    val muted = actions(context).getJSONArray(MUTES).objects().map { it.optString("path") }
    bots.objects().filter { it.optString("path") in muted }.forEach { it.put("muted", true) }
    prefs(context).edit().putString("bots", bots.toString()).apply()
  }

  internal fun forPath(context: Context, path: String?): T3BotEntry? =
    path?.let { entries(context).firstOrNull { bot -> bot.path == it } }

  /**
   * The bot an agent activity alert is about. Its group names the bot's thread, as
   * `["<environmentId>", "<threadId>"]`, even when the alert leads to a session it watches.
   */
  internal fun forAlert(context: Context, data: Map<String, String>): T3BotEntry? {
    val group = data["alert_group"]?.takeIf { it.isNotBlank() } ?: return null
    val ids = runCatching { JSONArray(group) }.getOrNull()?.takeIf { it.length() == 2 }
    val path = ids?.let {
      "/threads/${Uri.encode(it.optString(0))}/${Uri.encode(it.optString(1))}"
    }
    return forPath(context, path) ?: forPath(context, data["alert_path"])
  }

  fun copy(context: Context) = T3BotCopy(
    runCatching { prefs(context).getString("copy", null)?.let(::JSONObject) }.getOrNull(),
  )

  // A still is a few kilobytes and its key names one revision of a pet, so stills are kept.
  private fun stillFile(context: Context, key: String): File {
    val digest = MessageDigest.getInstance("SHA-256").digest(key.toByteArray())
      .joinToString("") { "%02x".format(it) }
    return File(File(context.filesDir, "t3-bot-pets"), "${digest.take(32)}.png")
  }

  internal fun hasStill(context: Context, key: String) = stillFile(context, key).exists()

  internal fun cacheStill(context: Context, key: String, png: ByteArray) {
    val file = stillFile(context, key)
    if (file.exists()) return
    file.parentFile?.mkdirs()
    val partial = File("${file.path}.partial")
    partial.writeBytes(png)
    check(partial.renameTo(file)) { "The pet's still could not be saved." }
    T3AndroidWidgetStore.refreshWidget(context, WIDGET_KIND)
  }

  fun still(context: Context, key: String?): Bitmap? =
    key?.let { stillFile(context, it) }?.takeIf { it.exists() }
      ?.let { runCatching { BitmapFactory.decodeFile(it.path) }.getOrNull() }

  private fun channels(context: Context) {
    val copy = copy(context)
    manager(context).createNotificationChannels(
      listOf(
        NotificationChannel(CHANNEL, copy.channelName, NotificationManager.IMPORTANCE_DEFAULT),
        NotificationChannel(
          NEEDS_YOU_CHANNEL,
          copy.needsYouChannelName,
          NotificationManager.IMPORTANCE_HIGH,
        ),
      ),
    )
  }

  /**
   * Alert bodies read "<status>: <text>". What the bot said, or why its run matters, is the
   * message; a request in its chat shows what it needs, which a mute never silences.
   */
  private fun message(context: Context, body: String): Pair<String, Boolean> {
    val phase = ActivityPhase.forStatus(body.substringBefore(": ", ""))
    return when {
      phase == ActivityPhase.COMPLETED || phase == ActivityPhase.FAILED ->
        body.substringAfter(": ") to false
      phase != null -> copy(context).heading(phase) to phase.needsUser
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
    bot: T3BotEntry,
    body: String,
    at: Long,
    path: String,
  ): String? {
    val (text, needsUser) = message(context, body)
    val needsYou = needsUser || path != bot.path
    if (!needsYou && bot.muted) return null
    channels(context)
    if (needsYou) {
      postNeedsYou(context, bot, text, at, path)
      return NEEDS_YOU_CHANNEL
    }
    val style = conversation(context, bot)
    style.addMessage(text, at, botPerson(bot, still(context, bot.petKey)))
    post(context, bot, style, null, alert = true)
    addUnread(context, bot.path)
    return CHANNEL
  }

  /** One notification per waiting thread, so answering one leaves the others. */
  private fun postNeedsYou(
    context: Context,
    bot: T3BotEntry,
    text: String,
    at: Long,
    path: String,
  ) {
    val pet = still(context, bot.petKey)
    val style = NotificationCompat.MessagingStyle(user(context))
      .addMessage(text, at, botPerson(bot, pet))
    val open = openApp(context, path)
    val builder = base(context, NEEDS_YOU_CHANNEL, bot, pet)
      .setStyle(style)
      .setContentText(text)
      .setDefaults(Notification.DEFAULT_ALL)
      .setContentIntent(open)
    if (open != null) builder.addAction(0, copy(context).open, open)
    manager(context).notify("$NEEDS_YOU_TAG$path", 0, builder.build())
  }

  private fun base(context: Context, channel: String, bot: T3BotEntry, pet: Bitmap?) =
    NotificationCompat.Builder(context, channel)
      .setSmallIcon(T3AgentNotifications.smallIconRes(context))
      .setContentTitle(bot.name)
      .setLargeIcon(pet)
      .setCategory(NotificationCompat.CATEGORY_MESSAGE)
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      .setGroup(tag(bot.path))
      .setAutoCancel(true)

  private fun showing(context: Context, path: String) =
    manager(context).activeNotifications.firstOrNull { it.tag == tag(path) }?.notification

  private fun conversation(context: Context, bot: T3BotEntry): NotificationCompat.MessagingStyle =
    showing(context, bot.path)
      ?.let { NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(it) }
      ?: NotificationCompat.MessagingStyle(user(context))

  private fun user(context: Context) =
    Person.Builder().setName(copy(context).you).setKey("t3-you").build()

  private fun botPerson(bot: T3BotEntry, pet: Bitmap?) = Person.Builder()
    .setName(bot.name)
    .setKey(bot.path)
    .setBot(true)
    .apply { if (pet != null) setIcon(IconCompat.createWithBitmap(pet)) }
    .build()

  private fun tag(path: String) = "$TAG$path"

  private fun post(
    context: Context,
    bot: T3BotEntry,
    style: NotificationCompat.MessagingStyle,
    status: String?,
    alert: Boolean,
  ) {
    while (style.messages.size > MESSAGES_KEPT) style.messages.removeAt(0)
    val copy = copy(context)
    val open = openApp(context, bot.path)
    val builder = base(context, CHANNEL, bot, still(context, bot.petKey))
      .setStyle(style)
      .setContentText(style.messages.lastOrNull()?.text)
      .setSubText(status)
      .setContentIntent(open)
      .addAction(replyAction(context, bot.path, copy.reply))
    if (open != null) builder.addAction(0, copy.open, open)
    // A mute is the way out of a chatty bot, so it sits on its messages, not on what needs the user.
    builder.addAction(0, copy.mute, muteAction(context, bot.path))
    if (alert) builder.setDefaults(Notification.DEFAULT_ALL) else builder.setSilent(true)
    manager(context).notify(tag(bot.path), 0, builder.build())
  }

  private fun replyAction(context: Context, path: String, label: String): NotificationCompat.Action {
    // The path is the intent's data, so every bot gets its own PendingIntent.
    val intent = Intent(context, T3BotReplyReceiver::class.java)
      .setData(Uri.Builder().scheme("t3-bot-reply").path(path).build())
    // RemoteInput writes the typed text into the intent, so it has to stay mutable.
    val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
    val pending = PendingIntent.getBroadcast(
      context,
      path.hashCode(),
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or mutable,
    )
    return NotificationCompat.Action.Builder(0, label, pending)
      .addRemoteInput(RemoteInput.Builder(REPLY_KEY).setLabel(label).build())
      .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
      .setShowsUserInterface(false)
      .build()
  }

  private fun muteAction(context: Context, path: String): PendingIntent {
    val intent = Intent(context, T3BotMuteReceiver::class.java)
      .setData(Uri.Builder().scheme("t3-bot-mute").path(path).build())
    return PendingIntent.getBroadcast(
      context,
      path.hashCode(),
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
  }

  /** Opens `route` in the app the way a notification tap does. */
  fun openApp(context: Context, route: String): PendingIntent? {
    val intent = context.packageManager.getLaunchIntentForPackage(context.packageName)
      ?: return null
    intent.setAction(Intent.ACTION_VIEW).setData(Uri.parse("t3nitro:/$route"))
      .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
    return PendingIntent.getActivity(
      context,
      route.hashCode(),
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
  }

  private fun addUnread(context: Context, path: String) {
    val bots = storedBots(context)
    bots.objects().filter { it.optString("path") == path }
      .forEach { it.put("unread", it.optInt("unread") + 1) }
    saveBots(context, bots)
    T3AndroidWidgetStore.refreshWidget(context, WIDGET_KIND)
  }

  private fun actions(context: Context): JSONObject {
    val stored = runCatching { prefs(context).getString("actions", null)?.let(::JSONObject) }
      .getOrNull() ?: JSONObject()
    for (kind in listOf(REPLIES, MUTES)) {
      if (stored.optJSONArray(kind) == null) stored.put(kind, JSONArray())
    }
    return stored
  }

  private fun addAction(context: Context, kind: String, action: JSONObject) {
    val actions = actions(context)
    actions.getJSONArray(kind).put(action)
    prefs(context).edit().putString("actions", actions.toString()).apply()
  }

  private fun removeAction(context: Context, kind: String, id: String): JSONObject? {
    val actions = actions(context)
    val (removed, kept) = actions.getJSONArray(kind).objects()
      .partition { it.optString("id") == id }
    actions.put(kind, JSONArray(kept))
    prefs(context).edit().putString("actions", actions.toString()).apply()
    return removed.firstOrNull()
  }

  /** Replies and mutes no server has yet, oldest first. */
  @Synchronized
  internal fun actionsJson(context: Context): String = actions(context).toString()

  internal fun setActionListener(listener: Callback<() -> Unit>?) {
    actionListener = listener
  }

  /**
   * Keeps the typed text until JS has sent it and shows it in the conversation, which also ends
   * the action's spinner.
   */
  @Synchronized
  internal fun receiveReply(
    context: Context,
    path: String,
    text: String,
    hold: () -> BroadcastReceiver.PendingResult,
  ) {
    val bot = forPath(context, path)
    val ids = ids(path)
    if (bot == null) {
      // A bot this phone no longer knows: still answer the action.
      manager(context).cancel(tag(path), 0)
    } else if (text.isEmpty() || ids == null) {
      repost(context, bot, null, null)
    } else {
      val id = UUID.randomUUID().toString()
      addAction(
        context,
        REPLIES,
        JSONObject()
          .put("id", id)
          .put("commandId", UUID.randomUUID().toString())
          .put("environmentId", ids.first)
          .put("threadId", ids.second)
          .put("path", path)
          .put("text", text),
      )
      val jsRuns = jsRuns()
      repost(context, bot, text, if (jsRuns) null else copy(context).notSent)
      if (jsRuns) handToJs(context, id, hold())
    }
  }

  /**
   * Mutes the bot here at once and keeps the mute until JS has told the server, which owns it.
   * Its conversation goes away; what needs the user still notifies.
   */
  @Synchronized
  internal fun receiveMute(
    context: Context,
    path: String,
    hold: () -> BroadcastReceiver.PendingResult,
  ) {
    manager(context).cancel(tag(path), 0)
    val ids = ids(path) ?: return
    val id = UUID.randomUUID().toString()
    addAction(
      context,
      MUTES,
      JSONObject()
        .put("id", id)
        .put("environmentId", ids.first)
        .put("threadId", ids.second)
        .put("path", path),
    )
    saveBots(context, storedBots(context))
    if (jsRuns()) handToJs(context, id, hold())
  }

  private fun ids(path: String): Pair<String, String>? {
    val parts = path.split('/').map { Uri.decode(it) }
    val valid = parts.size == 4 && parts[1] == "threads" && parts[2].isNotEmpty()
    return if (valid && parts[3].isNotEmpty()) parts[2] to parts[3] else null
  }

  // The listener outlives the runtime it belongs to when the app's activity is destroyed.
  private fun jsRuns() =
    actionListener != null && runCatching { AndroidHost.activity }.isSuccess

  /** Asks JS to send what waits, keeping the process awake until it has or the time is up. */
  private fun handToJs(context: Context, id: String, hold: BroadcastReceiver.PendingResult) {
    holds[id] = hold
    mainHandler.postDelayed({ stopHolding(context, id) }, HOLD_MS)
    actionListener?.callAndForget()
  }

  /** JS keeps trying while it runs, so a reply still waiting now is late, not lost. */
  @Synchronized
  private fun stopHolding(context: Context, id: String) {
    val hold = holds.remove(id) ?: return
    val reply = actions(context).getJSONArray(REPLIES).objects()
      .firstOrNull { it.optString("id") == id }
    if (reply != null) note(context, reply.optString("path"), copy(context).notSent)
    hold.finish()
  }

  @Synchronized
  internal fun finishReply(context: Context, id: String, sent: Boolean) {
    val reply = removeAction(context, REPLIES, id)
    if (reply != null) {
      note(context, reply.optString("path"), if (sent) null else copy(context).failed)
    }
    holds.remove(id)?.finish()
  }

  @Synchronized
  internal fun finishMute(context: Context, id: String) {
    removeAction(context, MUTES, id)
    holds.remove(id)?.finish()
  }

  /**
   * Puts how a reply went under the bot's name, or takes it away. A conversation the user
   * dismissed stays dismissed: the chat shows what happened.
   */
  private fun note(context: Context, path: String, status: String?) {
    val bot = forPath(context, path) ?: return
    val shown = showing(context, path) ?: return
    val current = shown.extras.getCharSequence(Notification.EXTRA_SUB_TEXT)?.toString()
    if (current != status) repost(context, bot, null, status)
  }

  private fun repost(context: Context, bot: T3BotEntry, reply: String?, status: String?) {
    val style = conversation(context, bot)
    // A null person is the user.
    if (reply != null) style.addMessage(reply, System.currentTimeMillis(), null as Person?)
    post(context, bot, style, status, alert = false)
  }
}
