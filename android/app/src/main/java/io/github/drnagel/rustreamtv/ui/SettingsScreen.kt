package io.github.drnagel.rustreamtv.ui

import android.app.Activity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.BuildConfig
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.core.UpdateState
import io.github.drnagel.rustreamtv.core.Updates
import io.github.drnagel.rustreamtv.ffi.StorageInfo
import java.text.NumberFormat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** El ancho de la columna de ajustes: más ancha, lo elegido queda lejos de su nombre. */
private val ColumnWidth = 680.dp

/**
 * Ajustes, en secciones como los del escritorio: cada renglón dice qué es y, a la derecha, lo
 * elegido. OK abre la lista de opciones o cambia el interruptor.
 */
@Composable
fun SettingsScreen() {
    val current by CoreRepository.settings.collectAsStateWithLifecycle()
    val settings = current
    if (settings == null) {
        Message(stringResource(R.string.loading))
        return
    }
    val context = LocalContext.current
    // Al entrar desde el menú, el foco va arriba de todo (o a donde estaba).
    val first = remember { FocusRequester() }
    LazyColumn(
        modifier = Modifier.fillMaxSize().focusRestorer(first),
        contentPadding = PaddingValues(horizontal = 48.dp, vertical = 32.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item { Text(stringResource(R.string.menu_settings), style = MaterialTheme.typography.headlineSmall) }

        // Arriba de todo: si hay una versión nueva, el aviso del menú trae acá.
        item { UpdateItem(Modifier.focusRequester(first)) }
        item {
            val automatic by Updates.automatic.collectAsStateWithLifecycle()
            SwitchRow(stringResource(R.string.update_automatic), null, automatic) {
                Updates.setAutomatic(context, !automatic)
            }
        }

        item { Section(R.string.interface_section) }
        item { InterfaceLanguageRow() }

        item { Section(R.string.player) }
        item {
            SwitchRow(
                stringResource(R.string.binge_watching),
                stringResource(R.string.binge_watching_help),
                settings.bingeWatching,
            ) { CoreRepository.updateSettings(settings.copy(bingeWatching = !settings.bingeWatching)) }
        }
        item {
            LanguageRow(R.string.audio_language, R.string.audio_language_help, settings.audioLanguage) {
                CoreRepository.updateSettings(settings.copy(audioLanguage = it))
            }
        }

        item { Section(R.string.subtitles) }
        item {
            LanguageRow(R.string.subtitles_language, R.string.subtitles_language_help, settings.subtitlesLanguage) {
                CoreRepository.updateSettings(settings.copy(subtitlesLanguage = it))
            }
        }
        item {
            PercentRow(R.string.subtitles_size, SUBTITLE_SIZES, settings.subtitlesSize.toInt()) {
                CoreRepository.updateSettings(settings.copy(subtitlesSize = it.toUByte()))
            }
        }
        item {
            PercentRow(R.string.subtitles_offset, SUBTITLE_OFFSETS, settings.subtitlesOffset.toInt()) {
                CoreRepository.updateSettings(settings.copy(subtitlesOffset = it.toUByte()))
            }
        }
        item {
            val style by SubtitleStyle.current.collectAsStateWithLifecycle()
            ChoiceRow(
                stringResource(R.string.subtitles_color),
                null,
                SubtitleColor.entries.map { stringResource(it.label) },
                style.color.ordinal,
            ) { SubtitleStyle.set(context, style.copy(color = SubtitleColor.entries[it])) }
        }
        item {
            val style by SubtitleStyle.current.collectAsStateWithLifecycle()
            ChoiceRow(
                stringResource(R.string.subtitles_background),
                null,
                SubtitleBackground.entries.map { stringResource(it.label) },
                style.background.ordinal,
            ) { SubtitleStyle.set(context, style.copy(background = SubtitleBackground.entries[it])) }
        }

        item { Section(R.string.torrents) }
        item { TorrentDiskRow() }
        item { CacheSize() }
        item { FreeSpace() }
        item { Downloads() }

        item { Section(R.string.about) }
        item {
            Column(Modifier.width(ColumnWidth), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(stringResource(R.string.version, BuildConfig.VERSION_NAME), fontWeight = FontWeight.SemiBold)
                Text(stringResource(R.string.about_text), fontSize = 13.sp, color = Palette.Muted)
            }
        }
    }
}

private val SUBTITLE_SIZES = listOf(75, 100, 125, 150, 200)
private val SUBTITLE_OFFSETS = listOf(0, 5, 10, 15, 20)

@Composable
private fun Section(title: Int) {
    Text(
        stringResource(title),
        style = MaterialTheme.typography.titleMedium,
        fontWeight = FontWeight.Bold,
        modifier = Modifier.padding(top = 18.dp, bottom = 2.dp),
    )
}

/** Un renglón: nombre y explicación a la izquierda, y a la derecha [trailing]. */
@Composable
private fun SettingRow(
    title: String,
    help: String?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    trailing: @Composable () -> Unit,
) {
    FocusPanel(onClick = onClick, modifier = modifier.width(ColumnWidth)) {
        Row(
            Modifier.heightIn(min = 46.dp).padding(horizontal = 16.dp, vertical = 9.dp),
            horizontalArrangement = Arrangement.spacedBy(20.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TitleAndHelp(title, help, Modifier.weight(1f))
            trailing()
        }
    }
}

@Composable
private fun SwitchRow(title: String, help: String?, on: Boolean, onClick: () -> Unit) =
    SettingRow(title, help, onClick) { Switch(on) }

/** Un ajuste con varias opciones: OK abre la lista, pegada al borde derecho del renglón. */
@Composable
private fun ChoiceRow(
    title: String,
    help: String?,
    options: List<String>,
    selected: Int,
    modifier: Modifier = Modifier,
    onPick: (Int) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box(Modifier.width(ColumnWidth)) {
        SettingRow(title, help, onClick = { open = true }, modifier = modifier) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(options.getOrNull(selected).orEmpty(), fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                StrokeIcon(Icons.CHEVRON_DOWN, Palette.Soft, 12.dp)
            }
        }
        if (open) {
            DropdownList(options, selected, 240.dp, Alignment.TopEnd, onPick) { open = false }
        }
    }
}

/** El idioma de la interfaz. Los nombres van en su propio idioma, para encontrar el de uno. */
@Composable
private fun InterfaceLanguageRow() {
    val activity = LocalContext.current as? Activity ?: return
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        if (!InterfaceLanguage.reopening) return@LaunchedEffect
        InterfaceLanguage.reopening = false
        // La primera vez, la lista manda el foco a su primer renglón; ya adentro, no.
        repeat(2) {
            withFrameNanos { }
            runCatching { focus.requestFocus() }
        }
    }
    val current = remember { InterfaceLanguage.current(activity) }
    ChoiceRow(
        stringResource(R.string.interface_language),
        stringResource(R.string.interface_language_help),
        InterfaceLanguage.entries.map {
            when (it) {
                InterfaceLanguage.AUTOMATIC -> stringResource(R.string.language_default)
                InterfaceLanguage.ENGLISH -> "English"
                InterfaceLanguage.SPANISH -> "Español"
            }
        },
        current.ordinal,
        Modifier.focusRequester(focus),
    ) { InterfaceLanguage.set(activity, InterfaceLanguage.entries[it]) }
}

