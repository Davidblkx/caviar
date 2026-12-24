package pt.davidpires.caviar.ui.common

import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import pt.davidpires.caviar.ui.theme.LocalStatusColors

/** `in_transit` → "In transit". */
fun statusLabel(status: String): String = status.replace('_', ' ').replaceFirstChar { it.uppercase() }

@Composable
fun statusColor(status: String): Color {
    val colors = LocalStatusColors.current
    return when (status) {
        "paid", "income", "delivered", "attended", "completed" -> colors.good
        "unpaid", "partially_paid", "out_for_delivery", "waiting_user", "waiting_retry" -> colors.warning
        "overdue", "failed" -> colors.bad
        "shipped", "in_transit", "upcoming", "running", "ready", "transfer_in", "transfer_out" -> colors.info
        else -> colors.neutral
    }
}

@Composable
fun StatusChip(status: String) = StatusPill(statusLabel(status), statusColor(status))
