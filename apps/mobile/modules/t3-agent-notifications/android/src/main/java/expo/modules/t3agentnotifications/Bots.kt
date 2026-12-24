package expo.modules.t3agentnotifications

import android.app.KeyguardManager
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
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.service.notification.StatusBarNotification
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
  val locked = json.text("locked", "Unlock your phone first")
  val empty = json.text("empty", "No bots yet")
  val create = json.text("create", "Create a bot")
}

internal fun JSONObject?.text(key: String, fallback: String) =
  this?.optString(key)?.takeIf { it.isNotBlank() } ?: fallback

private fun JSONArray.objects() = (0 until length()).mapNotNull { optJSONObject(it) }

/** Something the user can answer from a notification, as `botAskAlert` in JS makes it. */
private class BotAsk(val json: JSONObject) {
  val id: String = json.optString("id")

  /** The thread that asks. */
  val path: String = json.optString("path")

  /** Run again, on the bot's own conversation; anything else asks something and has its own. */
  val isRetry = json.optString("kind") == "retry"
  val isApproval = json.optString("kind") == "approval"

  /** Its "needs your OK" card. */
  val isCard = json.optString("kind") == "card"

  /** A question that also takes the user's own words. */
  val takesWords = json.optJSONObject("ask")?.optBoolean("freeText") == true
  val text: String = json.optString("text")
  val actions = json.optJSONArray("actions")?.objects().orEmpty()
  private val at = json.optLong("at")
  private val alert = json.optString("alert")

  /** Whether an alert is about this one, not an older one in the same place. The relay cuts long texts. */
  fun isIn(text: String, alertAt: Long): Boolean {
    val cut = text.endsWith("...") || text.endsWith("…")
    val same = if (cut) alert.startsWith(text.trimEnd('.', '…').trimEnd()) else alert == text
    // Two failures often read the same.
    return same && (!isRetry || alertAt - at < SAME_FAILURE_MS)
  }

  private companion object {
    const val SAME_FAILURE_MS = 2 * 60_000L
  }
}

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

class BotAnswerReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    Bots.receiveAnswer(context, intent)
  }
}

/**
 * Runs the JS task that sends replies, mutes and answers, and finds the buttons for an alert that
 * lacks them, starting JS if the app was killed.
 */
class BotReplyTaskService : HeadlessJsTaskService() {
  override fun getTaskConfig(intent: Intent?): HeadlessJsTaskConfig? {
    val data = Arguments.createMap()
    intent?.getStringExtra(Bots.ALERT_PATH)?.let { data.putString(Bots.ALERT_PATH, it) }
    return HeadlessJsTaskConfig(Bots.REPLY_TASK, data, 60_000, true)
  }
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
  // Its own chat can wait on a card and on a request at once.
  private const val CARD_TAG = "t3-bot:card:"
  internal const val REPLY_KEY = "t3-bot-reply"
  // Registered in JS by androidBots.ts.
  internal const val REPLY_TASK = "T3BotReply"
  internal const val ALERT_PATH = "alertPath"
  private const val STORE = "t3-bots"
  private const val EXTRA_BOT = "bot"
  private const val EXTRA_ASK = "ask"
  private const val EXTRA_ACTION = "action"
  // On a notification: the id of the ask its buttons answer, empty while that is not known.
  private const val SHOWN_ASK = "t3.ask"
  // On a notification: the answer given on it.
  private const val SHOWN_ANSWER = "t3.answer"
  // A request the app heard of longer ago may be answered by now, and an alert be about the next.
  private const val FRESH_MS = 2 * 60_000L
  // How long an answered request stays, with nothing left to do on it.
  private const val SENT_MS = 30_000L
  // Longer than Android shows a banner, which cuts a command short right above its buttons.
  private const val BANNER_MS = 8_000L
  // `botNotificationReason` starts with it, in English on every server.
  private const val NEEDS_YOU = "Needs you: "
  private const val MESSAGES_KEPT = 6

  // RemoteInput writes the typed text into the intent, so it has to stay mutable.
  private val TAKES_TEXT = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0

  private val mainHandler = Handler(Looper.getMainLooper())

  private fun prefs(context: Context) =
    context.getSharedPreferences(STORE, Context.MODE_PRIVATE)

