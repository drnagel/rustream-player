package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.ExperimentalTvMaterial3Api
import androidx.tv.material3.FilterChip
import androidx.tv.material3.ListItem
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.OutlinedButton
import androidx.tv.material3.Text
import coil3.compose.AsyncImage
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.DetailsState
import io.github.drnagel.rustreamtv.ffi.PlaybackStart
import io.github.drnagel.rustreamtv.ffi.Episode
import io.github.drnagel.rustreamtv.ffi.LoadStatus

@Composable
fun DetailsScreen(kind: String, id: String, onPlay: (PlaybackStart) -> Unit) {
    val details by CoreRepository.details.collectAsStateWithLifecycle()
    val state = details?.takeIf { it.kind == kind && it.id == id }

    Box(Modifier.fillMaxSize()) {
        state?.backgroundUrl?.let { url ->
            AsyncImage(
                model = url,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier
                    .fillMaxSize()
                    .alpha(0.25f),
            )
        }
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(horizontal = 48.dp, vertical = 32.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            when (state?.status) {
                LoadStatus.READY -> Header(state)
                LoadStatus.ERROR -> Text(stringResource(R.string.details_error))
                else -> Text(stringResource(R.string.loading))
            }
            if (state != null && state.episodes.isNotEmpty()) {
                Row(horizontalArrangement = Arrangement.spacedBy(32.dp)) {
                    Episodes(state, Modifier.weight(1f))
                    Streams(state, onPlay, Modifier.weight(1f))
                }
            } else if (state != null) {
                Streams(state, onPlay, Modifier.fillMaxWidth(0.7f))
            }
        }
    }
}

@Composable
private fun Header(state: DetailsState) {
    Text(state.name, style = MaterialTheme.typography.displaySmall)
    state.description?.let {
        Text(
            it,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.fillMaxWidth(0.7f),
        )
    }
    OutlinedButton(onClick = { CoreRepository.setInLibrary(!state.inLibrary) }) {
        Text(stringResource(if (state.inLibrary) R.string.remove_from_library else R.string.add_to_library))
    }
}

/**
 * Seasons as chips, and the episodes of the chosen season. The chosen chip is the same node
 * before and after choosing, so the focus stays on it; coming up from the episodes enters the
 * row through the chosen season.
 */
@OptIn(ExperimentalTvMaterial3Api::class, ExperimentalComposeUiApi::class)
@Composable
private fun Episodes(state: DetailsState, modifier: Modifier) {
    val seasons = state.episodes.map { it.season.toInt() }.distinct()
    val current = state.episodes.firstOrNull { it.videoId == state.videoId }?.season?.toInt()
    var season by rememberSaveable(state.id) { mutableStateOf(current ?: seasons.first()) }
    val episodes = state.episodes.filter { it.season.toInt() == season }
    val target = remember { FocusRequester() }
    val targetPosition = episodes.indexOfFirst { it.videoId == state.videoId }.coerceAtLeast(0)

    // Another episode chosen without the list (the player moved on to the next one): show its
    // season.
    LaunchedEffect(current) {
        if (current != null) season = current
    }
    // Nothing to play yet: start on the episodes, on the chosen one.
    LaunchedEffect(state.id, state.videoId, state.streams.isEmpty()) {
        if (state.streams.isNotEmpty()) return@LaunchedEffect
        withFrameNanos { } // the season's episodes may change first
        runCatching { target.requestFocus() }
    }

    Column(modifier, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(stringResource(R.string.episodes), style = MaterialTheme.typography.titleLarge)
        if (seasons.size > 1) {
            val chosen = remember { FocusRequester() }
            LazyRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.focusRestorer(chosen),
            ) {
                items(seasons, key = { it }) { number ->
                    val label = if (number == 0) {
                        stringResource(R.string.specials)
                    } else {
                        stringResource(R.string.season, number)
                    }
                    FilterChip(
                        selected = number == season,
                        onClick = { season = number },
                        modifier = if (number == season) Modifier.focusRequester(chosen) else Modifier,
                    ) {
                        Text(label)
                    }
                }
            }
        }
        LazyColumn(
            contentPadding = PaddingValues(bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            itemsIndexed(episodes, key = { _, e -> e.videoId }) { position, episode ->
                EpisodeItem(
                    episode,
                    selected = episode.videoId == state.videoId,
                    modifier = if (position == targetPosition) Modifier.focusRequester(target) else Modifier,
                )
            }
        }
    }
}

@Composable
private fun EpisodeItem(episode: Episode, selected: Boolean, modifier: Modifier) {
    ListItem(
        selected = selected,
        onClick = { CoreRepository.openEpisode(episode.videoId) },
        headlineContent = {
            Text(stringResource(R.string.episode, episode.episode.toInt(), episode.title), maxLines = 2)
        },
        modifier = modifier,
    )
}

@Composable
private fun Streams(state: DetailsState, onPlay: (PlaybackStart) -> Unit, modifier: Modifier) {
    val target = remember { FocusRequester() }
    val streams = state.streams
    val titleKey = "${state.kind}/${state.id}/${state.videoId.orEmpty()}"

    // Focus the stream played last (when coming back from the player), else the first one that
    // can be played, else the first one, so the remote has somewhere to start.
    val played = FocusMemory.playedStreams[titleKey]
    val targetPosition = streams.indexOfFirst { it.playable && it.index == played }
        .takeIf { it >= 0 }
        ?: streams.indexOfFirst { it.playable }.takeIf { it >= 0 }
        ?: 0

    LaunchedEffect(streams.isNotEmpty(), streams.getOrNull(targetPosition)?.index, state.videoId) {
        if (streams.isNotEmpty()) runCatching { target.requestFocus() }
    }

    Column(modifier, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(stringResource(R.string.streams), style = MaterialTheme.typography.titleLarge)
        if (streams.isEmpty()) {
            val series = state.episodes.isNotEmpty()
            Text(
                stringResource(if (series && state.videoId == null) R.string.pick_episode else R.string.no_streams),
            )
        }
        LazyColumn(
            contentPadding = PaddingValues(bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            itemsIndexed(streams, key = { _, s -> s.index.toLong() }) { position, stream ->
                val focus = if (position == targetPosition) Modifier.focusRequester(target) else Modifier
                ListItem(
                    selected = false,
                    onClick = {
                        CoreRepository.play(stream)?.let { start ->
                            FocusMemory.playedStreams[titleKey] = stream.index
                            onPlay(start)
                        }
                    },
                    enabled = stream.playable,
                    headlineContent = { Text(stream.title, maxLines = 2) },
                    supportingContent = {
                        // Solo se avisa: la fuente se puede elegir igual.
                        val note = when {
                            !stream.playable -> stringResource(R.string.not_supported)
                            else -> stream.oversize?.let {
                                stringResource(R.string.too_big_for_cache, gigabytes(it.toLong()))
                            }
                        }
                        Text(listOfNotNull(stream.addon, note).joinToString(" · "))
                    },
                    modifier = focus,
                )
            }
        }
    }
}
