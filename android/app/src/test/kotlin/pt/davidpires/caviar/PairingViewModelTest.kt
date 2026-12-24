package pt.davidpires.caviar

import java.io.IOException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import pt.davidpires.caviar.data.api.ApiException
import pt.davidpires.caviar.data.api.dto.AuthMeResponse
import pt.davidpires.caviar.data.auth.PairingCredentials
import pt.davidpires.caviar.ui.pairing.PairingState
import pt.davidpires.caviar.ui.pairing.PairingViewModel

class PairingViewModelTest {
    @get:Rule val main = MainDispatcherRule()

    private var answer: Result<AuthMeResponse> = me("full")
    private val verified = mutableListOf<PairingCredentials>()
    private val saved = mutableListOf<Pair<PairingCredentials, String>>()
    private val viewModel = PairingViewModel(
        verifier = { verified += it; answer },
        saver = { credentials, scope -> saved += credentials to scope },
    )

    private fun me(scope: String) = Result.success(AuthMeResponse(true, "api_token", scope))

    private fun submit(url: String = "https://c.example/", token: String = "cvr_x") {
        viewModel.setServerUrl(url)
        viewModel.setToken(token)
        viewModel.connect()
    }

    @Test
    fun `connects with a valid token`() {
        submit()
        assertEquals(listOf(PairingCredentials("https://c.example", "cvr_x") to "full"), saved)
        assertEquals("the token is forgotten", PairingState(), viewModel.state.value)
    }

    @Test
    fun `reports a bad token and an unreachable server`() {
        answer = Result.failure(ApiException(401, "unauthorized", "Invalid"))
        submit()
        assertTrue(viewModel.state.value.error!!.startsWith("Invalid token"))
        answer = Result.failure(IOException("timeout"))
        submit()
        assertEquals("Could not reach the server", viewModel.state.value.error)
        assertFalse(viewModel.state.value.connecting)
        assertEquals("cvr_x", viewModel.state.value.token)
        assertTrue(saved.isEmpty())
    }

    @Test
    fun `does not contact invalid addresses`() {
        submit(url = "c.example")
        assertTrue(viewModel.state.value.error!!.contains("http"))
        submit(token = " ")
        assertTrue(viewModel.state.value.error!!.contains("token"))
        assertTrue(verified.isEmpty())
    }

    @Test
    fun `connects from a scanned code`() {
        answer = Result.failure(IOException())
        viewModel.onScanned("caviar://pair?url=http%3A%2F%2F10.0.0.2%3A8080&token=cvr_y")
        assertEquals("http://10.0.0.2:8080", viewModel.state.value.serverUrl)
        assertEquals("cvr_y", viewModel.state.value.token)
        assertEquals(1, verified.size)
        answer = me("full")
        viewModel.connect()
        assertEquals("cvr_y", saved.single().first.token)
        viewModel.onScanned("https://example.com")
        assertTrue(viewModel.state.value.error!!.contains("not a Caviar"))
    }

    @Test
    fun `asks before using a limited token`() {
        answer = me("read_only")
        submit()
        assertEquals("read_only", viewModel.state.value.limitedScope)
        viewModel.dismissLimitedScope()
        assertNull(viewModel.state.value.limitedScope)
        assertTrue(saved.isEmpty())
        submit()
        viewModel.acceptLimitedScope()
        assertEquals("read_only", saved.single().second)
    }
}
