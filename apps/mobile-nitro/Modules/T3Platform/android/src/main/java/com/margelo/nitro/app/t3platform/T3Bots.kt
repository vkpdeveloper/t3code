package com.margelo.nitro.app.t3platform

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
  internal val locked = json.text("locked", "Unlock your phone first")
  val empty = json.text("empty", "No bots yet")
  val create = json.text("create", "Create a bot")
  private val headings = json?.optJSONObject("headings")

  /** JS keys these by the English status the relay puts before an alert's text. */
  internal fun heading(phase: ActivityPhase) = headings.text(phase.status, phase.heading)
}

private fun JSONObject?.text(key: String, fallback: String) =
  this?.optString(key)?.takeIf { it.isNotBlank() } ?: fallback

private fun JSONArray.objects() = (0 until length()).mapNotNull { optJSONObject(it) }

/** Something the user can answer from a notification, as `botAskAlert` in JS makes it. */
private class T3BotAsk(val json: JSONObject) {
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

class T3BotAnswerReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    T3Bots.receiveAnswer(context.applicationContext, intent) { goAsync() }
  }
}

/**
 * The bots the app last published, so pushes, replies and the home screen widget know them while
 * JS is not running. Nitro UI runs JS only while the app's activity exists, with nothing like
 * React Native's headless task, so what the user does without it waits here for the next launch.
 */
object T3Bots {
  /** What the bot says. */
  internal const val CHANNEL = "bots"
  /** A request in its chat, or a session it watches that waits on the user. */
  internal const val NEEDS_YOU_CHANNEL = "bots-needs-you"
  internal const val TAG = "t3-bot:"
  // Starts with TAG, so signing out clears these with the conversations.
  private const val NEEDS_YOU_TAG = "t3-bot:needs:"
  // Its own chat can wait on a card and on a request at once.
  private const val CARD_TAG = "t3-bot:card:"
  internal const val REPLY_KEY = "t3-bot-reply"
  internal const val WIDGET_KIND = "Bots"
  private const val STORE = "t3-bots"
  private const val REPLIES = "replies"
  private const val MUTES = "mutes"
  private const val ANSWERS = "answers"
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
  // Android stops a receiver that has not finished after 10 seconds.
  private const val HOLD_MS = 8_000L

  // RemoteInput writes the typed text into the intent, so it has to stay mutable.
  private val TAKES_TEXT = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0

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
    // JS leaves out what a bot asks while its machine is out of reach.
    val before = storedBots(context).objects().associateBy { it.optString("path") }
    for (bot in bots.objects()) {
      if (bot.has("asks")) {
        bot.put("askedAt", System.currentTimeMillis())
      } else {
        val known = before[bot.optString("path")]
        bot.put("asks", known?.opt("asks")).put("askedAt", known?.opt("askedAt"))
      }
    }
    saveBots(context, bots)
    syncAsks(context)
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

  private fun asksAreFresh(context: Context, bot: T3BotEntry): Boolean {
    val stored = storedBots(context).objects()
      .firstOrNull { it.optString("path") == bot.path }
    return System.currentTimeMillis() - (stored?.optLong("askedAt") ?: 0L) < FRESH_MS
  }

