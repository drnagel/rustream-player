package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.ffi.TitleCard

/** A poster that remembers itself in [focus] when focused, and takes its requester back. */
@Composable
private fun RememberedCard(
    card: TitleCard,
    focus: CardFocus?,
    target: String?,
    onOpen: (TitleCard) -> Unit,
    onLongClick: (() -> Unit)? = null,
) {
    val modifier = if (focus != null && target == cardKey(card)) {
        Modifier.focusRequester(focus.requester)
    } else {
        Modifier
    }
    PosterCard(
        card,
        onClick = {
            focus?.leaving()
            onOpen(card)
        },
        modifier = modifier.onFocusChanged { if (it.isFocused) focus?.moved(card) },
        onLongClick = onLongClick,
    )
}

/**
 * A titled row of posters. With [focus], Back from a title returns to its card; [target] is the
 * card that takes the focus requester (the remembered one, or the first one of the screen). With
 * [onRemove], holding OK on a card offers to take it out of the row.
 */
@Composable
internal fun TitleRow(
    title: String,
    cards: List<TitleCard>,
    onOpen: (TitleCard) -> Unit,
    focus: CardFocus? = null,
    target: String? = null,
    onFocus: () -> Unit = {},
    onRemove: ((TitleCard) -> Unit)? = null,
) {
    var focused by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf<String?>(null) }
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.padding(start = 48.dp, bottom = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(text = title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
            if (onRemove != null && focused) {
                Text(stringResource(R.string.hold_to_remove), fontSize = 12.sp, color = Palette.Muted)
            }
        }
        LazyRow(
            contentPadding = PaddingValues(horizontal = 48.dp),
            horizontalArrangement = Arrangement.spacedBy(16.dp),
            modifier = Modifier.onFocusChanged {
                focused = it.hasFocus
                if (it.hasFocus) onFocus()
            },
        ) {
            items(cards, key = { cardKey(it) }) { card ->
                Box {
                    RememberedCard(
                        card,
                        focus,
                        target,
                        onOpen,
                        onLongClick = if (onRemove != null) ({ menu = cardKey(card) }) else null,
                    )
                    if (onRemove != null && menu == cardKey(card)) {
                        DropdownList(
                            listOf(stringResource(R.string.remove_from_continue), stringResource(R.string.cancel)),
                            selected = -1,
                            width = 280.dp,
                            alignment = Alignment.TopStart,
                            onPick = { if (it == 0) onRemove(card) },
                            onClose = { menu = null },
                        )
                    }
                }
            }
        }
    }
}

/**
 * A grid of posters (Library, Discover), with an optional [title] on top. [onFocusIndex] tells
 * which card has the focus, so Discover can load more near the end.
 */
@Composable
internal fun TitleGrid(
    cards: List<TitleCard>,
    onOpen: (TitleCard) -> Unit,
    focus: CardFocus? = null,
    title: String? = null,
    state: LazyGridState = rememberLazyGridState(),
    onFocusIndex: (Int) -> Unit = {},
) {
    // The remembered card, or the first one if it's gone.
    val target = focus?.key?.takeIf { key -> cards.any { cardKey(it) == key } }
        ?: cards.firstOrNull()?.let(::cardKey)
    LazyVerticalGrid(
        columns = GridCells.Adaptive(140.dp),
        state = state,
        contentPadding = PaddingValues(horizontal = 48.dp, vertical = 32.dp),
        horizontalArrangement = Arrangement.spacedBy(16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
        modifier = Modifier.fillMaxSize(),
    ) {
        if (title != null) {
            item(key = "title", span = { GridItemSpan(maxLineSpan) }) {
                Text(title, style = MaterialTheme.typography.headlineSmall)
            }
        }
        itemsIndexed(cards, key = { _, card -> cardKey(card) }) { index, card ->
            Box(Modifier.onFocusChanged { if (it.hasFocus) onFocusIndex(index) }) {
                RememberedCard(card, focus, target, onOpen)
            }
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
