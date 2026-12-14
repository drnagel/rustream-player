package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.ffi.TitleCard

/** A titled row of posters, for screens that don't need focus restoring. */
@Composable
internal fun TitleRow(
    title: String,
    cards: List<TitleCard>,
    onOpen: (TitleCard) -> Unit,
    onFocus: () -> Unit = {},
) {
    Column(Modifier.fillMaxWidth()) {
        Text(
            text = title,
            style = MaterialTheme.typography.titleLarge,
            modifier = Modifier.padding(start = 48.dp, bottom = 12.dp),
        )
        LazyRow(
            contentPadding = PaddingValues(horizontal = 48.dp),
            horizontalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            items(cards, key = { "${it.kind}/${it.id}" }) { card ->
                PosterCard(
                    card,
                    onClick = { onOpen(card) },
                    modifier = Modifier.onFocusChanged { if (it.isFocused) onFocus() },
                )
            }
        }
    }
}

/** A grid of posters (Library). */
@Composable
internal fun TitleGrid(cards: List<TitleCard>, onOpen: (TitleCard) -> Unit) {
    LazyVerticalGrid(
        columns = GridCells.Adaptive(140.dp),
        contentPadding = PaddingValues(horizontal = 48.dp, vertical = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
        modifier = Modifier.fillMaxSize(),
    ) {
        items(cards, key = { "${it.kind}/${it.id}" }) { card ->
            PosterCard(card, onClick = { onOpen(card) })
        }
    }
}

/** A centered message, for empty or loading screens. */
@Composable
internal fun Message(text: String) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Text(text, style = MaterialTheme.typography.titleMedium)
    }
}
