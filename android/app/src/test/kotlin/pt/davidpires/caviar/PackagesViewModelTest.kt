package pt.davidpires.caviar

import java.io.IOException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import pt.davidpires.caviar.data.PackagesRepository
import pt.davidpires.caviar.data.api.dto.PackageDto
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.navigation.DeepLinkBus
import pt.davidpires.caviar.ui.packages.PackageFilter
import pt.davidpires.caviar.ui.packages.PackagesViewModel
import pt.davidpires.caviar.ui.packages.filtered

@OptIn(ExperimentalCoroutinesApi::class)
class PackagesViewModelTest {
    @get:Rule val main = MainDispatcherRule()

    private val statuses = listOf("ordered", "shipped", "in_transit", "out_for_delivery", "delivered", "cancelled")
    private val all = statuses.map { PackageDto(id = it, description = "Shoes", provider = "CTT", trackingId = "RR$it", status = it) }

    @Test
    fun `filters packages`() {
        assertEquals(statuses.take(4), all.filtered(PackageFilter.Active, "").map { it.id })
        assertEquals(statuses, all.filtered(PackageFilter.All, "ctt").map { it.id })
        assertEquals(listOf("delivered"), all.filtered(PackageFilter.All, "rrdeliv").map { it.id })
        assertEquals(emptyList<PackageDto>(), all.filtered(PackageFilter.Active, "rrdeliv"))
    }

    @Test
    fun `marks as delivered or says why not`() = runTest(UnconfinedTestDispatcher()) {
        val repository = object : PackagesRepository {
            var online = false
            override val packages = MutableStateFlow(all)
            override suspend fun refreshPackages() = Result.success(Unit)
            override suspend fun markDelivered(id: String): Result<Unit> {
                if (!online) return Result.failure(IOException())
                packages.value = packages.value.map { if (it.id == id) it.copy(status = "delivered") else it }
                return Result.success(Unit)
            }
        }
        val messages = Messages()
        val shown = mutableListOf<String>()
        backgroundScope.launch { messages.flow.collect { shown += it } }
        val viewModel = PackagesViewModel(repository, DeepLinkBus(), messages)
        backgroundScope.launch { viewModel.packages.collect {} }

        viewModel.markDelivered("shipped")
        assertEquals("shipped", viewModel.packages.value!![1].status)
        assertFalse(viewModel.busy.value)
        repository.online = true
        viewModel.markDelivered("shipped")
        assertEquals("delivered", viewModel.packages.value!![1].status)
        assertEquals(listOf("Could not reach the server", "Marked as delivered"), shown)
    }
}
