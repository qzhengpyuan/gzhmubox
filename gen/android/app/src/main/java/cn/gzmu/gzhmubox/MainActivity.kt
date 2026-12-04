package cn.gzmu.gzhmubox

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    preferWifiOverVpn()
  }

  override fun onResume() {
    super.onResume()
    preferWifiOverVpn()
  }

  // 校园 Wi-Fi 下的 CAS 会被手机 VPN 的 tun0 接管，代理出口对 CAS 返回 500。
  // 检测到 VPN 时把本进程的 socket 绑到 Wi-Fi，绕过 VPN 隧道；没有 VPN 时恢复默认网络。
  private fun preferWifiOverVpn() {
    val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return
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
