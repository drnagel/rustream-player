package io.github.drnagel.rustreamtv.core

import android.content.Context
import android.system.Os
import android.util.Log
import io.github.drnagel.rustreamtv.BuildConfig
import io.github.drnagel.rustreamtv.ffi.AddonInstall
import io.github.drnagel.rustreamtv.ffi.AddonItem
import io.github.drnagel.rustreamtv.ffi.AudioChoice
import io.github.drnagel.rustreamtv.ffi.CatalogRow
import io.github.drnagel.rustreamtv.ffi.CoreException
import io.github.drnagel.rustreamtv.ffi.CoreListener
import io.github.drnagel.rustreamtv.ffi.DetailsState
import io.github.drnagel.rustreamtv.ffi.DiscoverPick
import io.github.drnagel.rustreamtv.ffi.DiscoverState
import io.github.drnagel.rustreamtv.ffi.DownloadItem
import io.github.drnagel.rustreamtv.ffi.Episode
import io.github.drnagel.rustreamtv.ffi.HomeState
import io.github.drnagel.rustreamtv.ffi.LoadStatus
import io.github.drnagel.rustreamtv.ffi.PlaybackStart
import io.github.drnagel.rustreamtv.ffi.PlayerState
import io.github.drnagel.rustreamtv.ffi.SettingsState
import io.github.drnagel.rustreamtv.ffi.StreamItem
import io.github.drnagel.rustreamtv.ffi.TitleCard
import io.github.drnagel.rustreamtv.ffi.TitlePrefs
import io.github.drnagel.rustreamtv.ffi.TorrentInfo
import io.github.drnagel.rustreamtv.ffi.clearTorrentCache as coreClearTorrentCache
import io.github.drnagel.rustreamtv.ffi.deleteAllDownloads as coreDeleteAllDownloads
import io.github.drnagel.rustreamtv.ffi.deleteDownload as coreDeleteDownload
import io.github.drnagel.rustreamtv.ffi.discoverMore as coreDiscoverMore
import io.github.drnagel.rustreamtv.ffi.downloadStream
import io.github.drnagel.rustreamtv.ffi.hasDownloaded as coreHasDownloaded
import io.github.drnagel.rustreamtv.ffi.installAddon
import io.github.drnagel.rustreamtv.ffi.listDownloads
import io.github.drnagel.rustreamtv.ffi.loadChapters as coreLoadChapters
import io.github.drnagel.rustreamtv.ffi.loadHome
import io.github.drnagel.rustreamtv.ffi.markEpisodeWatched as coreMarkEpisodeWatched
import io.github.drnagel.rustreamtv.ffi.markSeasonWatched as coreMarkSeasonWatched
import io.github.drnagel.rustreamtv.ffi.markWatched as coreMarkWatched
import io.github.drnagel.rustreamtv.ffi.moveAddon as coreMoveAddon
import io.github.drnagel.rustreamtv.ffi.openDiscover as coreOpenDiscover
import io.github.drnagel.rustreamtv.ffi.openEpisode as coreOpenEpisode
import io.github.drnagel.rustreamtv.ffi.openTitle
import io.github.drnagel.rustreamtv.ffi.playNext as corePlayNext
import io.github.drnagel.rustreamtv.ffi.playStream
import io.github.drnagel.rustreamtv.ffi.playUrl
import io.github.drnagel.rustreamtv.ffi.playerEnded as corePlayerEnded
import io.github.drnagel.rustreamtv.ffi.playerLoaded as corePlayerLoaded
import io.github.drnagel.rustreamtv.ffi.playerPaused as corePlayerPaused
import io.github.drnagel.rustreamtv.ffi.playerSeek as corePlayerSeek
import io.github.drnagel.rustreamtv.ffi.playerTime as corePlayerTime
import io.github.drnagel.rustreamtv.ffi.playingPrefs as corePlayingPrefs
import io.github.drnagel.rustreamtv.ffi.rememberAudio as coreRememberAudio
import io.github.drnagel.rustreamtv.ffi.rememberSpeed as coreRememberSpeed
import io.github.drnagel.rustreamtv.ffi.rememberSubtitles as coreRememberSubtitles
import io.github.drnagel.rustreamtv.ffi.removeFromContinueWatching as coreRemoveFromContinueWatching
import io.github.drnagel.rustreamtv.ffi.search as coreSearch
import io.github.drnagel.rustreamtv.ffi.seeAll as coreSeeAll
import io.github.drnagel.rustreamtv.ffi.selectDiscover as coreSelectDiscover
import io.github.drnagel.rustreamtv.ffi.setAddonEnabled as coreSetAddonEnabled
import io.github.drnagel.rustreamtv.ffi.setDownloadLimit as coreSetDownloadLimit
import io.github.drnagel.rustreamtv.ffi.setInLibrary as coreSetInLibrary
import io.github.drnagel.rustreamtv.ffi.startCore
import io.github.drnagel.rustreamtv.ffi.startTorrentServer
import io.github.drnagel.rustreamtv.ffi.stopDownload as coreStopDownload
import io.github.drnagel.rustreamtv.ffi.userActive as coreUserActive
import io.github.drnagel.rustreamtv.ffi.stopPlayback as coreStopPlayback
import io.github.drnagel.rustreamtv.ffi.torrentStatus as coreTorrentStatus
import io.github.drnagel.rustreamtv.ffi.uninstallAddon
import io.github.drnagel.rustreamtv.ffi.updateSettings as coreUpdateSettings
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * Wraps the Rust core. The core calls [CoreListener] from its own threads; the state is
 * published as [StateFlow]s, which are safe to update from any thread.
 */