  private fun manager(context: Context) =
    context.getSystemService(NotificationManager::class.java)

  @Synchronized
  fun publish(context: Context, json: String) {
    val published = JSONObject(json)
    val bots = published.optJSONArray("bots") ?: JSONArray()
    // JS leaves out what a bot asks while its machine is out of reach.
    val before = storedBots(context)?.objects().orEmpty().associateBy { it.optString("path") }
    for (bot in bots.objects()) {
      if (bot.has("asks")) {
        bot.put("askedAt", System.currentTimeMillis())
      } else {
        val known = before[bot.optString("path")]
        bot.put("asks", known?.opt("asks")).put("askedAt", known?.opt("askedAt"))
      }
    }
    prefs(context).edit()
      .putString("bots", bots.toString())
      .putString("copy", published.optJSONObject("copy")?.toString())
      .putString("scheme", published.optString("scheme").ifBlank { "t3code" })
      .apply()
    syncAsks(context)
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

  private fun asksAreFresh(context: Context, bot: BotEntry): Boolean {
    val stored = storedBots(context)?.objects().orEmpty()
      .firstOrNull { it.optString("path") == bot.path }
    return System.currentTimeMillis() - (stored?.optLong("askedAt") ?: 0L) < FRESH_MS
  }

  private fun asks(context: Context, bot: BotEntry): List<BotAsk> =
    storedBots(context)?.objects()?.firstOrNull { it.optString("path") == bot.path }
      ?.optJSONArray("asks")?.objects().orEmpty().map(::BotAsk)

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
    // Alert bodies read "<status>: <text>". What the bot said, or why its run matters, is the
    // message; a request in its chat shows what it needs.
    val phase = ActivityPhase.forStatus(body.substringBefore(": ", ""))
    val finished = phase?.finished == true
    val text = when {
      finished -> body.substringAfter(": ")
      phase != null -> AgentNotifications.copy(context).heading(phase)
      else -> body
    }
    // The server words what the bot itself asks as a finished run that says who it needs.
    val asksUser = path != bot.path || (finished && text.startsWith(NEEDS_YOU))
    // An approval or question in its own chat comes as the chat's status, with no text to match.
    val ownRequest = path == bot.path && phase?.needsUser == true
    val needsYou = asksUser || ownRequest
    val isCard = needsYou && path == bot.path && !ownRequest
    // A mute never silences what needs the user.
    if (!needsYou && bot.muted) return null
    channel(context)
    val answerable = needsYou || phase == ActivityPhase.FAILED
    val askId = if (answerable) "" else null
    val ask = asks(context, bot).takeIf { answerable && asksAreFresh(context, bot) }?.firstOrNull {
      it.path == path && it.isRetry != needsYou && it.isCard == isCard &&
        (ownRequest || it.isIn(text, at))
    }
    if (needsYou) {
      val later = ask?.isApproval == true
      val buttons = ask.takeUnless { later }
      postNeedsYou(context, bot, path, isCard, ask?.text ?: text, buttons, askId, alert = true)
      if (later) syncAsksAfterBanner(context)
    } else {
      val style = conversation(context, bot)
      style.addMessage(ask?.text ?: text, at, botPerson(bot, still(context, bot.petKey)))
      post(context, bot, style, null, alert = true, ask = ask, askId = askId)
      addUnread(context, bot.path)
    }
    // JS asks the bot's server what waits now: for the buttons, or as no text confirms the request.
    if (answerable && (ask == null || ownRequest)) startReplyTask(context, alertPath = path)
    return if (needsYou) NEEDS_YOU_CHANNEL else CHANNEL
  }

