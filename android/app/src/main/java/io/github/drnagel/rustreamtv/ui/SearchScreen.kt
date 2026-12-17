package io.github.drnagel.rustreamtv.ui

import android.content.Intent
import android.speech.RecognizerIntent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.Button
import androidx.tv.material3.OutlinedButton
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.CatalogRow
import io.github.drnagel.rustreamtv.ffi.LoadStatus
import io.github.drnagel.rustreamtv.ffi.TitleCard

@Composable
fun SearchScreen(onOpen: (TitleCard) -> Unit) {
    val state by CoreRepository.search.collectAsStateWithLifecycle()
    // The search lives in the repository, so it's still there after opening a result.
    val searched by CoreRepository.lastSearch.collectAsStateWithLifecycle()
    var query by rememberSaveable { mutableStateOf(CoreRepository.lastSearch.value) }
    val focus = rememberCardFocus("search")
    val listState = rememberLazyListState()
    // After a search, until the user moves: the focus stays on the first result, even when
    // slower addons answer later and their rows go above the ones already shown.
    var autoFocus by remember { mutableStateOf(false) }

    fun submit() {
        if (query.isBlank()) return
        // The focus goes to the first result once they arrive.
        focus.forget()
        focus.leaving()
        autoFocus = true
        CoreRepository.search(query)
    }

    // Voice input, if the TV has an app that recognizes speech.
    val context = LocalContext.current
    val voiceIntent = remember {
        Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
    }
    val canSpeak = remember { voiceIntent.resolveActivity(context.packageManager) != null }
    val voice = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        result.data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)?.firstOrNull()?.let {
            query = it
            submit()
        }
    }

    val rows = state.rows
    val ready = rows.isNotEmpty() && state.status != LoadStatus.LOADING
    val firstKey = rows.firstOrNull()?.items?.firstOrNull()?.let(::cardKey)
    val target = focus.key?.takeIf { key -> !autoFocus && rows.any { row -> row.items.any { cardKey(it) == key } } }
        ?: firstKey
    focus.Restore(ready, searched)
    LaunchedEffect(firstKey, ready) {
        if (!ready || !autoFocus || firstKey == null) return@LaunchedEffect
        withFrameNanos { }
        listState.scrollToItem(0)
        withFrameNanos { }
        runCatching { focus.requester.requestFocus() }
    }

    Column(Modifier.fillMaxSize().padding(top = 32.dp), verticalArrangement = Arrangement.spacedBy(24.dp)) {
        Row(
            Modifier.padding(horizontal = 48.dp),
            horizontalArrangement = Arrangement.spacedBy(16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TvTextField(
                value = query,
                onValueChange = { query = it },
                hint = stringResource(R.string.search_hint),
                onSubmit = ::submit,
                modifier = Modifier.width(480.dp),
            )
            Button(onClick = ::submit) { Text(stringResource(R.string.search)) }
            if (canSpeak) {
                OutlinedButton(onClick = { runCatching { voice.launch(voiceIntent) } }) {
                    Text(stringResource(R.string.voice_search))
                }
            }
        }
        when {
            searched.isEmpty() -> Message(stringResource(R.string.search_empty))
            rows.isEmpty() && state.status == LoadStatus.LOADING -> Message(stringResource(R.string.loading))
            rows.isEmpty() -> Message(stringResource(R.string.no_results))
            else -> LazyColumn(
                state = listState,
                modifier = Modifier.onPreviewKeyEvent { event ->
                    if (event.type == KeyEventType.KeyDown && event.key in MOVE_KEYS) autoFocus = false
                    false
                },
                contentPadding = PaddingValues(bottom = 32.dp),
                verticalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                items(rows, key = { "${it.addonUrl}/${it.kind}/${it.catalogId}" }) { row ->
                    TitleRow(resultsTitle(row, rows), row.items, onOpen, focus, target)
                }
            }
        }
    }
}

private val MOVE_KEYS = setOf(Key.DirectionUp, Key.DirectionDown, Key.DirectionLeft, Key.DirectionRight)

/** "Results · Movies", with the addon's name if more than one addon has results of that kind. */
@Composable
private fun resultsTitle(row: CatalogRow, rows: List<CatalogRow>): String {
    val kind = when (row.kind) {
        "movie" -> stringResource(R.string.movies)
        "series" -> stringResource(R.string.series)
        else -> row.kind
    }
    val title = stringResource(R.string.results, kind)
    return if (rows.count { it.kind == row.kind } > 1) "$title · ${row.addonName}" else title
}
