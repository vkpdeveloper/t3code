package com.margelo.nitro.app.t3platform

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import com.margelo.nitro.renderer.AndroidHost
import com.margelo.nitroui.runtime.JSRuntime

/**
 * Keeps the app process, and with it the JS connections to the user's servers, alive while the
 * app is in the background. It does no work of its own and holds no wake lock.
 */
class T3BackgroundConnectionService : Service() {
  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    try {
      val notification = T3BackgroundConnection.notification(this)
      if (Build.VERSION.SDK_INT >= 34) {
        startForeground(
          T3BackgroundConnection.NOTIFICATION_ID,
          notification,
          ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE,
        )
      } else {
        startForeground(T3BackgroundConnection.NOTIFICATION_ID, notification)
      }
    } catch (_: IllegalStateException) {
      // Android 12+ can refuse a sticky restart while the app is in the background.
      stopSelf()
      return START_NOT_STICKY
    } catch (_: SecurityException) {
      stopSelf()
      return START_NOT_STICKY
    }
    T3BackgroundConnection.running = true
    // A null intent is a sticky restart after the system killed the process, so no JS is running.
    if (intent == null) T3BackgroundConnection.startWithoutActivity(this)
    return START_STICKY
  }

  override fun onDestroy() {
    T3BackgroundConnection.running = false
    T3BackgroundConnection.closeHeadless()
    super.onDestroy()
  }
}

/**
 * The Activity's JS runtime closes with it, so once it is gone (swiped from Recents, or the process
 * restarted) the service runs the bundle without UI. Opening the app closes that runtime first, and
 * the UI starts its own as usual.
 */
object T3BackgroundConnection {
  const val NOTIFICATION_ID = 73002
  private const val TAG = "T3BackgroundConnection"
  private const val STORE = "t3-background-connection"
  private const val CHANNEL = "background-connection"
  private const val BUNDLE = "main.js"
  // The bundle starts the connection within seconds; one that never does is not watching.
  private const val CONFIRM_TIMEOUT_MS = 60_000L

  @Volatile
  var running = false
    internal set

  private val main = Handler(Looper.getMainLooper())
  private var headless: JSRuntime? = null
  @Volatile
  private var headlessConfirmed = false

  /** From MainActivity's onCreate until its final onDestroy: the UI's runtime owns the app. */
  @Volatile
  var activityAlive = false
    private set

  /**
   * Copy comes from JS so it follows the app language. It is stored for sticky restarts, which run
   * before JS does. Returns false when Android refuses the start, which it does from the
   * background on Android 12+.
   */
  fun start(context: Context, title: String, channelName: String): Boolean {
    headlessConfirmed = true
    context.getSharedPreferences(STORE, Context.MODE_PRIVATE).edit()
      .putString("title", title).putString("channelName", channelName).apply()
    if (running) return true
    return try {
      ContextCompat.startForegroundService(
        context,
        Intent(context, T3BackgroundConnectionService::class.java),
      )
      true
    } catch (_: IllegalStateException) {
      false
    }
  }

  fun stop(context: Context) {
    context.stopService(Intent(context, T3BackgroundConnectionService::class.java))
  }

  /** Main thread only. Called before the UI starts its own runtime, which this one makes way for. */
  fun onActivityCreated() {
    activityAlive = true
    closeHeadless()
  }

  /** Main thread only. Called once the Activity is destroyed for good, which closes its runtime. */
  fun onActivityDestroyed(context: Context) {
    activityAlive = false
    HybridT3Platform.releaseRuntimeListeners()
    val app = context.applicationContext
    // Posted so the Activity's teardown has finished; a new Activity may have started since.
    main.post {
      if (activityAlive) return@post
      if (running) startWithoutActivity(app) else HybridT3WebSocket.closeAll()
    }
  }

  internal fun startWithoutActivity(context: Context) {
    if (!running || headless != null || activityAlive) return
    // Sockets the closed runtime left open would keep answering pings forever.
    HybridT3WebSocket.closeAll()
    val app = context.applicationContext
    try {
      // MainActivity loads it first for the same reason: NitroUIRuntime links against it.
      System.loadLibrary("ghostty-vt")
      AndroidHost.useApplicationContext(app)
      val runtime = JSRuntime(app)
      headless = runtime
      headlessConfirmed = false
      runtime.evaluateAsset(app.assets, BUNDLE)
      main.postDelayed({
        if (headless === runtime && !headlessConfirmed) {
          Log.w(TAG, "The background runtime never started its connection")
          closeHeadless()
          stop(app)
        }
      }, CONFIRM_TIMEOUT_MS)
    } catch (error: Throwable) {
      Log.w(TAG, "The background runtime failed to start", error)
      closeHeadless()
      stop(app)
    }
  }

  internal fun closeHeadless() {
    val runtime = headless ?: return
    headless = null
    HybridT3Platform.releaseRuntimeListeners()
    AndroidHost.clearSession()
    runtime.close()
    HybridT3WebSocket.closeAll()
  }

  fun isIgnoringBatteryOptimizations(context: Context): Boolean =
    context.getSystemService(PowerManager::class.java)
      .isIgnoringBatteryOptimizations(context.packageName)

  /** Asks to exempt the app from battery optimization, or opens the list where the user can. */
  fun requestIgnoreBatteryOptimizations(context: Context): Boolean {
    val request = Intent(
      Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
      Uri.parse("package:${context.packageName}"),
    )
    return open(context, request) ||
      open(context, Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
  }

  private fun open(context: Context, intent: Intent): Boolean = try {
    context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    true
  } catch (_: ActivityNotFoundException) {
    false
  }

  internal fun notification(context: Context): Notification {
    val prefs = context.getSharedPreferences(STORE, Context.MODE_PRIVATE)
    if (Build.VERSION.SDK_INT >= 26) {
      val channel = NotificationChannel(
        CHANNEL,
        prefs.getString("channelName", null) ?: "Background connection",
        NotificationManager.IMPORTANCE_LOW,
      )
      channel.setShowBadge(false)
      context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    }
    val openApp = context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
      PendingIntent.getActivity(
        context,
        NOTIFICATION_ID,
        it,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
      )
    }
    return NotificationCompat.Builder(context, CHANNEL)
      .setSmallIcon(T3AgentNotifications.smallIconRes(context))
      .setContentTitle(prefs.getString("title", null) ?: "Watching for agent activity")
      .setContentIntent(openApp)
      .setCategory(NotificationCompat.CATEGORY_SERVICE)
      .setPriority(NotificationCompat.PRIORITY_LOW)
      .setOngoing(true)
      .setSilent(true)
      .setShowWhen(false)
      .build()
  }
}