  /**
   * One notification per waiting thread, so answering one leaves the others. `answer` is what the
   * user tapped or typed, with the id it is sent under. `askId` is "" where buttons may follow.
   */
  private fun postNeedsYou(
    context: Context,
    bot: BotEntry,
    path: String,
    isCard: Boolean,
    text: String,
    ask: BotAsk?,
    askId: String? = null,
    answer: Pair<String, String>? = null,
    status: String? = null,
    sent: Boolean = false,
    alert: Boolean = false
  ) {
    val pet = still(context, bot.petKey)
    val now = System.currentTimeMillis()
    val style = NotificationCompat.MessagingStyle(user(context))
      .addMessage(text, now, botPerson(bot, pet))
    if (answer != null) style.addMessage(answer.second, now, null as Person?)
    val open = openApp(context, scheme(context), path)
    val builder = base(context, NEEDS_YOU_CHANNEL, bot, pet)
      .setStyle(style)
      .setContentText(answer?.second ?: text)
      .setSubText(status)
      .setContentIntent(open)
      .addExtras(shownAsk(ask?.id ?: askId, answer?.first))
    val buttons = ask?.let { answerActions(context, bot, it) }.orEmpty()
    buttons.forEach(builder::addAction)
    // Android shows three; a tap on the notification opens it too.
    if (open != null && buttons.size < 3) builder.addAction(0, copy(context).open, open)
    if (sent) builder.setTimeoutAfter(SENT_MS)
    if (alert) builder.setDefaults(Notification.DEFAULT_ALL) else builder.setSilent(true)
    manager(context).notify(needsYouTag(path, isCard), 0, builder.build())
  }

  private fun shownAsk(ask: String?, answer: String?) = Bundle().apply {
    if (ask != null) putString(SHOWN_ASK, ask)
    if (answer != null) putString(SHOWN_ANSWER, answer)
  }

  private fun answerActions(
    context: Context,
    bot: BotEntry,
    ask: BotAsk
  ): List<NotificationCompat.Action> {
    val buttons = ask.actions.take(3).mapIndexed { index, action ->
      answerAction(context, bot, ask, action.optString("label"), index)
    }
    // Android shows three, and a choice left out would look like there is none.
    if (!ask.takesWords || buttons.size == 3) return buttons
    return buttons + answerAction(context, bot, ask, copy(context).reply, null)
  }

  /** `index` is the button's place in the ask; null takes the user's own words. */
  private fun answerAction(
    context: Context,
    bot: BotEntry,
    ask: BotAsk,
    label: String,
    index: Int?
  ): NotificationCompat.Action {
    // Its own data gives every button its own PendingIntent.
    val data = Uri.Builder().scheme("t3-bot-answer").path(ask.path)
      .appendPath(ask.id).appendPath("${index ?: "words"}").build()
    val intent = Intent(context, BotAnswerReceiver::class.java).setData(data)
      .putExtra(EXTRA_BOT, bot.path)
      .putExtra(EXTRA_ASK, ask.json.toString())
      .putExtra(EXTRA_ACTION, index ?: -1)
    val pending = PendingIntent.getBroadcast(
      context,
      data.hashCode(),
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or
        (if (index == null) TAKES_TEXT else PendingIntent.FLAG_IMMUTABLE)
    )
    val builder = NotificationCompat.Action.Builder(0, label, pending)
      .setAuthenticationRequired(true)
      .setShowsUserInterface(false)
    if (index == null) {
      builder.addRemoteInput(RemoteInput.Builder(REPLY_KEY).setLabel(label).build())
        .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
    }
    return builder.build()
  }

  /** Shows an ask with its buttons, or with the answer the user gave. Never makes a sound. */
  private fun postAsk(
    context: Context,
    bot: BotEntry,
    ask: BotAsk,
    answer: Pair<String, String>? = null,
    status: String? = null,
    sent: Boolean = false
  ) {
    val open = ask.takeIf { answer == null }
    if (ask.isRetry) {
      val style = conversation(context, bot)
      if (answer != null) {
        style.addMessage(answer.second, System.currentTimeMillis(), null as Person?)
      }
      post(context, bot, style, status, alert = false, ask = open, answerId = answer?.first)
    } else {
      postNeedsYou(
        context, bot, ask.path, ask.isCard, ask.text, open, answer = answer, status = status,
        sent = sent
      )
    }
  }

  /**
   * Gives notifications the buttons that were not known when they were posted, and takes away what
   * was answered elsewhere.
   */
  @Synchronized
  private fun syncAsks(context: Context) {
    val shown = manager(context).activeNotifications
      .filter { it.notification.extras.getString(SHOWN_ASK) != null }
    if (shown.isEmpty()) return
    val known = storedBots(context)?.objects().orEmpty()
      .filter { it.has("asks") }.map { it.optString("path") }
    for (bot in entries(context).filter { it.path in known }) {
      val asks = asks(context, bot)
      for (notification in shown.filter { it.notification.group == tag(bot.path) }) {
        syncAsk(context, bot, asks, notification)
      }
    }
  }

