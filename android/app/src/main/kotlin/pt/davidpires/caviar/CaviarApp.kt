package pt.davidpires.caviar

import android.app.Application
import androidx.datastore.preferences.preferencesDataStore
import androidx.room.Room
import org.koin.android.ext.android.get
import org.koin.android.ext.koin.androidContext
import org.koin.core.context.startKoin
import org.koin.core.module.dsl.viewModelOf
import org.koin.dsl.binds
import org.koin.dsl.module
import pt.davidpires.caviar.data.ConnectivityMonitor
import pt.davidpires.caviar.data.EventsRepository
import pt.davidpires.caviar.data.FinanceRepository
import pt.davidpires.caviar.data.InboxRepository
import pt.davidpires.caviar.data.JobsRepository
import pt.davidpires.caviar.data.LiveSync
import pt.davidpires.caviar.data.PackagesRepository
import pt.davidpires.caviar.data.SyncRepository
import pt.davidpires.caviar.data.SyncState
import pt.davidpires.caviar.data.api.CredentialsVerifier
import pt.davidpires.caviar.data.api.HttpCredentialsVerifier
import pt.davidpires.caviar.data.api.SseClient
import pt.davidpires.caviar.data.api.authenticatedClient
import pt.davidpires.caviar.data.api.baseHttpClient
import pt.davidpires.caviar.data.api.caviarApi
import pt.davidpires.caviar.data.auth.KeystoreCrypto
import pt.davidpires.caviar.data.auth.SessionStore
import pt.davidpires.caviar.data.local.CaviarDatabase
import pt.davidpires.caviar.data.local.OfflineFileCache
import pt.davidpires.caviar.push.NotificationPoster
import pt.davidpires.caviar.push.NotificationSync
import pt.davidpires.caviar.push.PushCoordinator
import pt.davidpires.caviar.push.PushScheduler
import pt.davidpires.caviar.ui.common.Messages
import pt.davidpires.caviar.ui.events.EventsViewModel
import pt.davidpires.caviar.ui.finance.FinanceViewModel
import pt.davidpires.caviar.ui.inbox.InboxViewModel
import pt.davidpires.caviar.ui.jobs.JobsViewModel
import pt.davidpires.caviar.ui.navigation.DeepLinkBus
import pt.davidpires.caviar.ui.navigation.ShellViewModel
import pt.davidpires.caviar.ui.packages.PackagesViewModel
import pt.davidpires.caviar.ui.pairing.PairingViewModel
import pt.davidpires.caviar.ui.pairing.SessionSaver
import pt.davidpires.caviar.ui.settings.SettingsViewModel

private val Application.settings by preferencesDataStore("caviar")

val storageModule = module {
    single { SessionStore((androidContext() as Application).settings, KeystoreCrypto()) }
    single {
        Room.databaseBuilder(androidContext(), CaviarDatabase::class.java, "cache.db")
            // Only copies: a new version of the app fetches them again.
            .fallbackToDestructiveMigration(dropAllTables = true)
            .build()
    }
    single { OfflineFileCache(androidContext().filesDir, androidContext().cacheDir, get()) }
}

val networkModule = module {
    single { baseHttpClient() }
    single { caviarApi(authenticatedClient(get(), get<SessionStore>())) }
    single { SseClient(authenticatedClient(get(), get<SessionStore>())) }
    single<CredentialsVerifier> { HttpCredentialsVerifier(get()) }
    single { ConnectivityMonitor(androidContext()) }
}

val repositoryModule = module {
    single { SyncRepository(get(), get(), get(), get()) } binds arrayOf(
        SyncState::class,
        InboxRepository::class,
        JobsRepository::class,
        FinanceRepository::class,
        PackagesRepository::class,
        EventsRepository::class,
    )
}

val pushModule = module {
    single { NotificationPoster(androidContext()) }
    single { PushScheduler(androidContext()) }
    single { NotificationSync(get(), get(), get(), get()) }
    single { PushCoordinator(androidContext(), get(), get(), get()) }
}

val uiModule = module {
    single { DeepLinkBus() }
    single { Messages() }
    single { LiveSync(get(), get()) }
    single<SessionSaver> {
        SessionSaver { credentials, scope -> get<SessionStore>().saveSession(credentials.serverUrl, credentials.token, scope) }
    }
    viewModelOf(::ShellViewModel)
    viewModelOf(::PairingViewModel)
    viewModelOf(::SettingsViewModel)
    viewModelOf(::InboxViewModel)
    viewModelOf(::FinanceViewModel)
    viewModelOf(::PackagesViewModel)
    viewModelOf(::EventsViewModel)
    viewModelOf(::JobsViewModel)
}

class CaviarApp : Application() {
    override fun onCreate() {
        super.onCreate()
        startKoin {
            androidContext(this@CaviarApp)
            modules(storageModule, networkModule, repositoryModule, pushModule, uiModule)
        }
        get<NotificationPoster>().createChannels()
    }
}
