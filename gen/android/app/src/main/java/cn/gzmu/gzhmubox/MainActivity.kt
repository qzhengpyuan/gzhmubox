package cn.gzmu.gzhmubox

import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    NetGuard.init(applicationContext)
    NetGuard.preferWifiOverVpn(applicationContext)
  }

  override fun onResume() {
    super.onResume()
    NetGuard.init(applicationContext)
    NetGuard.preferWifiOverVpn(applicationContext)
  }
}