  private fun syncAsk(
    context: Context,
    bot: BotEntry,
    asks: List<BotAsk>,
    shown: StatusBarNotification
  ) {
    val shownId = shown.notification.extras.getString(SHOWN_ASK)
    val ask = asks.firstOrNull { askTag(bot, it) == shown.tag }
    val inBanner = System.currentTimeMillis() - shown.postTime < BANNER_MS
    when {
      ask?.id == shownId -> Unit
      shownId == "" && (ask == null || !asksAreFresh(context, bot)) -> Unit
      ask == null && shown.tag == tag(bot.path) -> repost(context, bot, null, null)
      ask == null -> manager(context).cancel(shown.tag, shown.id)
      ask.isApproval && inBanner -> syncAsksAfterBanner(context)
      else -> postAsk(context, bot, ask)
    }
  }

  private fun syncAsksAfterBanner(context: Context) {
    mainHandler.postDelayed({ syncAsks(context) }, BANNER_MS + 500)
  }

  /** The user opened this chat, so what its notifications say is on the screen. */
  internal fun clearShown(context: Context, path: String) {
    manager(context).cancel(tag(path), 0)
    manager(context).cancel(needsYouTag(path, isCard = false), 0)
    manager(context).cancel(needsYouTag(path, isCard = true), 0)
  }

  private fun base(context: Context, channel: String, bot: BotEntry, pet: Bitmap?) =
    NotificationCompat.Builder(context, channel)
      .setSmallIcon(R.drawable.agent_activity_mark)
      .setContentTitle(bot.name)
      .setLargeIcon(pet)
      .setCategory(NotificationCompat.CATEGORY_MESSAGE)
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      .setGroup(tag(bot.path))
      .setAutoCancel(true)

  private fun showing(context: Context, tag: String) =
    manager(context).activeNotifications.firstOrNull { it.tag == tag }?.notification

  private fun user(context: Context) =
    Person.Builder().setName(copy(context).you).setKey("t3-you").build()

  private fun conversation(context: Context, bot: BotEntry): NotificationCompat.MessagingStyle =
    showing(context, tag(bot.path))
      ?.let { NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(it) }
      ?: NotificationCompat.MessagingStyle(user(context))

  private fun botPerson(bot: BotEntry, pet: Bitmap?) = Person.Builder()
    .setName(bot.name)
    .setKey(bot.path)
    .setBot(true)
    .apply { if (pet != null) setIcon(IconCompat.createWithBitmap(pet)) }
    .build()

  private fun tag(path: String) = "$TAG$path"

  private fun needsYouTag(path: String, isCard: Boolean) =
    if (isCard) "$CARD_TAG$path" else "$NEEDS_YOU_TAG$path"

  private fun askTag(bot: BotEntry, ask: BotAsk) =
    if (ask.isRetry) tag(bot.path) else needsYouTag(ask.path, ask.isCard)

