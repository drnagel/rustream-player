package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.ListItem
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import coil3.compose.AsyncImage
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.LoadStatus

@Composable
fun DetailsScreen(kind: String, id: String, onPlay: (String) -> Unit) {
    val details by CoreRepository.details.collectAsStateWithLifecycle()
    val state = details?.takeIf { it.kind == kind && it.id == id }
    val target = remember { FocusRequester() }
    val streams = state?.streams.orEmpty()
    val titleKey = "$kind/$id"

    // Focus the stream played last (when coming back from the player), else the first one that
    // can be played, else the first one, so the remote has somewhere to start.
    val played = FocusMemory.playedStreams[titleKey]
    val targetPosition = streams.indexOfFirst { it.direct && it.index == played }
        .takeIf { it >= 0 }
        ?: streams.indexOfFirst { it.direct }.takeIf { it >= 0 }
        ?: 0

    LaunchedEffect(streams.isNotEmpty(), streams.getOrNull(targetPosition)?.index) {
        if (streams.isNotEmpty()) runCatching { target.requestFocus() }
    }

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
                LoadStatus.READY -> {
                    Text(state.name, style = MaterialTheme.typography.displaySmall)
                    state.description?.let {
                        Text(
                            it,
                            maxLines = 4,
                            overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.bodyLarge,
                            modifier = Modifier.fillMaxWidth(0.7f),
                        )
                    }
                }
                LoadStatus.ERROR -> Text(stringResource(R.string.details_error))
                else -> Text(stringResource(R.string.loading))
            }

            Text(stringResource(R.string.streams), style = MaterialTheme.typography.titleLarge)
            if (streams.isEmpty()) {
                Text(stringResource(R.string.no_streams))
            }
            LazyColumn(
                contentPadding = PaddingValues(bottom = 32.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier.fillMaxWidth(0.7f),
            ) {
                itemsIndexed(streams, key = { _, s -> s.index.toLong() }) { position, stream ->
                    val focus = if (position == targetPosition) Modifier.focusRequester(target) else Modifier
                    ListItem(
                        selected = false,
                        onClick = {
                            CoreRepository.urlFor(stream)?.let { url ->
                                FocusMemory.playedStreams[titleKey] = stream.index
                                onPlay(url)
                            }
                        },
                        enabled = stream.direct,
                        headlineContent = { Text(stream.title, maxLines = 2) },
                        supportingContent = {
                            Text(
                                if (stream.direct) stream.addon
                                else "${stream.addon} · ${stringResource(R.string.not_supported)}",
                            )
                        },
                        modifier = focus,
                    )
                }
            }
        }
    }
}
