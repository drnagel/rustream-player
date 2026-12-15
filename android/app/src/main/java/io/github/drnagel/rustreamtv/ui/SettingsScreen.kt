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
import androidx.compose.ui.Modifier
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
import java.util.Locale

/**
 * Languages offered for audio and subtitles: the ISO 639-2 code the core and the subtitle
 * addons use, and the BCP 47 tag that gives its name in the TV's language.
 */
private val LANGUAGES = listOf(
    "eng" to "en", "spa" to "es", "por" to "pt", "fre" to "fr", "ger" to "de", "ita" to "it",
    "jpn" to "ja", "kor" to "ko", "chi" to "zh", "rus" to "ru",
)

@Composable
fun SettingsScreen() {
    val current by CoreRepository.settings.collectAsStateWithLifecycle()
    val settings = current
    if (settings == null) {
        Message(stringResource(R.string.loading))
        return
    }
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 48.dp, vertical = 32.dp),
        verticalArrangement = Arrangement.spacedBy(24.dp),
    ) {
        item { Text(stringResource(R.string.menu_settings), style = MaterialTheme.typography.headlineSmall) }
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
        item {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(R.string.about), style = MaterialTheme.typography.titleLarge)
                Text(stringResource(R.string.version, BuildConfig.VERSION_NAME))
                Text(stringResource(R.string.about_text), modifier = Modifier.fillMaxWidth(0.8f))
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

private fun languageName(code: String): String {
    val tag = LANGUAGES.firstOrNull { it.first == code }?.second ?: return code
    val locale = Locale.getDefault()
    return Locale.forLanguageTag(tag).getDisplayLanguage(locale).replaceFirstChar { it.titlecase(locale) }
}
