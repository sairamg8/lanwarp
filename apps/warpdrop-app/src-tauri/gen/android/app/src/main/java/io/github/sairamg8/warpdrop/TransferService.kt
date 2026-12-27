package io.github.sairamg8.warpdrop

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat

/** Foreground "data sync" service that keeps transfers running while the screen is locked. */
class TransferService : Service() {
  private var wakeLock: PowerManager.WakeLock? = null
  private var wifiLock: WifiManager.WifiLock? = null

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    val text = intent?.getStringExtra(EXTRA_TEXT) ?: "Transfer active"
    ensureChannel()
    val notification = buildNotification(text)
    if (Build.VERSION.SDK_INT >= 29) {
      startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
    } else {
      startForeground(NOTIFICATION_ID, notification)
    }
    acquireLocks()
    return START_NOT_STICKY
  }

  override fun onTimeout(startId: Int, fgsType: Int) {
    stopSelf(startId)
  }

  override fun onDestroy() {
    wakeLock?.let { if (it.isHeld) it.release() }
    wifiLock?.let { if (it.isHeld) it.release() }
    wakeLock = null
    wifiLock = null
    super.onDestroy()
  }

  @Suppress("DEPRECATION")
  private fun acquireLocks() {
    if (wakeLock == null) {
      val pm = getSystemService(POWER_SERVICE) as PowerManager
      wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "warpdrop:transfer").apply {
        setReferenceCounted(false)
        acquire(MAX_LOCK_MS)
      }
    }
    if (wifiLock == null) {
      val wifi = applicationContext.getSystemService(WIFI_SERVICE) as? WifiManager ?: return
      val mode = if (Build.VERSION.SDK_INT >= 29) {
        WifiManager.WIFI_MODE_FULL_LOW_LATENCY
      } else {
        WifiManager.WIFI_MODE_FULL_HIGH_PERF
      }
      wifiLock = wifi.createWifiLock(mode, "warpdrop:transfer").apply {
        setReferenceCounted(false)
        acquire()
      }
    }
  }

  private fun ensureChannel() {
    if (Build.VERSION.SDK_INT < 26) return
    val nm = getSystemService(NotificationManager::class.java)
    if (nm.getNotificationChannel(CHANNEL_ID) == null) {
      nm.createNotificationChannel(
        NotificationChannel(CHANNEL_ID, "Transfers", NotificationManager.IMPORTANCE_LOW)
      )
    }
  }

  private fun buildNotification(text: String) =
    NotificationCompat.Builder(this, CHANNEL_ID)
      .setSmallIcon(android.R.drawable.stat_sys_upload)
      .setContentTitle("WarpDrop")
      .setContentText(text)
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setContentIntent(
        PendingIntent.getActivity(
          this, 0,
          Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
          PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
      )
      .build()

  companion object {
    private const val CHANNEL_ID = "warpdrop-transfers"
    private const val NOTIFICATION_ID = 4288
    private const val EXTRA_TEXT = "text"
    private const val MAX_LOCK_MS = 6L * 60 * 60 * 1000

    fun start(ctx: Context, text: String) {
      val intent = Intent(ctx, TransferService::class.java).putExtra(EXTRA_TEXT, text)
      ContextCompat.startForegroundService(ctx, intent)
    }

    fun stop(ctx: Context) {
      ctx.stopService(Intent(ctx, TransferService::class.java))
    }
  }
}