  private fun asks(context: Context, bot: T3BotEntry): List<T3BotAsk> =
    storedBots(context).objects().firstOrNull { it.optString("path") == bot.path }
      ?.optJSONArray("asks")?.objects().orEmpty().map(::T3BotAsk)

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
    // Alert bodies read "<status>: <text>". What the bot said, or why its run matters, is the
    // message; a request in its chat shows what it needs.
    val phase = ActivityPhase.forStatus(body.substringBefore(": ", ""))
    val finished = phase == ActivityPhase.COMPLETED || phase == ActivityPhase.FAILED
    val text = when {
      finished -> body.substringAfter(": ")
      phase != null -> copy(context).heading(phase)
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
    channels(context)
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
      // JS publishes what the bot asks once more, for an alert whose buttons are not known yet.
      if (ask == null && jsRuns()) actionListener?.callAndForget()
      return NEEDS_YOU_CHANNEL
    }
    val style = conversation(context, bot)
    style.addMessage(ask?.text ?: text, at, botPerson(bot, still(context, bot.petKey)))
    post(context, bot, style, null, alert = true, ask = ask, askId = askId)
    addUnread(context, bot.path)
    return CHANNEL
  }

  /**
   * One notification per waiting thread, so answering one leaves the others. `answer` is what the
   * user tapped or typed, with the id it is sent under. `askId` is "" where buttons may follow.
   */
  private fun postNeedsYou(
    context: Context,
    bot: T3BotEntry,
    path: String,
    isCard: Boolean,
    text: String,
    ask: T3BotAsk?,
    askId: String? = null,
    answer: Pair<String, String>? = null,
    status: String? = null,
    sent: Boolean = false,
    alert: Boolean = false,
  ) {
    val pet = still(context, bot.petKey)
    val now = System.currentTimeMillis()
    val style = NotificationCompat.MessagingStyle(user(context))
      .addMessage(text, now, botPerson(bot, pet))
    if (answer != null) style.addMessage(answer.second, now, null as Person?)
    val open = openApp(context, path)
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
    bot: T3BotEntry,
    ask: T3BotAsk,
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
    bot: T3BotEntry,
    ask: T3BotAsk,
    label: String,
    index: Int?,
  ): NotificationCompat.Action {
    // Its own data gives every button its own PendingIntent.
    val data = Uri.Builder().scheme("t3-bot-answer").path(ask.path)
      .appendPath(ask.id).appendPath("${index ?: "words"}").build()
    val intent = Intent(context, T3BotAnswerReceiver::class.java).setData(data)
      .putExtra(EXTRA_BOT, bot.path)
      .putExtra(EXTRA_ASK, ask.json.toString())
      .putExtra(EXTRA_ACTION, index ?: -1)
    val pending = PendingIntent.getBroadcast(
      context,
      data.hashCode(),
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or
        (if (index == null) TAKES_TEXT else PendingIntent.FLAG_IMMUTABLE),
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
    bot: T3BotEntry,
    ask: T3BotAsk,
    answer: Pair<String, String>? = null,
    status: String? = null,
    sent: Boolean = false,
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
        sent = sent,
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
    val known = storedBots(context).objects().filter { it.has("asks") }.map { it.optString("path") }
    for (bot in entries(context).filter { it.path in known }) {
      val asks = asks(context, bot)
      for (notification in shown.filter { it.notification.group == tag(bot.path) }) {
        syncAsk(context, bot, asks, notification)
      }
    }
  }

  private fun syncAsk(
    context: Context,
    bot: T3BotEntry,
    asks: List<T3BotAsk>,
    shown: StatusBarNotification,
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

  private fun showing(context: Context, tag: String) =
    manager(context).activeNotifications.firstOrNull { it.tag == tag }?.notification

  private fun conversation(context: Context, bot: T3BotEntry): NotificationCompat.MessagingStyle =
    showing(context, tag(bot.path))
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

  private fun needsYouTag(path: String, isCard: Boolean) =
    if (isCard) "$CARD_TAG$path" else "$NEEDS_YOU_TAG$path"

  private fun askTag(bot: T3BotEntry, ask: T3BotAsk) =
    if (ask.isRetry) tag(bot.path) else needsYouTag(ask.path, ask.isCard)

  private fun post(
    context: Context,
    bot: T3BotEntry,
    style: NotificationCompat.MessagingStyle,
    status: String?,
    alert: Boolean,
    ask: T3BotAsk? = null,
    askId: String? = null,
    answerId: String? = null,
  ) {
    while (style.messages.size > MESSAGES_KEPT) style.messages.removeAt(0)
    val copy = copy(context)
    val open = openApp(context, bot.path)
    val builder = base(context, CHANNEL, bot, still(context, bot.petKey))
      .setStyle(style)
      .setContentText(style.messages.lastOrNull()?.text)
      .setSubText(status)
      .setContentIntent(open)
      .addExtras(shownAsk(ask?.id ?: askId, answerId))
    val buttons = ask?.let { answerActions(context, bot, it) }.orEmpty()
    buttons.forEach(builder::addAction)
    builder.addAction(replyAction(context, bot.path, copy.reply))
    // Android shows three; a tap on the notification opens it too.
    if (open != null && buttons.isEmpty()) builder.addAction(0, copy.open, open)
    // A mute is the way out of a chatty bot, so it sits on its messages, not on what needs the user.
    builder.addAction(0, copy.mute, muteAction(context, bot.path))
    if (alert) builder.setDefaults(Notification.DEFAULT_ALL) else builder.setSilent(true)
    manager(context).notify(tag(bot.path), 0, builder.build())
  }

  private fun replyAction(context: Context, path: String, label: String): NotificationCompat.Action {
    // The path is the intent's data, so every bot gets its own PendingIntent.
    val intent = Intent(context, T3BotReplyReceiver::class.java)
      .setData(Uri.Builder().scheme("t3-bot-reply").path(path).build())
    val pending = PendingIntent.getBroadcast(
      context,
      path.hashCode(),
      intent,
      PendingIntent.FLAG_UPDATE_CURRENT or TAKES_TEXT,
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
    for (kind in listOf(REPLIES, MUTES, ANSWERS)) {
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

  /** What the user did that no server has yet, oldest first. */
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

  /** Keeps what was tapped or typed until JS has sent it, and shows it in place of the buttons. */
  @Synchronized
  internal fun receiveAnswer(
    context: Context,
    intent: Intent,
    hold: () -> BroadcastReceiver.PendingResult,
  ) {
    val bot = forPath(context, intent.getStringExtra(EXTRA_BOT)) ?: return
    val ask = T3BotAsk(JSONObject(intent.getStringExtra(EXTRA_ASK) ?: return))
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
    val answered = actions(context).getJSONArray(ANSWERS).objects()
      .any { T3BotAsk(it.getJSONObject("alert")).id == ask.id }
    if (answered) return
    val id = UUID.randomUUID().toString()
    val label = action?.optString("label") ?: typed
    // Typed words go to the bot's chat when the question does not take them.
    val chat = ids(bot.path)?.takeIf { action == null }
    addAction(
      context,
      ANSWERS,
      JSONObject()
        .put("id", id)
        .put("ask", ask.json.opt("ask"))
        .put("answer", action?.opt("answer") ?: JSONObject().put("choice", typed))
        .put("chat", chat?.let { JSONObject().put("environmentId", it.first).put("threadId", it.second) })
        .put("alert", ask.json)
        .put("label", label)
        .put("bot", bot.path),
    )
    val jsRuns = jsRuns()
    postAsk(context, bot, ask, id to label, if (jsRuns) null else copy(context).notSent)
    if (jsRuns) handToJs(context, id, hold())
  }

  /**
   * Shows how an answer went; null while it is still on its way. One that failed gets its buttons
   * back while the request waits. A notification the user dismissed, or a newer one, stays as it is.
   */
  private fun noteAnswer(context: Context, answer: JSONObject, sent: Boolean?) {
    val bot = forPath(context, answer.optString("bot")) ?: return
    val ask = T3BotAsk(answer.getJSONObject("alert"))
    val id = answer.optString("id")
    val tag = askTag(bot, ask)
    if (showing(context, tag)?.extras?.getString(SHOWN_ANSWER) != id) return
    val status = when (sent) {
      true -> null
      false -> copy(context).failed
      null -> copy(context).notSent
    }
    when {
      sent == false && asks(context, bot).any { it.id == ask.id } ->
        postAsk(context, bot, ask, status = status)
      ask.isRetry -> post(context, bot, conversation(context, bot), status, alert = false, answerId = id)
      sent == false -> manager(context).cancel(tag, 0)
      else -> postAsk(context, bot, ask, id to answer.optString("label"), status, sent == true)
    }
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

  /** JS keeps trying while it runs, so what still waits now is late, not lost. */
  @Synchronized
  private fun stopHolding(context: Context, id: String) {
    val hold = holds.remove(id) ?: return
    fun waiting(kind: String) = actions(context).getJSONArray(kind).objects()
      .firstOrNull { it.optString("id") == id }
    waiting(REPLIES)?.let { note(context, it.optString("path"), copy(context).notSent) }
    waiting(ANSWERS)?.let { noteAnswer(context, it, null) }
    hold.finish()
  }

  /** A reply, or an answer from a button. */
  @Synchronized
  internal fun finishReply(context: Context, id: String, sent: Boolean) {
    removeAction(context, ANSWERS, id)?.let { noteAnswer(context, it, sent) }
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
    val shown = showing(context, tag(path)) ?: return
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
