package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.ExperimentalTvMaterial3Api
import androidx.tv.material3.FilterChip
import androidx.tv.material3.ListItem
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.BuildConfig
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.core.UpdateState
import io.github.drnagel.rustreamtv.core.Updates
import java.text.NumberFormat

@Composable
fun SettingsScreen() {
    val current by CoreRepository.settings.collectAsStateWithLifecycle()
    val settings = current
    if (settings == null) {
        Message(stringResource(R.string.loading))
        return
    }
    // Al entrar desde el menú, el foco va arriba de todo (o a donde estaba).
    val first = remember { FocusRequester() }
    LazyColumn(
        modifier = Modifier.fillMaxSize().focusRestorer(first),
        contentPadding = PaddingValues(horizontal = 48.dp, vertical = 32.dp),
        verticalArrangement = Arrangement.spacedBy(24.dp),
    ) {
        item { Text(stringResource(R.string.menu_settings), style = MaterialTheme.typography.headlineSmall) }
        item { UpdateItem(Modifier.focusRequester(first)) }
        item {
            Languages(stringResource(R.string.audio_language), settings.audioLanguage) {
                CoreRepository.updateSettings(settings.copy(audioLanguage = it))
            }
        }
        item {
            Languages(stringResource(R.string.subtitles_language), settings.subtitlesLanguage) {
                CoreRepository.updateSettings(settings.copy(subtitlesLanguage = it))
            }
        }
        item {
            Percentages(stringResource(R.string.subtitles_size), SUBTITLE_SIZES, settings.subtitlesSize.toInt()) {
                CoreRepository.updateSettings(settings.copy(subtitlesSize = it.toUByte()))
            }
        }
        item {
            Percentages(stringResource(R.string.subtitles_offset), SUBTITLE_OFFSETS, settings.subtitlesOffset.toInt()) {
                CoreRepository.updateSettings(settings.copy(subtitlesOffset = it.toUByte()))
            }
        }
        item {
            ListItem(
                selected = false,
                onClick = { CoreRepository.updateSettings(settings.copy(bingeWatching = !settings.bingeWatching)) },
                headlineContent = { Text(stringResource(R.string.binge_watching)) },
                trailingContent = {
                    Text(stringResource(if (settings.bingeWatching) R.string.setting_on else R.string.setting_off))
                },
                modifier = Modifier.fillMaxWidth(0.8f),
            )
        }
        item { CacheSize() }
        item {
            val context = LocalContext.current
            val automatic by Updates.automatic.collectAsStateWithLifecycle()
            ListItem(
                selected = false,
                onClick = { Updates.setAutomatic(context, !automatic) },
                headlineContent = { Text(stringResource(R.string.update_automatic)) },
                trailingContent = {
                    Text(stringResource(if (automatic) R.string.setting_on else R.string.setting_off))
                },
                modifier = Modifier.fillMaxWidth(0.8f),
            )
        }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(R.string.about), style = MaterialTheme.typography.titleLarge)
                Text(stringResource(R.string.version, BuildConfig.VERSION_NAME))
                Text(stringResource(R.string.about_text), modifier = Modifier.fillMaxWidth(0.8f))
            }
        }
    }
}

private val SUBTITLE_SIZES = listOf(75, 100, 125, 150, 200)
private val SUBTITLE_OFFSETS = listOf(0, 5, 10, 15, 20)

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
    ListItem(
        selected = false,
        onClick = run,
        headlineContent = { Text(stringResource(R.string.updates)) },
        supportingContent = { Text(message) },
        trailingContent = { action?.let { Text(stringResource(it)) } },
        modifier = modifier.fillMaxWidth(0.8f),
    )
}

/** El tamaño máximo de la caché de torrents. */
@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
private fun CacheSize() {
    val context = LocalContext.current
    val selected by CoreRepository.cacheSizeMb.collectAsStateWithLifecycle()
    val limit by CoreRepository.cacheLimit.collectAsStateWithLifecycle()
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(stringResource(R.string.cache_size), style = MaterialTheme.typography.titleLarge)
        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(CoreRepository.CACHE_SIZES_MB, key = { it }) { megabytes ->
                FilterChip(
                    selected = megabytes == selected,
                    onClick = { CoreRepository.setCacheSize(context, megabytes) },
                ) {
                    Text(gigabytes(megabytes * 1024L * 1024))
                }
            }
        }
        Text(stringResource(R.string.cache_size_note, gigabytes(limit)))
    }
}

/** "4 GB", "4,5 GB": con la coma o el punto del idioma de la TV. */
internal fun gigabytes(bytes: Long): String {
    val value = bytes / (1024.0 * 1024 * 1024)
    return NumberFormat.getNumberInstance().apply { maximumFractionDigits = 1 }.format(value) + " GB"
}

/** A setting chosen among a few percentages. */
@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
private fun Percentages(title: String, options: List<Int>, selected: Int, onChoose: (Int) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(title, style = MaterialTheme.typography.titleLarge)
        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(options, key = { it }) { value ->
                FilterChip(selected = value == selected, onClick = { if (value != selected) onChoose(value) }) {
                    Text("$value%")
                }
            }
        }
    }
}

/** A setting with one language to choose, or "Automatic" (null). */
@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
private fun Languages(title: String, selected: String?, onChoose: (String?) -> Unit) {
    val options = listOf<String?>(null) + LANGUAGES.map { it.first }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(title, style = MaterialTheme.typography.titleLarge)
        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(options, key = { it ?: "" }) { code ->
                FilterChip(selected = code == selected, onClick = { if (code != selected) onChoose(code) }) {
                    Text(code?.let(::languageName) ?: stringResource(R.string.language_default))
                }
            }
        }
    }
}
