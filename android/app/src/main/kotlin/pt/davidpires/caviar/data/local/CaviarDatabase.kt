package pt.davidpires.caviar.data.local

import androidx.room.Dao
import androidx.room.Database
import androidx.room.Entity
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.RoomDatabase
import kotlinx.coroutines.flow.Flow

// Copies of what the server returned, for reading offline. Each row keeps the whole record as
// JSON (`json`) and the server's order (`position`), so new fields need no schema change.

@Entity(tableName = "notifications")
data class CachedNotificationEntity(
    @PrimaryKey val id: String,
    val position: Int,
    val createdAt: String,
    val read: Boolean,
    val json: String,
)

@Entity(tableName = "jobs")
data class CachedJobEntity(
    @PrimaryKey val id: String,
    val position: Int,
    val status: String,
    val json: String,
    /** The full job with its prompt and trace, once opened. */
    val detailJson: String? = null,
)

@Entity(tableName = "history")
data class CachedHistoryEntity(
    @PrimaryKey val id: String,
    val position: Int,
    val status: String,
    val json: String,
    val detailJson: String? = null,
)

@Entity(tableName = "invoices")
data class CachedInvoiceEntity(@PrimaryKey val id: String, val position: Int, val status: String, val json: String)

@Entity(tableName = "ledger_rows")
data class CachedLedgerRowEntity(@PrimaryKey val id: String, val position: Int, val date: String, val json: String)

@Entity(tableName = "budget_status")
data class CachedBudgetStatusEntity(@PrimaryKey val id: String, val position: Int, val json: String)

/** Accounts, categories and users, one row each kind. */
@Entity(tableName = "finance_meta")
data class CachedFinanceMetaEntity(@PrimaryKey val kind: String, val json: String)

@Entity(tableName = "packages")
data class CachedPackageEntity(@PrimaryKey val id: String, val position: Int, val status: String, val json: String)

@Entity(tableName = "events")
data class CachedEventEntity(@PrimaryKey val id: String, val position: Int, val status: String, val json: String)

@Entity(tableName = "tickets")
data class CachedTicketEntity(
    @PrimaryKey val id: String,
    val eventId: String,
    val position: Long,
    val json: String,
    /** Set once the ticket's file is on this device. */
    val localFilePath: String?,
)

@Dao
interface NotificationDao {
    @Query("SELECT * FROM notifications ORDER BY position")
    fun observe(): Flow<List<CachedNotificationEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(rows: List<CachedNotificationEntity>)

    @Query("DELETE FROM notifications WHERE id = :id")
    suspend fun delete(id: String)

    @Query("DELETE FROM notifications")
    suspend fun clear()
}

@Dao
interface JobDao {
    @Query("SELECT * FROM jobs ORDER BY position")
    fun observeJobs(): Flow<List<CachedJobEntity>>

    @Query("SELECT * FROM jobs")
    suspend fun jobs(): List<CachedJobEntity>

    @Query("SELECT * FROM jobs WHERE id = :id")
    suspend fun job(id: String): CachedJobEntity?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertJobs(rows: List<CachedJobEntity>)

    @Query("DELETE FROM jobs WHERE id = :id")
    suspend fun deleteJob(id: String)

    @Query("DELETE FROM jobs")
    suspend fun clearJobs()

    @Query("SELECT * FROM history ORDER BY position")
    fun observeHistory(): Flow<List<CachedHistoryEntity>>

    @Query("SELECT * FROM history")
    suspend fun history(): List<CachedHistoryEntity>

    @Query("SELECT * FROM history WHERE id = :id")
    suspend fun historyEntry(id: String): CachedHistoryEntity?

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertHistory(rows: List<CachedHistoryEntity>)

    @Query("DELETE FROM history")
    suspend fun clearHistory()
}

@Dao
interface FinanceDao {
    @Query("SELECT * FROM invoices ORDER BY position")
    fun observeInvoices(): Flow<List<CachedInvoiceEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertInvoices(rows: List<CachedInvoiceEntity>)

    @Query("DELETE FROM invoices")
    suspend fun clearInvoices()

    @Query("SELECT * FROM ledger_rows ORDER BY position")
    fun observeLedger(): Flow<List<CachedLedgerRowEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertLedger(rows: List<CachedLedgerRowEntity>)

    @Query("DELETE FROM ledger_rows")
    suspend fun clearLedger()

    @Query("SELECT * FROM budget_status ORDER BY position")
    fun observeBudgets(): Flow<List<CachedBudgetStatusEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertBudgets(rows: List<CachedBudgetStatusEntity>)

    @Query("DELETE FROM budget_status")
    suspend fun clearBudgets()

    @Query("SELECT * FROM finance_meta")
    fun observeMeta(): Flow<List<CachedFinanceMetaEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertMeta(rows: List<CachedFinanceMetaEntity>)
}

@Dao
interface PackageDao {
    @Query("SELECT * FROM packages ORDER BY position")
    fun observe(): Flow<List<CachedPackageEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insert(rows: List<CachedPackageEntity>)

    @Query("DELETE FROM packages")
    suspend fun clear()
}

@Dao
interface EventDao {
    @Query("SELECT * FROM events ORDER BY position")
    fun observeEvents(): Flow<List<CachedEventEntity>>

    @Query("SELECT * FROM tickets ORDER BY eventId, position")
    fun observeTickets(): Flow<List<CachedTicketEntity>>

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertEvents(rows: List<CachedEventEntity>)

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertTickets(rows: List<CachedTicketEntity>)

    @Query("UPDATE tickets SET localFilePath = :path WHERE id = :ticketId")
    suspend fun setTicketFile(ticketId: String, path: String?)

    @Query("UPDATE tickets SET localFilePath = NULL")
    suspend fun forgetTicketFiles()

    @Query("DELETE FROM events")
    suspend fun clearEvents()

    @Query("DELETE FROM tickets")
    suspend fun clearTickets()
}

@Database(
    entities = [
        CachedNotificationEntity::class, CachedJobEntity::class, CachedHistoryEntity::class,
        CachedInvoiceEntity::class, CachedLedgerRowEntity::class, CachedBudgetStatusEntity::class,
        CachedFinanceMetaEntity::class, CachedPackageEntity::class, CachedEventEntity::class,
        CachedTicketEntity::class,
    ],
    version = 1,
    exportSchema = false,
)
abstract class CaviarDatabase : RoomDatabase() {
    abstract fun notifications(): NotificationDao
    abstract fun jobs(): JobDao
    abstract fun finance(): FinanceDao
    abstract fun packages(): PackageDao
    abstract fun events(): EventDao
}
