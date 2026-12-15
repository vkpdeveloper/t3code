package expo.modules.t3agentnotifications

import android.content.Context
import android.graphics.Typeface
import android.icu.text.PluralRules
import android.icu.util.ULocale
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.text.style.StyleSpan
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import org.json.JSONObject

internal data class ActivityRow(val status: String, val title: String, val project: String)

/**
 * [token] is the relay's `activity_phase` and [status] the label it puts on each row. The English
 * words show until JS publishes copy.
 */
internal enum class ActivityPhase(
  val token: String,
  val status: String,
  val heading: String,
  val chip: String,
  val color: Int
) {
  STARTING("starting", "Connecting", "Starting", "Working", R.color.agent_activity_working),
  RUNNING("running", "Working", "Working", "Working", R.color.agent_activity_working),
  APPROVAL(
    "waiting_for_approval",
    "Approval",
    "Approval needed",
    "Approve",
    R.color.agent_activity_attention
  ),
  INPUT("waiting_for_input", "Input", "Question for you", "Answer", R.color.agent_activity_input),
  STALE("stale", "Waiting", "Waiting for an update", "Waiting", R.color.agent_activity_waiting),
  COMPLETED("completed", "Done", "Finished", "Done", R.color.agent_activity_done),
  FAILED("failed", "Failed", "Failed", "Failed", R.color.agent_activity_failed);

  val needsUser get() = this == APPROVAL || this == INPUT
  val finished get() = this == COMPLETED || this == FAILED

  companion object {
    fun forStatus(status: String) = entries.firstOrNull { it.status == status }
  }
}

/** Copy comes from JS so it follows the app language; English until the app first publishes. */
internal class AgentActivityCopy(json: JSONObject?) {
  private val statuses = json?.optJSONObject("statuses")
  private val chips = json?.optJSONObject("chips")
  private val headings = json?.optJSONObject("headings")
  private val counts = json?.optJSONObject("counts")
  private val plurals = PluralRules.forLocale(ULocale.forLanguageTag(json.text("locale", "en")))
  val alertChannel = json.text("alertChannel", "Agent alerts")
  val activityChannel = json.text("activityChannel", "Ongoing agent activity")
  val title = json.text("title", "Agent activity")
  val active = json.text("active", "Active")
  val open = json.text("open", "Open")
  val dismiss = json.text("dismiss", "Dismiss")
  val allFinished = json.text("allFinished", "All finished")

  fun status(phase: ActivityPhase) = statuses.text(phase.token, phase.status)
  fun chip(phase: ActivityPhase) = chips.text(phase.token, phase.chip)
  fun heading(phase: ActivityPhase) = headings.text(phase.token, phase.heading)

  /** Alert bodies for one thread read "<status>: <project>", with the relay's English status. */
  fun alertBody(body: String): String {
    val phase = ActivityPhase.forStatus(body.substringBefore(": ", "")) ?: return body
    return status(phase) + body.removePrefix(phase.status)
  }

  fun needYou(count: Int) = counted("needYou", count, "{count} needs you", "{count} need you")
  fun working(count: Int) = counted("working", count, "{count} working")
  fun failed(count: Int) = counted("failed", count, "{count} failed")
  fun finishedFailed(count: Int) = counted("finishedFailed", count, "Finished, {count} failed")
  fun activeCount(count: Int) = counted("active", count, "{count} active")
  fun threads(count: Int) = counted("threads", count, "{count} thread", "{count} threads")

  /** The Live Update chip has room for one digit. */
  fun live(count: Int) =
    counted("live", count.coerceAtMost(9), "{count} live", shown = if (count > 9) "9+" else null)

  /** JS sends a form per plural category of its language, `{count}` marking the number. */
  private fun counted(
    key: String,
    count: Int,
    one: String,
    other: String = one,
    shown: String? = null
  ): String {
    val forms = counts?.optJSONObject(key)
    val category = plurals.select(count.toDouble())
    val english = if (category == "one") one else other
    return forms.text(category, forms.text("other", english))
      .replace("{count}", shown ?: count.toString())
  }
}

/** The relay orders rows and their deep link together; never reorder them in the client. */
internal fun activityRows(data: Map<String, String>) = (0..4).mapNotNull {
  val parts = data["activity_line_$it"]?.split('\t', limit = 3) ?: return@mapNotNull null
  if (parts.size != 3 || parts[1].isBlank()) {
    null
  } else {
    ActivityRow(parts[0].take(40), parts[1].take(120), parts[2].take(120))
  }
}

internal fun activityPhase(data: Map<String, String>, rows: List<ActivityRow>): ActivityPhase? =
  ActivityPhase.entries.firstOrNull { it.token == data["activity_phase"] }
    ?: rows.firstOrNull()?.let { ActivityPhase.forStatus(it.status) }

