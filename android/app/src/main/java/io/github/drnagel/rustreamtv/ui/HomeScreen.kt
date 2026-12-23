package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import coil3.compose.AsyncImage
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.CatalogRow
import io.github.drnagel.rustreamtv.ffi.LoadStatus
import io.github.drnagel.rustreamtv.ffi.TitleCard
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun HomeScreen(onOpen: (TitleCard) -> Unit, onSeeAll: (CatalogRow) -> Unit) {
    val state by CoreRepository.home.collectAsStateWithLifecycle()
    val error by CoreRepository.error.collectAsStateWithLifecycle()
    val target = remember { FocusRequester() }
    val listState = rememberLazyListState()
    val rowStates = remember { mutableMapOf<String, LazyListState>() }
    // The card this screen focused by itself, and whether the user has moved since.
    var autoFocused by remember { mutableStateOf<String?>(null) }
    var userMoved by remember { mutableStateOf(false) }
    // If a catalog takes too long, focus anyway so the remote isn't left with nothing.
    var waitedEnough by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(3_000)
        waitedEnough = true
    }
    // With something in "Continue watching", the screen starts there (unless the user last moved
    // to a catalog): its card, the remembered one or the first.
    val continueFocus = rememberCardFocus(CONTINUE_SCREEN)
    val continueTarget = continueFocus.key?.takeIf { key -> state.continueWatching.any { cardKey(it) == key } }
        ?: state.continueWatching.firstOrNull()?.let(::cardKey)
    val startOnContinue = continueTarget != null &&
        (FocusMemory.homeRow == null || FocusMemory.homeRow == CONTINUE_ROW)
    LaunchedEffect(startOnContinue, continueTarget) {
        if (!startOnContinue || userMoved || autoFocused == continueTarget) return@LaunchedEffect
        listState.scrollToItem(0)
        withFrameNanos { }
        autoFocused = continueTarget
        runCatching { continueFocus.requester.requestFocus() }
    }
    val onContinueFocus = {
        userMoved = true
        FocusMemory.homeRow = CONTINUE_ROW
    }

    // Al quitar un título, el foco pasa al de al lado (o al primer catálogo, si era el último).
    val onRemove = { card: TitleCard ->
        val cards = state.continueWatching
        val index = cards.indexOfFirst { it.id == card.id }
        val neighbor = cards.getOrNull(index + 1) ?: cards.getOrNull(index - 1)
        if (neighbor != null) continueFocus.moved(neighbor) else FocusMemory.homeRow = null
        userMoved = false
        autoFocused = null
        CoreRepository.removeFromContinueWatching(card)
    }

    if (state.rows.isEmpty() && state.continueWatching.isEmpty()) {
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

    // Focus goes back to the card the user last moved to, if it's still there, else to the
    // first card. It waits until every catalog has answered, because rows that arrive later
    // can be inserted above and move the focused card down (the core keeps the addon order).
    if (state.rows.isEmpty()) {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(vertical = 32.dp)) {
            item {
                TitleRow(
                    title = stringResource(R.string.continue_watching),
                    cards = state.continueWatching,
                    onOpen = onOpen,
                    focus = continueFocus,
                    target = continueTarget,
                    onFocus = onContinueFocus,
                    onRemove = onRemove,
                )
            }
        }
        return
    }
    val targetRow = state.rows.indexOfFirst { rowKey(it) == FocusMemory.homeRow }
        .takeIf { it >= 0 } ?: 0
    val targetCard = state.rows[targetRow].items.indexOfFirst { it.id == FocusMemory.homeCard }
        .takeIf { it >= 0 } ?: 0
    val targetKey = "${rowKey(state.rows[targetRow])}|${state.rows[targetRow].items.getOrNull(targetCard)?.id}"
    val ready = state.status != LoadStatus.LOADING || waitedEnough
    // "Continue watching" goes first, above the catalogs.
    val rowOffset = if (state.continueWatching.isEmpty()) 0 else 1

    LaunchedEffect(ready, targetKey, startOnContinue) {
        if (startOnContinue || !ready || userMoved || autoFocused == targetKey) return@LaunchedEffect
        listState.scrollToItem(targetRow + rowOffset)
        rowStates[rowKey(state.rows[targetRow])]?.scrollToItem(targetCard)
        withFrameNanos { }
        autoFocused = targetKey
        runCatching { target.requestFocus() }
    }

    LazyColumn(
        state = listState,
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(vertical = 32.dp),
        verticalArrangement = Arrangement.spacedBy(24.dp),
    ) {
        if (state.continueWatching.isNotEmpty()) {
            item(key = "continue-watching") {
                TitleRow(
                    title = stringResource(R.string.continue_watching),
                    cards = state.continueWatching,
                    onOpen = onOpen,
                    focus = continueFocus,
                    target = continueTarget,
                    onFocus = onContinueFocus,
                    onRemove = onRemove,
                )
            }
        }
        itemsIndexed(state.rows, key = { _, row -> rowKey(row) }) { rowIndex, row ->
            val key = rowKey(row)
            Column(Modifier.fillMaxWidth()) {
                Text(
                    text = rowTitle(row),
                    style = MaterialTheme.typography.titleLarge,
                    modifier = Modifier.padding(start = 48.dp, bottom = 12.dp),
                )
                LazyRow(
                    state = rowStates.getOrPut(key) { LazyListState() },
                    contentPadding = PaddingValues(horizontal = 48.dp),
                    horizontalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    itemsIndexed(row.items, key = { _, card -> card.id }) { index, card ->
                        val cardKey = "$key|${card.id}"
                        val focus = if (rowIndex == targetRow && index == targetCard) {
                            Modifier.focusRequester(target)
                        } else {
                            Modifier
                        }
                        PosterCard(
                            card,
                            onClick = { onOpen(card) },
                            modifier = focus.onFocusChanged {
                                if (it.isFocused && cardKey != autoFocused) {
                                    userMoved = true
                                    FocusMemory.homeRow = key
                                    FocusMemory.homeCard = card.id
                                }
                            },
                        )
                    }
                    // The whole catalog, with its filters, opens in Discover.
                    item(key = "see-all") {
                        SeeAllCard(onClick = { onSeeAll(row) })
                    }
                }
            }
        }
    }
}

