package io.github.drnagel.rustreamtv.core

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.os.SystemClock
import android.util.Log
import io.github.drnagel.rustreamtv.BuildConfig
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import org.json.JSONObject

/** Una versión nueva publicada en GitHub, con su APK. */
data class Release(val version: String, val url: String, val size: Long, val sha256: String?)

/** Qué se le muestra al usuario sobre las actualizaciones. */
sealed interface UpdateState {
    data object Idle : UpdateState
    data object Checking : UpdateState
    data object UpToDate : UpdateState
    data class Available(val release: Release) : UpdateState
    data class Downloading(val release: Release, val percent: Int) : UpdateState
    /** Android pide la confirmación (se puede volver a pedir si se cerró sin contestar). */
    data class Confirming(val release: Release) : UpdateState
    /** [release]: para reintentar la instalación; sin ella, lo que falló fue la búsqueda. */
    data class Failed(val reason: Reason, val detail: String?, val release: Release?) : UpdateState

    enum class Reason { CHECK, DOWNLOAD, CORRUPT, STORAGE, SIGNATURE, INSTALL }
}

/**
 * Actualizaciones, con el mismo criterio que el escritorio: un rato después de abrir la app se
 * mira el último release de GitHub (se puede desactivar) y, si el usuario quiere, se baja el APK,
 * se verifica su SHA-256 y se le pasa a Android, que siempre pide confirmación. Android además
 * exige que esté firmado con la misma clave que la app instalada.
 */
object Updates {
    private const val TAG = "RustreamUpdates"
    private const val PREFS = "rustreamtv"
    private const val PREF_AUTO = "check_updates"
    /** Espera desde que se abre la app hasta buscar, para no demorar el inicio. */
    private const val CHECK_DELAY_MS = 15_000L
    /** En la TV la app puede quedar abierta días: al volver a ella se busca de nuevo. */
    private const val CHECK_EVERY_MS = 12 * 60 * 60 * 1000L

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val current = MutableStateFlow<UpdateState>(UpdateState.Idle)
    val state: StateFlow<UpdateState> = current.asStateFlow()
    private val autoState = MutableStateFlow(true)
    val automatic: StateFlow<Boolean> = autoState.asStateFlow()

    private var checkedAt = 0L
    private var job: Job? = null