object CoreRepository : CoreListener {
    private const val TAG = "RustreamCore"

    /** Tamaños de caché de torrents que se pueden elegir en Ajustes, en MB. */
    val CACHE_SIZES_MB = listOf(4096, 4608, 5120)

    /** Espacio que la caché nunca toma: lo necesita el sistema (actualizaciones, bases de datos, logs). */
    private const val RESERVED_FOR_SYSTEM = 1024L * 1024 * 1024

    /** `st_blocks` cuenta siempre bloques de 512 bytes. */
    private const val STAT_BLOCK = 512L

    /** Lo mínimo que se le deja a la caché aunque el espacio libre sea muy poco. */
    private const val MIN_CACHE_BYTES = 256L * 1024 * 1024
    private const val PREFS = "rustreamtv"
    private const val PREF_CACHE_MB = "torrent_cache_mb"

    private val cacheSizeState = MutableStateFlow(CACHE_SIZES_MB.first())

    /** El tamaño elegido; el servidor lo toma al arrancar la app. */
    val cacheSizeMb: StateFlow<Int> = cacheSizeState.asStateFlow()

    private val cacheLimitState = MutableStateFlow(0L)

    /** El límite que usa ahora el servidor, en bytes: puede ser menor si falta espacio. */
    val cacheLimit: StateFlow<Long> = cacheLimitState.asStateFlow()

    private val homeState = MutableStateFlow(HomeState(LoadStatus.LOADING, emptyList(), emptyList()))
    val home: StateFlow<HomeState> = homeState.asStateFlow()

    private val searchState = MutableStateFlow(HomeState(LoadStatus.LOADING, emptyList(), emptyList()))
    val search: StateFlow<HomeState> = searchState.asStateFlow()

    private val libraryState = MutableStateFlow<List<TitleCard>>(emptyList())
    val library: StateFlow<List<TitleCard>> = libraryState.asStateFlow()

    private val addonsState = MutableStateFlow<List<AddonItem>>(emptyList())
    val addons: StateFlow<List<AddonItem>> = addonsState.asStateFlow()

    private val discoverState = MutableStateFlow<DiscoverState?>(null)
    val discover: StateFlow<DiscoverState?> = discoverState.asStateFlow()

    private val settingsState = MutableStateFlow<SettingsState?>(null)
    val settings: StateFlow<SettingsState?> = settingsState.asStateFlow()

    /** What was last searched, so Search shows it again when the user comes back. */
    val lastSearch = MutableStateFlow("")

    private val detailsState = MutableStateFlow<DetailsState?>(null)
    val details: StateFlow<DetailsState?> = detailsState.asStateFlow()

    private val startError = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = startError.asStateFlow()

    fun start(context: Context) {
        try {
            val dir = File(context.filesDir, "core").apply { mkdirs() }
            startCore(dir.absolutePath, this)
            startTorrents(context)
            loadHome()
            // Debug builds only: the test addon (see PLAN.md).
            if (BuildConfig.DEBUG && BuildConfig.DEV_ADDON_URL.isNotEmpty()) {
                installAddon(BuildConfig.DEV_ADDON_URL)
            }
        } catch (e: CoreException) {
            Log.e(TAG, "Couldn't start the core", e)
            startError.value = e.message ?: e.toString()
        }
    }