  private fun post(
    context: Context,
    bot: BotEntry,
    style: NotificationCompat.MessagingStyle,
    status: String?,
    alert: Boolean,
    ask: BotAsk? = null,
    askId: String? = null,
    answerId: String? = null
  ) {
    while (style.messages.size > MESSAGES_KEPT) style.messages.removeAt(0)
    val copy = copy(context)
    val open = openApp(context, scheme(context), bot.path)
    val builder = base(context, CHANNEL, bot, still(context, bot.petKey))
      .setStyle(style)
      .setContentText(style.messages.lastOrNull()?.text)
      .setSubText(status)
      .setContentIntent(open)
      .addExtras(shownAsk(ask?.id ?: askId, answerId))
    val buttons = ask?.let { answerActions(context, bot, it) }.orEmpty()
    buttons.forEach(builder::addAction)
    builder.addAction(replyAction(context, bot.path))
    // Android shows three; a tap on the notification opens it too.
    if (open != null && buttons.isEmpty()) builder.addAction(0, copy.open, open)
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
    val pending = PendingIntent.getBroadcast(
      context,
      path.hashCode(),
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or TAKES_TEXT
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

  private fun startReplyTask(context: Context, alertPath: String? = null): Boolean = try {
    // A notification action or an urgent push puts the app on Android's allowlist for starting a service.
    context.startService(
      Intent(context, BotReplyTaskService::class.java).putExtra(ALERT_PATH, alertPath)
    )
    HeadlessJsTaskService.acquireWakeLockNow(context)
    true
  } catch (_: IllegalStateException) {
    false
  } catch (_: SecurityException) {
    false
  }

  private fun pendingAnswers(context: Context) =
    runCatching { JSONArray(prefs(context).getString("answers", null) ?: "[]") }.getOrNull()
      ?: JSONArray()

  /** Answers JS has not sent yet, oldest first. */
  @Synchronized
  fun pendingAnswersJson(context: Context): String = pendingAnswers(context).toString()

  /** Keeps what was tapped or typed until JS has sent it, and shows it in place of the buttons. */
  @Synchronized
  internal fun receiveAnswer(context: Context, intent: Intent) {
    val bot = forPath(context, intent.getStringExtra(EXTRA_BOT)) ?: return
    val ask = BotAsk(JSONObject(intent.getStringExtra(EXTRA_ASK) ?: return))
    val action = ask.actions.getOrNull(intent.getIntExtra(EXTRA_ACTION, -1))
    val typed = RemoteInput.getResultsFromIntent(intent)
      ?.getCharSequence(REPLY_KEY)?.toString()?.trim().orEmpty()
    // Posting it again ends the action's spinner.
    if (action == null && typed.isEmpty()) return postAsk(context, bot, ask)
    // Android 12 asks for the unlock itself, from `setAuthenticationRequired`.
    if (context.getSystemService(KeyguardManager::class.java).isDeviceLocked) {
      postAsk(context, bot, ask, status = copy(context).locked)
      return
    }
    val pending = pendingAnswers(context)
    if (pending.objects().any { BotAsk(it.getJSONObject("alert")).id == ask.id }) return
    val id = UUID.randomUUID().toString()
    val label = action?.optString("label") ?: typed
    // Typed words go to the bot's chat when the question does not take them.
    val chat = ids(bot.path)?.takeIf { action == null }
    pending.put(
      JSONObject()
        .put("id", id)
        .put("ask", ask.json.opt("ask"))
        .put("answer", action?.opt("answer") ?: JSONObject().put("choice", typed))
        .put("chat", chat?.let { JSONObject().put("environmentId", it.first).put("threadId", it.second) })
        .put("alert", ask.json)
        .put("label", label)
        .put("bot", bot.path)
    )
    prefs(context).edit().putString("answers", pending.toString()).apply()
    val started = startReplyTask(context)
    postAsk(context, bot, ask, id to label, if (started) null else copy(context).notSent)
  }

  /**
   * Shows how an answer went. One that failed gets its buttons back while the request waits. A
   * notification the user dismissed, or a newer one, stays as it is.
   */
  @Synchronized
  fun answerDone(context: Context, id: String, sent: Boolean) {
    val (done, waiting) = pendingAnswers(context).objects().partition { it.optString("id") == id }
    prefs(context).edit().putString("answers", JSONArray(waiting).toString()).apply()
    val answer = done.firstOrNull() ?: return
    val bot = forPath(context, answer.optString("bot")) ?: return
    val ask = BotAsk(answer.getJSONObject("alert"))
    val tag = askTag(bot, ask)
    if (showing(context, tag)?.extras?.getString(SHOWN_ANSWER) != id) return
    val status = if (sent) null else copy(context).failed
    when {
      !sent && asks(context, bot).any { it.id == ask.id } ->
        postAsk(context, bot, ask, status = status)
      ask.isRetry ->
        post(context, bot, conversation(context, bot), status, alert = false, answerId = id)
      sent -> postAsk(context, bot, ask, id to answer.optString("label"), sent = true)
      else -> manager(context).cancel(tag, 0)
    }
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
    if (bot != null && showing(context, tag(path)) != null && status != "sent") {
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