@Composable
private fun SeeAllCard(onClick: () -> Unit) {
    FocusPanel(
        onClick = onClick,
        modifier = Modifier
            .width(140.dp)
            .aspectRatio(2f / 3f),
    ) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Text(
                stringResource(R.string.see_all),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.padding(8.dp),
            )
        }
    }
}

/** [FocusMemory.homeRow] when the focus was last in "Continue watching". */
private const val CONTINUE_ROW = "continue-watching"

/** Its cards are remembered like a screen of posters, under this name. */
private const val CONTINUE_SCREEN = "home-continue"

private fun rowKey(row: CatalogRow) = "${row.addonName}/${row.kind}/${row.catalogId}"

/** Un póster con el nombre abajo, como en la app de escritorio. */
@Composable
internal fun PosterCard(
    card: TitleCard,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    onLongClick: (() -> Unit)? = null,
) {
    // Al enfocar solo se trae a la vista la tarjeta: se pide la columna entera para que el
    // nombre no quede fuera de la pantalla.
    val whole = remember { BringIntoViewRequester() }
    val scope = rememberCoroutineScope()
    Column(
        Modifier
            .width(140.dp)
            .bringIntoViewRequester(whole),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        FocusPanel(
            onClick = onClick,
            onLongClick = onLongClick,
            corner = 10.dp,
            modifier = modifier
                .onFocusChanged { if (it.isFocused) scope.launch { whole.bringIntoView() } }
                .fillMaxWidth()
                .aspectRatio(2f / 3f),
        ) {
            Box(Modifier.fillMaxSize()) {
                // The name shows under the poster while it loads, or if there is none.
                Text(
                    text = card.name,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodyMedium,
                    color = Palette.Muted,
                    modifier = Modifier
                        .align(Alignment.Center)
                        .padding(8.dp),
                )
                if (card.posterUrl != null) {
                    AsyncImage(
                        model = card.posterUrl,
                        contentDescription = card.name,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.fillMaxSize().clip(RoundedCornerShape(10.dp)),
                    )
                }
            }
        }
        // Separado para que la tarjeta agrandada por el foco no tape el nombre. Siempre ocupa
        // dos líneas, así las filas no cambian de alto.
        Text(
            text = card.name,
            minLines = 2,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.Medium,
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 10.dp),
        )
    }
}

@Composable
internal fun rowTitle(row: CatalogRow): String {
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
        // Addons without a catalog name show the addon's name, not the catalog id.
        else -> "${row.catalogName ?: row.addonName} · $kind"
    }
}
