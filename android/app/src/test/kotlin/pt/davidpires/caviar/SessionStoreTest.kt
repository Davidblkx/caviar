package pt.davidpires.caviar

import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import pt.davidpires.caviar.data.auth.PushEndpointInfo
import pt.davidpires.caviar.data.auth.SecretCipher
import pt.davidpires.caviar.data.auth.SessionStore
import pt.davidpires.caviar.data.auth.StoredSession

class SessionStoreTest {
    @get:Rule val temp = TemporaryFolder()

    private object Reverse : SecretCipher {
        var keyLost = false

        override fun encrypt(plain: String) = plain.reversed()

        override fun decrypt(encrypted: String) = if (keyLost) error("key lost") else encrypted.reversed()
    }

    @Test
    fun `keeps secrets encrypted and forgets them`() = runBlocking {
        val file = File(temp.root, "s.preferences_pb")
        val store = SessionStore(PreferenceDataStoreFactory.create { file }, Reverse)
        assertNull(store.current())
        val device = store.clientDeviceId()
        store.saveSession("https://c.example", "cvr_secret", "read_only")
        assertEquals(StoredSession("https://c.example", "cvr_secret", "read_only"), store.current())
        val endpoint = PushEndpointInfo("https://p.example/capability", "key", null)
        store.savePushEndpoint(endpoint)
        assertEquals(endpoint, store.pushEndpoint())
        val onDisk = file.readBytes().toString(Charsets.ISO_8859_1)
        assertFalse(onDisk.contains("cvr_secret") || onDisk.contains("capability"))

        store.setPushDeviceId("1")
        store.setNotificationCursor("2026-01-01T00:00:00Z")
        // Another server knows neither the push device nor the cursor.
        store.saveSession("https://d.example", "cvr_2", "full")
        assertNull(store.pushDeviceId())
        assertNull(store.notificationCursor())
        assertNull(store.pushEndpoint())

        Reverse.keyLost = true
        assertNull("pair again", store.current())
        Reverse.keyLost = false
        store.clearSession()
        assertNull(store.current())
        assertEquals(device, store.clientDeviceId())
    }
}
