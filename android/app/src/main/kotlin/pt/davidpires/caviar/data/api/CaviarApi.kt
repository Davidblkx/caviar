package pt.davidpires.caviar.data.api

import kotlinx.serialization.json.JsonObject
import okhttp3.MultipartBody
import okhttp3.ResponseBody
import pt.davidpires.caviar.data.api.dto.*
import retrofit2.Response
import retrofit2.http.Body
import retrofit2.http.DELETE
import retrofit2.http.GET
import retrofit2.http.Multipart
import retrofit2.http.POST
import retrofit2.http.PUT
import retrofit2.http.Part
import retrofit2.http.Path
import retrofit2.http.Query
import retrofit2.http.Streaming

/** The parts of Caviar's `/api/v1` used by the app. */
interface CaviarApi {
    @GET("api/v1/auth/me")
    suspend fun me(): AuthMeResponse

    // ------------------------------------------------------------ notifications

    @GET("api/v1/notifications")
    suspend fun notifications(
        @Query("unread_only") unreadOnly: Boolean = false,
        @Query("since") since: String? = null,
        @Query("limit") limit: Int = 200,
    ): NotificationListResponse

    @POST("api/v1/notifications/{id}/read")
    suspend fun markNotificationRead(@Path("id") id: String): NotificationDto

    @POST("api/v1/notifications/read-all")
    suspend fun markAllNotificationsRead(): MarkAllReadResponse

    @DELETE("api/v1/notifications/{id}")
    suspend fun deleteNotification(@Path("id") id: String): Response<Unit>

    @GET("api/v1/devices/push")
    suspend fun pushDevices(): List<PushDeviceDto>

    @POST("api/v1/devices/push")
    suspend fun registerPushDevice(@Body body: RegisterPushDeviceRequest): PushDeviceDto

    @DELETE("api/v1/devices/push/{id}")
    suspend fun deletePushDevice(@Path("id") id: String): Response<Unit>

    // ------------------------------------------------------------ jobs

    @GET("api/v1/jobs")
    suspend fun jobs(@Query("limit") limit: Int = 200): JobListResponse

    @GET("api/v1/jobs/{id}")
    suspend fun job(@Path("id") id: String): JobDetailDto

    @POST("api/v1/jobs/{id}/resume")
    suspend fun resumeJob(@Path("id") id: String, @Body payload: JsonObject): JobSummaryDto

    @Multipart
    @POST("api/v1/jobs/{id}/resume")
    suspend fun resumeJobWithFiles(@Path("id") id: String, @Part files: List<MultipartBody.Part>): JobSummaryDto

    @POST("api/v1/jobs/{id}/retry")
    suspend fun retryJob(@Path("id") id: String, @Body body: RetryJobRequest): JobSummaryDto

    @POST("api/v1/jobs/{id}/cancel")
    suspend fun cancelJob(@Path("id") id: String): Response<Unit>

    @POST("api/v1/jobs/{id}/dismiss")
    suspend fun dismissJob(@Path("id") id: String): Response<Unit>

    @GET("api/v1/history")
    suspend fun history(@Query("limit") limit: Int = 100): List<HistoryEntryDto>

    @GET("api/v1/history/{id}")
    suspend fun historyEntry(@Path("id") id: String): HistoryDetailDto

    // ------------------------------------------------------------ finance

    @GET("api/v1/finance/invoices")
    suspend fun invoices(@Query("limit") limit: Int = 500): List<InvoiceDto>

    @GET("api/v1/finance/invoices/{id}")
    suspend fun invoice(@Path("id") id: String): InvoiceDto

    @PUT("api/v1/finance/invoices/{id}")
    suspend fun updateInvoice(@Path("id") id: String, @Body body: InvoiceInput): InvoiceDto

    @POST("api/v1/finance/invoices/{id}/pay")
    suspend fun payInvoice(@Path("id") id: String, @Body body: PayInvoiceRequest): PayInvoiceResponse

    @GET("api/v1/finance/ledger")
    suspend fun ledger(@Query("limit") limit: Int = 500): List<LedgerRowDto>

    @GET("api/v1/finance/budgets/status")
    suspend fun budgetStatus(): List<BudgetStatusDto>

    @GET("api/v1/finance/accounts")
    suspend fun accounts(): List<AccountDto>

    @GET("api/v1/finance/categories")
    suspend fun categories(): List<CategoryDto>

    @GET("api/v1/finance/users")
    suspend fun financeUsers(): List<FinanceUserDto>

    // ------------------------------------------------------------ packages

    @GET("api/v1/packages")
    suspend fun packages(@Query("limit") limit: Int = 500): List<PackageDto>

    @POST("api/v1/packages/{id}/status")
    suspend fun updatePackageStatus(@Path("id") id: String, @Body body: UpdatePackageStatusRequest): PackageDto

    // ------------------------------------------------------------ events & files

    @GET("api/v1/tickets/events")
    suspend fun events(@Query("limit") limit: Int = 500): List<TicketEventDto>

    @POST("api/v1/tickets/events/{id}/status")
    suspend fun updateEventStatus(@Path("id") id: String, @Body body: UpdateTicketEventStatusRequest): TicketEventDto

    @Streaming
    @GET("api/v1/files/{id}")
    suspend fun file(@Path("id") id: String): Response<ResponseBody>
}

/** Calls without a response body do not throw on error responses by themselves. */
fun <T> Response<T>.orThrow(): Response<T> {
    if (!isSuccessful) throw apiError(code(), errorBody()?.string())
    return this
}