internal class ActivityPresentation(
  data: Map<String, String>,
  private val active: Boolean,
  private val copy: AgentActivityCopy
) {
  private val rows = activityRows(data)
  private val hero = rows.firstOrNull()
  val phase = activityPhase(data, rows)
  private val activeCount = data["activity_active_count"]?.toIntOrNull()?.coerceAtLeast(0)
    ?: rows.count { ActivityPhase.forStatus(it.status)?.finished != true }
  private val attentionCount = data["activity_attention_count"]?.toIntOrNull()?.coerceAtLeast(0)
    ?: rows.count { ActivityPhase.forStatus(it.status)?.needsUser == true }
  private val failedCount = rows.count { it.status == ActivityPhase.FAILED.status }
  val threadCount =
    activeCount + rows.count { ActivityPhase.forStatus(it.status)?.finished == true }
  private val singleProject = rows.map { it.project }.distinct().size == 1
  private val legacyBody = (0..4).mapNotNull { data["activity_line_$it"]?.take(300) }
    .takeIf { it.isNotEmpty() }?.joinToString("\n")
    ?: data["activity_body"].orEmpty().take(240)

  val summary = when {
    hero == null -> data["activity_title"]?.takeIf { it.isNotBlank() }?.take(120) ?: copy.title
    rows.size == 1 -> hero.title
    attentionCount > 0 -> copy.needYou(attentionCount)
    activeCount > 0 && failedCount > 0 -> copy.failed(failedCount)
    activeCount > 0 -> copy.working(activeCount)
    failedCount > 0 -> copy.finishedFailed(failedCount)
    else -> copy.allFinished
  }

  val chip = when {
    !active -> copy.chip(
      if (phase == ActivityPhase.FAILED) ActivityPhase.FAILED else ActivityPhase.COMPLETED
    )
    phase == null -> data["activity_chip"]?.takeIf { it.isNotBlank() }?.take(7) ?: copy.active
    phase == ActivityPhase.RUNNING && activeCount > 1 -> copy.live(activeCount)
    else -> copy.chip(phase)
  }

  /** A request is answered from the card; anything else opens the thread. */
  val action = when {
    !active -> null
    phase != null && phase.needsUser -> copy.chip(phase)
    else -> copy.open
  }

  fun applyTo(builder: NotificationCompat.Builder, context: Context) {
    val tint = phase?.let { ContextCompat.getColor(context, it.color) }
    if (tint != null) builder.setColor(tint)
    // Tint the summary only when it names an outcome or a request; a plain
    // "3 working" stays neutral so the accent keeps meaning something.
    val tintedSummary = tint != null && rows.size > 1 && phase != ActivityPhase.RUNNING &&
      phase != ActivityPhase.STARTING
    builder.setContentTitle(if (tintedSummary) tinted(summary, tint!!) else summary)
    if (rows.size > 1) {
      builder.setSubText(
        listOfNotNull(
          hero!!.project.takeIf { singleProject && it.isNotBlank() },
          if (activeCount > 0) copy.activeCount(activeCount) else copy.threads(threadCount)
        ).joinToString(" · ")
      )
    }
    val body = body(context)
    val lineBreak = body.indexOf('\n')
    val firstLine = if (lineBreak >= 0) body.subSequence(0, lineBreak) else body
    builder.setContentText(firstLine).setStyle(NotificationCompat.BigTextStyle().bigText(body))
    // Thread update timestamps can change while an approval remains pending.
    // Leave the timer hidden until the payload has a stable phase-entry timestamp.
    builder.setShowWhen(false).setUsesChronometer(false)
  }

  private fun body(context: Context): CharSequence = when {
    hero == null -> legacyBody
    rows.size == 1 -> statusLine(context, hero.copy(title = hero.project), "")
    else -> SpannableStringBuilder().apply {
      rows.forEachIndexed { index, row ->
        if (index > 0) append("\n")
        append(statusLine(context, row, row.project.takeUnless { singleProject }.orEmpty()))
      }
    }
  }

  private fun statusLine(context: Context, row: ActivityRow, trailing: String): CharSequence =
    SpannableStringBuilder().apply {
      val status = ActivityPhase.forStatus(row.status)
      val color = ContextCompat.getColor(context, status?.color ?: R.color.agent_activity_waiting)
      append(tinted(status?.let(copy::status) ?: row.status, color, bold = true))
      append(" ").append(row.title)
      // Promoted cards drop text color, so the separator has to do the work of the dimming.
      if (trailing.isNotBlank()) {
        val start = length
        append(" · ").append(trailing)
        setSpan(
          ForegroundColorSpan(ContextCompat.getColor(context, R.color.agent_activity_waiting)),
          start,
          length,
          Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
        )
      }
    }

  private fun tinted(text: String, color: Int, bold: Boolean = false) =
    SpannableStringBuilder(text).apply {
      setSpan(ForegroundColorSpan(color), 0, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
      if (bold) setSpan(StyleSpan(Typeface.BOLD), 0, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
    }
}
