package cn.gzmu.gzhmubox

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkRequest
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat

class NetGuardService : Service() {
  private var wake: PowerManager.WakeLock? = null
  private var callback: ConnectivityManager.NetworkCallback? = null

  override fun onCreate() {
    super.onCreate()
    val nm = getSystemService(NotificationManager::class.java)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      nm.createNotificationChannel(
        NotificationChannel("net_guard", "校园网自动重连", NotificationManager.IMPORTANCE_LOW)
      )
    }
    val notif = NotificationCompat.Builder(this, "net_guard")
      .setSmallIcon(R.drawable.ic_net_guard)
      .setContentTitle("广医box")
      .setContentText("校园网掉线自动重连运行中")
      .setOngoing(true)
      .build()
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
      startForeground(1, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
    } else {
      startForeground(1, notif)
    }
    try {
      val pm = getSystemService(PowerManager::class.java)
      wake = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "gzhmubox:netguard").apply {
        setReferenceCounted(false)
        acquire()
      }
    } catch (_: Exception) {
    }
    val cm = getSystemService(ConnectivityManager::class.java)
    val cb = object : ConnectivityManager.NetworkCallback() {
      override fun onAvailable(network: Network) {
        NetGuard.preferWifiOverVpn(applicationContext)
      }

      override fun onLost(network: Network) {
        NetGuard.preferWifiOverVpn(applicationContext)
      }
    }
    try {
      cm.registerNetworkCallback(NetworkRequest.Builder().build(), cb)
      callback = cb
    } catch (_: Exception) {
    }
    NetGuard.preferWifiOverVpn(applicationContext)
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (!NetGuard.isEnabledFlag(this)) {
      stopSelf()
      return START_NOT_STICKY
    }
    return START_STICKY
  }

  override fun onDestroy() {
    try {
      callback?.let {
        val cm = getSystemService(ConnectivityManager::class.java)
        cm.unregisterNetworkCallback(it)
      }
    } catch (_: Exception) {
    }
    try {
      wake?.takeIf { it.isHeld }?.release()
    } catch (_: Exception) {
    }
    super.onDestroy()
  }

  override fun onBind(intent: Intent?): IBinder? = null
}