    private fun prefs(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    /** La app pasó al frente: busca sola si hace rato que no lo hace. */
    fun onForeground(context: Context) {
        autoState.value = prefs(context).getBoolean(PREF_AUTO, true)
        val now = SystemClock.elapsedRealtime()
        if (!autoState.value || job?.isActive == true || (checkedAt > 0 && now - checkedAt < CHECK_EVERY_MS)) return
        checkedAt = now
        job = scope.launch {
            delay(CHECK_DELAY_MS)
            search(manual = false)
        }
    }

    fun setAutomatic(context: Context, on: Boolean) {
        prefs(context).edit().putBoolean(PREF_AUTO, on).apply()
        autoState.value = on
    }

    /** Lo pidió el usuario: se informa también si no hay nada nuevo o si falla. */
    fun check() {
        if (busy()) return
        job?.cancel()
        current.value = UpdateState.Checking
        job = scope.launch { search(manual = true) }
    }

    private fun busy() = current.value.let { it is UpdateState.Checking || it is UpdateState.Downloading }

    private fun search(manual: Boolean) {
        try {
            val release = latest()
            when {
                release != null && isNewer(release.version, BuildConfig.VERSION_NAME) ->
                    current.value = UpdateState.Available(release)
                manual -> current.value = UpdateState.UpToDate
            }
        } catch (e: Exception) {
            Log.w(TAG, "couldn't check for updates", e)
            if (manual) current.value = UpdateState.Failed(UpdateState.Reason.CHECK, e.message, null)
        }
    }

    /** El último release, o `null` si no trae el APK de RustreamTV. */
    private fun latest(): Release? {
        val connection = connect(BuildConfig.UPDATE_URL, accept = "application/vnd.github+json")
        val text = try {
            connection.inputStream.bufferedReader().use { it.readText() }
        } finally {
            connection.disconnect()
        }
        return parseRelease(text)
    }

    private fun connect(url: String, accept: String = "*/*"): HttpURLConnection {
        val connection = URL(url).openConnection() as HttpURLConnection
        connection.connectTimeout = 15_000
        connection.readTimeout = 30_000
        connection.setRequestProperty("User-Agent", "RustreamTV/${BuildConfig.VERSION_NAME}")
        connection.setRequestProperty("Accept", accept)
        if (connection.responseCode != HttpURLConnection.HTTP_OK) {
            connection.disconnect()
            throw IOException("HTTP ${connection.responseCode}")
        }
        return connection
    }

    /** Baja el APK, lo verifica y le pide a Android que lo instale. */
    fun install(context: Context, release: Release) {
        if (busy()) return
        job?.cancel()
        current.value = UpdateState.Downloading(release, 0)
        val app = context.applicationContext
        job = scope.launch {
            val installer = app.packageManager.packageInstaller
            // Lo que quedó de un intento anterior.
            installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } }
            var id = -1
            var step = UpdateState.Reason.INSTALL
            try {
                val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
                params.setAppPackageName(app.packageName)
                if (release.size > 0) params.setSize(release.size)
                id = installer.createSession(params)
                installer.openSession(id).use { session ->
                    step = UpdateState.Reason.DOWNLOAD
                    // Se escribe directo en la sesión de instalación: así no hace falta lugar
                    // para otra copia del archivo.
                    val sha256 = download(release, session)
                    if (release.sha256 != null && !sha256.equals(release.sha256, ignoreCase = true)) {
                        step = UpdateState.Reason.CORRUPT
                        throw IOException("wrong SHA-256: $sha256")
                    }
                    step = UpdateState.Reason.INSTALL
                    current.value = UpdateState.Confirming(release)
                    session.commit(statusIntent(app, id).intentSender)
                }
            } catch (e: Exception) {
                Log.w(TAG, "couldn't update", e)
                if (id >= 0) runCatching { installer.abandonSession(id) }
                current.value = UpdateState.Failed(step, e.message, release)
            }
        }
    }

    private fun download(release: Release, session: PackageInstaller.Session): String {
        val digest = MessageDigest.getInstance("SHA-256")
        val connection = connect(release.url)
        try {
            connection.inputStream.use { input ->
                session.openWrite("RustreamTV.apk", 0, if (release.size > 0) release.size else -1).use { output ->
                    val buffer = ByteArray(64 * 1024)
                    var done = 0L
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        output.write(buffer, 0, read)
                        digest.update(buffer, 0, read)
                        done += read
                        if (release.size > 0) {
                            val percent = (done * 100 / release.size).toInt().coerceAtMost(100)
                            current.value = UpdateState.Downloading(release, percent)
                        }
                    }
                    if (release.size > 0 && done != release.size) throw IOException("incomplete download")
                    session.fsync(output)
                }
            }
        } finally {
            connection.disconnect()
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }

    private fun statusIntent(context: Context, id: Int): PendingIntent {
        // Android completa este aviso con el resultado, así que tiene que poder modificarlo.
        val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
        return PendingIntent.getBroadcast(
            context,
            id,
            Intent(context, UpdateReceiver::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or mutable,
        )
    }

    /** Lo que contestó Android. Si se instaló, el proceso se cierra antes de llegar acá. */
    internal fun onInstallStatus(status: Int, message: String?) {
        val release = (current.value as? UpdateState.Confirming)?.release ?: return
        current.value = when (status) {
            PackageInstaller.STATUS_SUCCESS -> UpdateState.UpToDate
            // Se canceló: se puede volver a intentar.
            PackageInstaller.STATUS_FAILURE_ABORTED -> UpdateState.Available(release)
            PackageInstaller.STATUS_FAILURE_STORAGE ->
                UpdateState.Failed(UpdateState.Reason.STORAGE, message, release)
            PackageInstaller.STATUS_FAILURE_CONFLICT, PackageInstaller.STATUS_FAILURE_INCOMPATIBLE ->
                UpdateState.Failed(UpdateState.Reason.SIGNATURE, message, release)
            else -> UpdateState.Failed(UpdateState.Reason.INSTALL, message, release)
        }
    }

    internal fun parseRelease(json: String): Release? {
        val release = JSONObject(json)
        val version = release.getString("tag_name").removePrefix("v")
        val assets = release.optJSONArray("assets") ?: return null
        for (i in 0 until assets.length()) {
            val asset = assets.getJSONObject(i)
            val name = asset.getString("name")
            if (!name.startsWith("RustreamTV-") || !name.endsWith(".apk")) continue
            return Release(
                version = version,
                url = asset.getString("browser_download_url"),
                size = asset.optLong("size"),
                sha256 = asset.optString("digest").takeIf { it.startsWith("sha256:") }?.removePrefix("sha256:"),
            )
        }
        return null
    }

    /** Compara versiones "1.2.3" número por número. */
    internal fun isNewer(candidate: String, installed: String): Boolean {
        fun parts(v: String): List<Int>? = v.split(".").map { it.toIntOrNull() ?: return null }
        val a = parts(candidate) ?: return false
        val b = parts(installed) ?: return false
        for (i in 0 until maxOf(a.size, b.size)) {
            val diff = a.getOrElse(i) { 0 }.compareTo(b.getOrElse(i) { 0 })
            if (diff != 0) return diff > 0
        }
        return false
    }
}

/** Recibe de Android cómo va la instalación; si hace falta, abre la pantalla de confirmación. */
class UpdateReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            @Suppress("DEPRECATION")
            val confirm = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT) ?: return
            try {
                context.startActivity(confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            } catch (e: Exception) {
                Log.w("RustreamUpdates", "couldn't ask for confirmation", e)
                Updates.onInstallStatus(PackageInstaller.STATUS_FAILURE, e.message)
            }
            return
        }
        Updates.onInstallStatus(status, intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE))
    }
}
