package pt.davidpires.caviar.ui.packages

import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.stateIn
import pt.davidpires.caviar.data.PackagesRepository
import pt.davidpires.caviar.data.api.dto.PackageDto
import pt.davidpires.caviar.ui.common.ActionViewModel
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.common.matchesSearch
import pt.davidpires.caviar.ui.navigation.DeepLinkBus
import pt.davidpires.caviar.ui.navigation.DeepLinkTarget

enum class PackageFilter { Active, All }

fun List<PackageDto>.filtered(filter: PackageFilter, query: String) = filter {
    (filter == PackageFilter.All || it.isActive) && matchesSearch(query, it.description, it.provider, it.trackingId)
}

class PackagesViewModel(
    private val repository: PackagesRepository,
    private val links: DeepLinkBus,
    messages: Messages,
) : ActionViewModel(messages) {
    /** `null` until read from the offline copy. */
    val packages: StateFlow<List<PackageDto>?> =
        repository.packages.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), null)

    override suspend fun load() = repository.refreshPackages()

    fun markDelivered(id: String) = act("Marked as delivered") { repository.markDelivered(id) }

    fun openInvoice(id: String) = links.open(DeepLinkTarget.Invoice(id))
}
