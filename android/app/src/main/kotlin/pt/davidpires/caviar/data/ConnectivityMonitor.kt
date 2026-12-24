package pt.davidpires.caviar.data

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import androidx.core.content.getSystemService
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** Whether the device has a network. It may lack internet access: the server can be on the LAN. */
class ConnectivityMonitor(context: Context) {
    private val _online: MutableStateFlow<Boolean>
    val online: StateFlow<Boolean>

    init {
        val manager = context.getSystemService<ConnectivityManager>()!!
        _online = MutableStateFlow(manager.activeNetwork != null)
        online = _online
        manager.registerDefaultNetworkCallback(
            object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    _online.value = true
                }

                override fun onLost(network: Network) {
                    _online.value = false
                }
            },
        )
    }
}
