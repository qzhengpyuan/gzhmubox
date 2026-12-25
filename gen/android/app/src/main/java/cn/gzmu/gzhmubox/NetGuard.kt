package cn.gzmu.gzhmubox

import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Build
import java.io.File

object NetGuard {
  @Volatile private var appContext: Context? = null

  fun init(context: Context) {
    appContext = context.applicationContext
    if (isEnabledFlag(context)) start(context) else stop(context)
  }

  @JvmStatic
  fun setEnabled(enabled: Boolean) {
    val ctx = appContext ?: return
    if (enabled) start(ctx) else stop(ctx)
  }

  fun isEnabledFlag(context: Context): Boolean {
    val f = File(context.dataDir, "net-auto")
    return try {
      f.readText().trim() == "1"
    } catch (_: Exception) {
      false
    }
  }

  private fun start(context: Context) {
    try {
      val i = Intent(context, NetGuardService::class.java)
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) context.startForegroundService(i) else context.startService(i)
    } catch (_: Exception) {
    }
  }

  private fun stop(context: Context) {
    try {
      context.stopService(Intent(context, NetGuardService::class.java))
    } catch (_: Exception) {
    }
  }

  // 校园 Wi-Fi 下的 CAS 会被手机 VPN 的 tun0 接管，代理出口对 CAS 返回 500。
  // 检测到 VPN 时把本进程的 socket 绑到 Wi-Fi，绕过 VPN 隧道；没有 VPN 时恢复默认网络。
  fun preferWifiOverVpn(context: Context) {
    val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return
    val networks = cm.allNetworks
    val vpnActive = networks.any {
      cm.getNetworkCapabilities(it)?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true
    }
    if (!vpnActive) {
      cm.bindProcessToNetwork(null)
      return
    }
    val wifi = networks.firstOrNull {
      cm.getNetworkCapabilities(it)?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
    } ?: return
    cm.bindProcessToNetwork(wifi)
  }
}