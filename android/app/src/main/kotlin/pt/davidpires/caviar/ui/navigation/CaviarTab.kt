package pt.davidpires.caviar.ui.navigation

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AccountBalanceWallet
import androidx.compose.material.icons.outlined.ConfirmationNumber
import androidx.compose.material.icons.outlined.Inbox
import androidx.compose.material.icons.outlined.LocalShipping
import androidx.compose.material.icons.outlined.PlayCircle
import androidx.compose.ui.graphics.vector.ImageVector

enum class CaviarTab(val label: String, val icon: ImageVector) {
    Inbox("Inbox", Icons.Outlined.Inbox),
    Finance("Finance", Icons.Outlined.AccountBalanceWallet),
    Packages("Packages", Icons.Outlined.LocalShipping),
    Events("Events", Icons.Outlined.ConfirmationNumber),
    Jobs("Jobs", Icons.Outlined.PlayCircle),
}
