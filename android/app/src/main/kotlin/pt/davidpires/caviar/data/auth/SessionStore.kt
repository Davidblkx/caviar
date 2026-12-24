package pt.davidpires.caviar.data.auth

import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.MutablePreferences
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import java.util.UUID
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map

data class StoredSession(
    val serverUrl: String,
    val token: String,
    /** `read_only`, `trigger` or `full`. */
    val scope: String,
) {
    val canWrite get() = scope == "full"

    override fun toString() = "StoredSession($serverUrl, $scope)"
}

/** Endpoint given by the UnifiedPush distributor. It is a secret, like its keys. */
data class PushEndpointInfo(val url: String, val p256dh: String?, val auth: String?) {
    override fun toString() = "PushEndpointInfo"
}

enum class ThemePreference { System, Light, Dark }

/** Where the API client gets the server and token from. */
fun interface SessionSource {
    suspend fun current(): StoredSession?
}

/** Credentials (token encrypted), push registration and app settings. */
class SessionStore(
    private val store: DataStore<Preferences>,
    private val cipher: SecretCipher,
) : SessionSource {
    /** `null` when not paired, or when the token can no longer be decrypted. */
    val sessionFlow: Flow<StoredSession?> = store.data
        .map { listOf(it[SERVER_URL], it[TOKEN], it[SCOPE]) }
        .distinctUntilChanged()
        .map { (url, encrypted, scope) ->
            val token = encrypted?.let { runCatching { cipher.decrypt(it) }.getOrNull() }
            if (url == null || token == null) null else StoredSession(url, token, scope ?: "full")
        }

    val themeFlow: Flow<ThemePreference> = store.data.map { prefs ->
        ThemePreference.entries.find { it.name == prefs[THEME] } ?: ThemePreference.System
    }

    val lastSyncFlow: Flow<String?> = store.data.map { it[LAST_SYNC] }

    /** Set while the server knows this device's push endpoint. */
    val pushDeviceIdFlow: Flow<String?> = store.data.map { it[PUSH_DEVICE_ID] }

    override suspend fun current(): StoredSession? = sessionFlow.first()

    suspend fun saveSession(url: String, token: String, scope: String) {
        val encrypted = cipher.encrypt(token)
        store.edit {
            it.clearPairing()
            it[SERVER_URL] = url
            it[TOKEN] = encrypted
            it[SCOPE] = scope
        }
    }

    /** Forgets everything about the server; the theme and device id stay. */
    suspend fun clearSession() {
        store.edit { it.clearPairing() }
    }

    suspend fun setTheme(theme: ThemePreference) {
        store.edit { it[THEME] = theme.name }
    }

    suspend fun setLastSync(iso: String) {
        store.edit { it[LAST_SYNC] = iso }
    }

    /** Stable for this install, so registering again replaces the endpoint. */
    suspend fun clientDeviceId(): String {
        val prefs = store.edit { if (it[DEVICE_ID] == null) it[DEVICE_ID] = UUID.randomUUID().toString() }
        return prefs[DEVICE_ID]!!
    }

    suspend fun pushEndpoint(): PushEndpointInfo? {
        val prefs = store.data.first()
        val sealed = prefs[PUSH_ENDPOINT] ?: return null
        val parts = runCatching { cipher.decrypt(sealed) }.getOrNull()?.split('\n') ?: return null
        return PushEndpointInfo(parts[0], parts.getOrNull(1)?.ifEmpty { null }, parts.getOrNull(2)?.ifEmpty { null })
    }

    /** A new endpoint is unknown to the server until it is registered. */
    suspend fun savePushEndpoint(endpoint: PushEndpointInfo) {
        val sealed = cipher.encrypt("${endpoint.url}\n${endpoint.p256dh.orEmpty()}\n${endpoint.auth.orEmpty()}")
        store.edit { it[PUSH_ENDPOINT] = sealed }
    }

    suspend fun pushDeviceId(): String? = store.data.first()[PUSH_DEVICE_ID]

    suspend fun setPushDeviceId(id: String) {
        store.edit { it[PUSH_DEVICE_ID] = id }
    }

    suspend fun clearPush() {
        store.edit { it.clearPushState() }
    }

    /** Creation time of the newest notification already shown by the system. */
    suspend fun notificationCursor(): String? = store.data.first()[NOTIFICATION_CURSOR]

    suspend fun setNotificationCursor(iso: String) {
        store.edit { it[NOTIFICATION_CURSOR] = iso }
    }

    /** `true` the first time only. */
    suspend fun takeNotificationQuestion(): Boolean {
        var first = false
        store.edit {
            first = it[NOTIFICATIONS_ASKED] == null
            it[NOTIFICATIONS_ASKED] = "yes"
        }
        return first
    }

    private fun MutablePreferences.clearPushState() {
        remove(PUSH_ENDPOINT)
        remove(PUSH_DEVICE_ID)
    }

    private fun MutablePreferences.clearPairing() {
        remove(SERVER_URL)
        remove(TOKEN)
        remove(SCOPE)
        remove(LAST_SYNC)
        remove(NOTIFICATION_CURSOR)
        clearPushState()
    }

    private companion object {
        val SERVER_URL = stringPreferencesKey("server_url")
        val TOKEN = stringPreferencesKey("api_token")
        val SCOPE = stringPreferencesKey("scope")
        val DEVICE_ID = stringPreferencesKey("client_device_id")
        val PUSH_DEVICE_ID = stringPreferencesKey("push_device_id")
        val PUSH_ENDPOINT = stringPreferencesKey("push_endpoint")
        val NOTIFICATION_CURSOR = stringPreferencesKey("notification_cursor")
        val NOTIFICATIONS_ASKED = stringPreferencesKey("notifications_asked")
        val LAST_SYNC = stringPreferencesKey("last_sync")
        val THEME = stringPreferencesKey("theme")
    }
}
