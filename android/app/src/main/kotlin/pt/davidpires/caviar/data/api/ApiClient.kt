package pt.davidpires.caviar.data.api

import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Interceptor
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Response
import pt.davidpires.caviar.data.api.dto.ApiErrorResponse
import pt.davidpires.caviar.data.api.dto.AuthMeResponse
import pt.davidpires.caviar.data.auth.PairingCredentials
import pt.davidpires.caviar.data.auth.SessionSource
import pt.davidpires.caviar.data.auth.StoredSession
import retrofit2.HttpException
import retrofit2.Retrofit
import retrofit2.converter.kotlinx.serialization.asConverterFactory
import java.util.concurrent.TimeUnit

val CaviarJson = Json {
    ignoreUnknownKeys = true
    explicitNulls = false
    coerceInputValues = true
}

/** Never contacted: [DynamicBaseUrlInterceptor] replaces it. */
private val PLACEHOLDER = "http://caviar.invalid/".toHttpUrl()

class NotPairedException : IOException("Not connected to a Caviar server")

/** A request the server answered with an error. */
class ApiException(val status: Int, val code: String, message: String) : IOException(message)

private fun SessionSource.require(): StoredSession =
    runBlocking { current() } ?: throw NotPairedException()

/** Sends requests to the paired server, keeping a path prefix of its URL. */
class DynamicBaseUrlInterceptor(private val sessions: SessionSource) : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        val request = chain.request()
        if (request.url.host != PLACEHOLDER.host) return chain.proceed(request)
        val base = sessions.require().serverUrl.toHttpUrlOrNull() ?: throw NotPairedException()
        return chain.proceed(request.newBuilder().url(rebase(request.url, base)).build())
    }

    private fun rebase(url: HttpUrl, base: HttpUrl): HttpUrl = url.newBuilder()
        .scheme(base.scheme)
        .host(base.host)
        .port(base.port)
        .encodedPath(base.encodedPath.trimEnd('/') + url.encodedPath)
        .build()
}

/** Adds the API token, but only to requests for the paired server. */
class BearerAuthInterceptor(private val sessions: SessionSource) : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        val session = sessions.require()
        val request = chain.request()
        val base = session.serverUrl.toHttpUrlOrNull()
        val sameServer = base != null && request.url.scheme == base.scheme &&
            request.url.host == base.host && request.url.port == base.port
        if (!sameServer) return chain.proceed(request)
        return chain.proceed(request.newBuilder().header("Authorization", "Bearer ${session.token}").build())
    }
}

fun baseHttpClient(): OkHttpClient = OkHttpClient.Builder()
    .connectTimeout(10, TimeUnit.SECONDS)
    .readTimeout(30, TimeUnit.SECONDS)
    .writeTimeout(60, TimeUnit.SECONDS)
    .build()

fun authenticatedClient(base: OkHttpClient, sessions: SessionSource): OkHttpClient = base.newBuilder()
    .addInterceptor(DynamicBaseUrlInterceptor(sessions))
    .addInterceptor(BearerAuthInterceptor(sessions))
    .build()

fun caviarApi(client: OkHttpClient): CaviarApi = Retrofit.Builder()
    .baseUrl(PLACEHOLDER)
    .client(client)
    .addConverterFactory(CaviarJson.asConverterFactory("application/json".toMediaType()))
    .build()
    .create(CaviarApi::class.java)

/** Runs an API call, turning error responses into [ApiException]s. */
suspend fun <T> apiCall(block: suspend () -> T): Result<T> = try {
    Result.success(block())
} catch (e: CancellationException) {
    throw e
} catch (e: HttpException) {
    val body = runCatching { e.response()?.errorBody()?.string() }.getOrNull()
    Result.failure(apiError(e.code(), body))
} catch (e: Exception) {
    Result.failure(e)
}

fun apiError(status: Int, body: String?): ApiException {
    val parsed = body?.let { runCatching { CaviarJson.decodeFromString<ApiErrorResponse>(it) }.getOrNull() }
    return ApiException(status, parsed?.code.orEmpty(), parsed?.error ?: "The server answered with HTTP $status")
}

/** Text to show a person. */
fun Throwable.userMessage(): String = when (this) {
    is ApiException, is NotPairedException -> message.orEmpty()
    is javax.net.ssl.SSLException -> "Secure connection failed: ${message ?: "invalid certificate"}"
    is IOException -> "Could not reach the server"
    else -> message ?: "Something went wrong"
}

/** Checks credentials before they are saved. */
fun interface CredentialsVerifier {
    suspend fun verify(credentials: PairingCredentials): Result<AuthMeResponse>
}

class HttpCredentialsVerifier(private val base: OkHttpClient) : CredentialsVerifier {
    override suspend fun verify(credentials: PairingCredentials): Result<AuthMeResponse> {
        val session = StoredSession(credentials.serverUrl, credentials.token, scope = "")
        return apiCall { caviarApi(authenticatedClient(base, { session })).me() }
    }
}