@Composable
private fun PercentRow(title: Int, options: List<Int>, selected: Int, onPick: (Int) -> Unit) =
    ChoiceRow(stringResource(title), null, options.map { "$it%" }, options.indexOf(selected)) { onPick(options[it]) }

/** A setting with one language to choose, or "Automatic" (null). */
@Composable
private fun LanguageRow(title: Int, help: Int, selected: String?, onPick: (String?) -> Unit) {
    val codes = listOf<String?>(null) + LANGUAGES.map { it.first }
    val names = codes.map { it?.let(::languageName) ?: stringResource(R.string.language_default) }
    ChoiceRow(stringResource(title), stringResource(help), names, codes.indexOf(selected)) { onPick(codes[it]) }
}

/** Dónde guardar los torrents; solo aparece si hay un USB o una tarjeta. */
@Composable
private fun TorrentDiskRow() {
    val context = LocalContext.current
    // Se revisa cada tanto: el USB se puede conectar o sacar con Ajustes abierto.
    val disks by produceState(emptyList<CoreRepository.TorrentDisk>()) {
        while (true) {
            value = withContext(Dispatchers.IO) { CoreRepository.torrentDisks(context) }
            delay(3_000)
        }
    }
    var chosen by remember { mutableStateOf(CoreRepository.chosenDisk(context)) }
    // Con el USB elegido desconectado también aparece, para poder volver al del equipo.
    if (disks.isEmpty() || (disks.size < 2 && chosen.isEmpty())) return
    val missing = disks.none { it.id == chosen }
    ChoiceRow(
        stringResource(R.string.torrent_disk),
        stringResource(if (missing) R.string.torrent_disk_missing else R.string.torrent_disk_note),
        disks.map {
            stringResource(
                R.string.torrent_disk_free,
                it.name ?: stringResource(if (it.id.isEmpty()) R.string.torrent_disk_device else R.string.torrent_disk_usb),
                gigabytes(it.free),
            )
        },
        // Sin el disco elegido se usa el del equipo, que es el primero.
        disks.indexOfFirst { it.id == chosen }.coerceAtLeast(0),
    ) {
        chosen = disks[it].id
        CoreRepository.setTorrentDisk(context, chosen)
    }
}

/** El espacio del disco de los torrents, medido cada tanto mientras se ve la pantalla. */
@Composable
private fun rememberStorage(): StorageInfo? {
    var info by remember { mutableStateOf<StorageInfo?>(null) }
    LaunchedEffect(Unit) {
        while (true) {
            info = withContext(Dispatchers.IO) { CoreRepository.storageInfo() }
            delay(3_000)
        }
    }
    return info
}

