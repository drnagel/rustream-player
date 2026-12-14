package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.Card
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import coil3.compose.AsyncImage
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.CatalogRow
import io.github.drnagel.rustreamtv.ffi.LoadStatus
import io.github.drnagel.rustreamtv.ffi.TitleCard

@Composable
fun HomeScreen(onOpen: (TitleCard) -> Unit) {
    val state by CoreRepository.home.collectAsStateWithLifecycle()
    val error by CoreRepository.error.collectAsStateWithLifecycle()
    val firstCard = remember { FocusRequester() }

    if (state.rows.isEmpty()) {
        val message = when {
            error != null -> stringResource(R.string.core_error, error.orEmpty())
            state.status == LoadStatus.ERROR -> stringResource(R.string.home_error)
            else -> stringResource(R.string.loading)
        }
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Text(message, style = MaterialTheme.typography.titleMedium)
        }
        return
    }

    // The remote needs something focused to start moving.
    LaunchedEffect(state.rows.isNotEmpty()) {
        runCatching { firstCard.requestFocus() }
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(vertical = 32.dp),
        verticalArrangement = Arrangement.spacedBy(24.dp),
    ) {
        itemsIndexed(state.rows, key = { _, row -> "${row.addonName}/${row.kind}/${row.catalogId}" }) { rowIndex, row ->
            Column(Modifier.fillMaxWidth()) {
                Text(
                    text = rowTitle(row),
                    style = MaterialTheme.typography.titleLarge,
                    modifier = Modifier.padding(start = 48.dp, bottom = 12.dp),
                )
                LazyRow(
                    contentPadding = PaddingValues(horizontal = 48.dp),
                    horizontalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    itemsIndexed(row.items, key = { _, card -> card.id }) { index, card ->
                        val focus = if (rowIndex == 0 && index == 0) {
                            Modifier.focusRequester(firstCard)
                        } else {
                            Modifier
                        }
                        PosterCard(card, onClick = { onOpen(card) }, modifier = focus)
                    }
                }
            }
        }
    }
}

@Composable
private fun PosterCard(card: TitleCard, onClick: () -> Unit, modifier: Modifier = Modifier) {
    Card(
        onClick = onClick,
        modifier = modifier
            .width(140.dp)
            .aspectRatio(2f / 3f),
    ) {
        Box(Modifier.fillMaxSize()) {
            // The name shows under the poster while it loads, or if there is none.
            Text(
                text = card.name,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier
                    .align(Alignment.Center)
                    .padding(8.dp),
            )
            if (card.posterUrl != null) {
                AsyncImage(
                    model = card.posterUrl,
                    contentDescription = card.name,
                    contentScale = ContentScale.Crop,
                    modifier = Modifier.fillMaxSize(),
                )
            }
        }
    }
}

@Composable
private fun rowTitle(row: CatalogRow): String {
    val kind = when (row.kind) {
        "movie" -> stringResource(R.string.movies)
        "series" -> stringResource(R.string.series)
        else -> row.kind
    }
    return when (row.catalogId to row.kind) {
        "top" to "movie" -> stringResource(R.string.popular_movies)
        "top" to "series" -> stringResource(R.string.popular_series)
        "imdbRating" to "movie" -> stringResource(R.string.top_rated_movies)
        "imdbRating" to "series" -> stringResource(R.string.top_rated_series)
        else -> "${row.catalogName ?: row.catalogId} · $kind"
    }
}