    /**
     * The torrent cache goes to the app's external files folder (not cacheDir, which the
     * system can clear in the middle of a download), limited to the size chosen in Settings, never more than 80%
     * of the free space and always leaving [RESERVED_FOR_SYSTEM] free (PLAN.md, Torrent cache). The server empties
     * it when it starts.
     */
    private fun startTorrents(context: Context) {
        val dir = torrentDir(context).apply { mkdirs() }
        val free = dir.usableSpace + cacheUsed(context)
        cacheSizeState.value = prefs(context).getInt(PREF_CACHE_MB, CACHE_SIZES_MB.first())
        // Con poco espacio (una caja de 4 GiB) el 80 % no alcanza: el sistema se quedaba sin lugar y
        // la descarga fallaba con ENOSPC. Se deja siempre una reserva libre.
        val limit = minOf(cacheSizeState.value * 1024L * 1024, free * 8 / 10, free - RESERVED_FOR_SYSTEM)
            .coerceAtLeast(MIN_CACHE_BYTES)
        cacheLimitState.value = limit
        try {
            startTorrentServer(dir.absolutePath, limit.toULong())
        } catch (e: CoreException) {
            // Without the server, torrents show as not playable; direct links still work.
            Log.e(TAG, "Couldn't start the torrent server", e)
        }
    }

    private fun torrentDir(context: Context) =
        File(context.getExternalFilesDir(null) ?: context.filesDir, "torrents")

    /**
     * Lo que ocupa la caché de verdad, en bytes: un archivo a medio bajar ya tiene su tamaño final,
     * pero con huecos. Recorre la carpeta: no llamar desde el hilo de la interfaz.
     */
    fun cacheUsed(context: Context): Long = torrentDir(context).walkBottomUp().filter { it.isFile }
        .sumOf { runCatching { Os.lstat(it.path).st_blocks * STAT_BLOCK }.getOrDefault(0L) }

    internal fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun setCacheSize(context: Context, megabytes: Int) {
        prefs(context).edit().putInt(PREF_CACHE_MB, megabytes).apply()
        cacheSizeState.value = megabytes
    }

    /** Empties the torrent cache, e.g. after a while in the background. */
    fun clearTorrentCache() = coreClearTorrentCache()

    /** Baja una fuente antes de verla; queda hasta que se la borra (PLAN.md, Downloads). */
    fun download(stream: StreamItem) = call("download the stream ${stream.index}") { downloadStream(stream.index) }

    fun stopDownload(key: String) = coreStopDownload(key)

    /** Borra lo bajado de una fuente, pedido a mano o no. */
    fun deleteDownload(key: String) = coreDeleteDownload(key)

    fun deleteAllDownloads() = coreDeleteAllDownloads()

    /** Se tocó el control: las descargas van más despacio un momento, para no trabar los menús. */
    fun userActive() = coreUserActive()

    /** Las descargas pedidas a mano y cómo van. */
    fun downloads(): List<DownloadItem> = listDownloads()

    /** Si hay algo bajado de esa fuente, aunque no se haya pedido a mano. */
    fun hasDownloaded(key: String): Boolean = coreHasDownloaded(key)

    /** Peers, speed and progress of the torrent being played, or null if it isn't one. */
    fun torrentStatus(): TorrentInfo? = coreTorrentStatus()

    /** Límite de bajada de los torrents en bytes por segundo. */
    fun setDownloadLimit(bytesPerSecond: Long) =
        coreSetDownloadLimit(bytesPerSecond.coerceIn(1, Int.MAX_VALUE.toLong()).toUInt())

    fun open(card: TitleCard) = open(card.kind, card.id)

    fun open(kind: String, id: String) {
        try {
            openTitle(kind, id)
        } catch (e: CoreException) {
            Log.e(TAG, "Couldn't open $kind/$id", e)
        }
    }

    fun openEpisode(videoId: String) = call("open episode $videoId") { coreOpenEpisode(videoId) }

    fun setInLibrary(inLibrary: Boolean) = call("change the library") { coreSetInLibrary(inLibrary) }

    fun markWatched(watched: Boolean) = call("mark as watched") { coreMarkWatched(watched) }

    fun markWatched(episode: Episode, watched: Boolean) =
        call("mark ${episode.videoId} as watched") { coreMarkEpisodeWatched(episode.videoId, watched) }

    fun markSeasonWatched(season: Int, watched: Boolean) =
        call("mark season $season as watched") { coreMarkSeasonWatched(season.toUInt(), watched) }

    fun removeFromContinueWatching(card: TitleCard) =
        call("remove ${card.id} from Continue watching") { coreRemoveFromContinueWatching(card.id) }

    fun search(query: String) {
        if (query.isBlank()) return
        lastSearch.value = query.trim()
        call("search") { coreSearch(query) }
    }

    fun openDiscover() = call("open discover") { coreOpenDiscover() }

    fun seeAll(row: CatalogRow) =
        call("see all ${row.catalogId}") { coreSeeAll(row.addonUrl, row.kind, row.catalogId) }

    fun selectDiscover(pick: DiscoverPick, index: Int) =
        call("pick $pick $index") { coreSelectDiscover(pick, index.toUInt()) }

    fun discoverMore() = call("load more") { coreDiscoverMore() }