/** El tamaño máximo de la caché de torrents. */
@Composable
private fun CacheSize() {
    val context = LocalContext.current
    val selected by CoreRepository.cacheSizeMb.collectAsStateWithLifecycle()
    val limit = rememberStorage()?.limit
    val sizes = CoreRepository.CACHE_SIZES_MB
    ChoiceRow(
        stringResource(R.string.cache_size),
        limit?.let { stringResource(R.string.cache_size_note, gigabytes(it.toLong())) },
        sizes.map { if (it == 0) stringResource(R.string.language_default) else gigabytes(it * 1024L * 1024) },
        sizes.indexOf(selected),
    ) { CoreRepository.setCacheSize(context, sizes[it]) }
}

/** Cuánto queda libre y cuánto ocupan los torrents; OK los borra (menos lo que se esté usando). */
@Composable
private fun FreeSpace() {
    val info = rememberStorage()
    SettingRow(
        title = stringResource(R.string.cache_free),
        help = info?.let {
            stringResource(R.string.cache_used, gigabytes(it.free.toLong()), gigabytes(it.used.toLong()))
        },
        onClick = { CoreRepository.clearTorrentCache() },
    ) {
        Text(
            stringResource(R.string.cache_free_action),
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
            color = Palette.Accent,
        )
    }
}

/** Lo que se bajó a mano para ver después, si hay algo: cuánto ocupa, y OK lo borra (pregunta antes). */
@Composable
private fun Downloads() {
    var used by remember { mutableStateOf<Long?>(null) }
    var asking by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        while (true) {
            val all = withContext(Dispatchers.IO) { CoreRepository.downloads() }
            // Si se acaban de borrar, la fila sigue (en 0): tiene el foco.
            if (all.isNotEmpty() || used != null) used = all.sumOf { it.bytes.toLong() }
            delay(1_000)
        }
    }
    val bytes = used ?: return
    val delete = stringResource(R.string.downloads_delete)
    Box {
        SettingRow(
            title = stringResource(R.string.downloads),
            help = stringResource(R.string.downloads_used, gigabytes(bytes)),
            onClick = { asking = true },
        ) {
            Text(delete, fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Palette.Accent)
        }
        if (asking) {
            DropdownList(
                listOf(stringResource(R.string.cancel), delete),
                selected = -1,
                width = 260.dp,
                alignment = Alignment.TopEnd,
                drop = 58.dp,
                onPick = { if (it == 1) CoreRepository.deleteAllDownloads() },
                onClose = { asking = false },
            )
        }
    }
}

/**
 * La versión instalada y las actualizaciones: un solo renglón que hace lo que corresponda (buscar,
 * instalar, reintentar), así el foco se queda en él mientras cambia.
 */
@Composable
private fun UpdateItem(modifier: Modifier) {
    val context = LocalContext.current
    val state by Updates.state.collectAsStateWithLifecycle()
    val message: String
    val action: Int?
    val run: () -> Unit
    when (val s = state) {
        UpdateState.Idle, UpdateState.Checking, UpdateState.UpToDate -> {
            message = when (s) {
                UpdateState.Checking -> stringResource(R.string.update_checking)
                UpdateState.UpToDate -> stringResource(R.string.update_none)
                else -> stringResource(R.string.version, BuildConfig.VERSION_NAME)
            }
            action = if (s == UpdateState.Checking) null else R.string.update_check
            run = { Updates.check() }
        }
        is UpdateState.Available -> {
            message = stringResource(R.string.update_available, s.release.version, BuildConfig.VERSION_NAME)
            action = R.string.update_install
            run = { Updates.install(context, s.release) }
        }
        is UpdateState.Downloading -> {
            message = stringResource(R.string.update_downloading, s.release.version, s.percent)
            action = null
            run = {}
        }
        is UpdateState.Confirming -> {
            message = stringResource(R.string.update_confirm)
            action = R.string.update_retry
            run = { Updates.install(context, s.release) }
        }
        is UpdateState.Failed -> {
            message = when (s.reason) {
                UpdateState.Reason.CHECK -> stringResource(R.string.update_failed_check, s.detail.orEmpty())
                UpdateState.Reason.DOWNLOAD -> stringResource(R.string.update_failed_download, s.detail.orEmpty())
                UpdateState.Reason.CORRUPT -> stringResource(R.string.update_failed_corrupt)
                UpdateState.Reason.STORAGE -> stringResource(R.string.update_failed_storage)
                UpdateState.Reason.SIGNATURE -> stringResource(R.string.update_failed_signature)
                UpdateState.Reason.INSTALL -> stringResource(R.string.update_failed_install, s.detail.orEmpty())
            }
            action = R.string.update_retry
            run = { s.release?.let { Updates.install(context, it) } ?: Updates.check() }
        }
    }
    SettingRow(
        title = stringResource(R.string.updates),
        help = message,
        onClick = run,
        modifier = modifier,
    ) { action?.let { Text(stringResource(it), fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Palette.Accent) } }
}

/** "4 GB", "4,5 GB": con la coma o el punto del idioma de la TV. */
internal fun gigabytes(bytes: Long): String {
    val value = bytes / (1024.0 * 1024 * 1024)
    return NumberFormat.getNumberInstance().apply { maximumFractionDigits = 1 }.format(value) + " GB"
}