    fun updateSettings(settings: SettingsState) = call("save the settings") { coreUpdateSettings(settings) }

    private val addonInstallState = MutableStateFlow<AddonInstall?>(null)

    /** Cómo va la última instalación pedida desde Addons; null si no hay nada que mostrar. */
    val addonInstall: StateFlow<AddonInstall?> = addonInstallState.asStateFlow()

    /** Installs an addon from its manifest URL; the result arrives in [addonInstall]. */
    fun install(url: String) {
        try {
            installAddon(url)
        } catch (e: CoreException) {
            addonInstallState.value = AddonInstall.Failed(e.message ?: e.toString())
        }
    }

    fun clearAddonInstall() {
        addonInstallState.value = null
    }

    fun setAddonEnabled(addon: AddonItem, enabled: Boolean) =
        call("enable or disable ${addon.url}") { coreSetAddonEnabled(addon.url, enabled) }

    fun moveAddon(addon: AddonItem, down: Boolean) =
        call("move ${addon.url}") { coreMoveAddon(addon.url, down) }

    fun uninstall(addon: AddonItem) = call("uninstall ${addon.url}") { uninstallAddon(addon.url) }

    private inline fun call(what: String, action: () -> Unit) {
        try {
            action()
        } catch (e: CoreException) {
            Log.w(TAG, "Couldn't $what", e)
        }
    }

    /** Starts playing [stream] (progress is saved); null if it can't be played yet. */
    fun play(stream: StreamItem): PlaybackStart? =
        try {
            playerStateFlow.value = null
            playStream(stream.index)
        } catch (e: CoreException) {
            Log.w(TAG, "Can't play stream ${stream.index}", e)
            null
        }

    /** Debug builds: plays [url] as a stream of [kind]/[id], so the core saves its progress. */
    fun playUrlFor(kind: String, id: String, videoId: String?, url: String): PlaybackStart? =
        try {
            playerStateFlow.value = null
            playUrl(kind, id, videoId, url)
        } catch (e: CoreException) {
            Log.w(TAG, "Can't play $url", e)
            null
        }

    /**
     * Goes on to the next episode, with a source like this one in the language of [audio]. Returns
     * how to play it, or null when its streams were opened on the details page instead (or there's
     * none).
     */
    fun playNext(audio: AudioChoice?): PlaybackStart? =
        try {
            playerStateFlow.value = null
            corePlayNext(audio)
        } catch (e: CoreException) {
            Log.w(TAG, "Can't play the next episode", e)
            null
        }

    private val playerStateFlow = MutableStateFlow<PlayerState?>(null)
    val player: StateFlow<PlayerState?> = playerStateFlow.asStateFlow()

    /** Lo que se eligió antes para el título (o la serie) que se reproduce. */
    fun playingPrefs(): TitlePrefs = corePlayingPrefs()

    fun rememberAudio(choice: AudioChoice) = coreRememberAudio(choice)

    fun rememberSubtitles(language: String) = coreRememberSubtitles(language)

    fun rememberSpeed(speed: Float) = coreRememberSpeed(speed)

    /** Lee los capítulos del archivo; los tramos para saltar llegan en [player]. */
    fun loadChapters() = call("read the chapters") { coreLoadChapters() }

    fun playerLoaded() = call("send the video params") { corePlayerLoaded() }

    fun playerTime(timeMs: Long, durationMs: Long) =
        call("save the progress") { corePlayerTime(timeMs.toULong(), durationMs.toULong()) }

    fun playerSeek(timeMs: Long, durationMs: Long) =
        call("save the seek") { corePlayerSeek(timeMs.toULong(), durationMs.toULong()) }

    fun playerPaused(paused: Boolean) = call("save the pause") { corePlayerPaused(paused) }

    fun playerEnded() = call("end the playback") { corePlayerEnded() }

    fun stopPlayback() {
        playerStateFlow.value = null
        call("stop the playback") { coreStopPlayback() }
    }

    override fun homeChanged(state: HomeState) {
        homeState.value = state
    }

    override fun detailsChanged(state: DetailsState) {
        detailsState.value = state
    }

    override fun searchChanged(state: HomeState) {
        searchState.value = state
    }

    override fun libraryChanged(items: List<TitleCard>) {
        libraryState.value = items
    }

    override fun addonsChanged(addons: List<AddonItem>) {
        addonsState.value = addons
    }

    override fun addonInstallChanged(state: AddonInstall) {
        addonInstallState.value = state
    }

    override fun discoverChanged(state: DiscoverState) {
        discoverState.value = state
    }

    override fun settingsChanged(settings: SettingsState) {
        settingsState.value = settings
    }

    override fun playerChanged(state: PlayerState) {
        playerStateFlow.value = state
    }
}
