package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.Choice
import io.github.drnagel.rustreamtv.ffi.DiscoverPick
import io.github.drnagel.rustreamtv.ffi.LoadStatus
import io.github.drnagel.rustreamtv.ffi.TitleCard

/** How many cards before the end Discover asks for the next page. */
private const val LOAD_MORE_BEFORE = 12

/** Discover: a catalog with its type, catalog and genre to choose ("See all" opens it here). */
@Composable
fun DiscoverScreen(onOpen: (TitleCard) -> Unit) {
    val state by CoreRepository.discover.collectAsStateWithLifecycle()
    val focus = rememberCardFocus("discover")
    // From the menu: the core picks the first catalog if none was chosen yet.
    LaunchedEffect(Unit) { CoreRepository.openDiscover() }

    Column(Modifier.fillMaxSize().padding(top = 32.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(
            stringResource(R.string.discover),
            style = MaterialTheme.typography.headlineSmall,
            modifier = Modifier.padding(horizontal = 48.dp),
        )
        val current = state
        if (current == null) {
            Message(stringResource(R.string.loading))
            return@Column
        }
        // Los tres filtros en una sola línea, como en el escritorio: queda lugar para una fila más
        // de títulos que con las tres filas de botones de antes.
        Row(
            Modifier.padding(horizontal = 48.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Filter(R.string.filter_type, current.kinds, DiscoverPick.KIND) { label ->
                when (label) {
                    "movie" -> stringResource(R.string.movies)
                    "series" -> stringResource(R.string.series)
                    else -> label.orEmpty()
                }
            }
            Filter(R.string.filter_catalog, current.catalogs, DiscoverPick.CATALOG) { it.orEmpty() }
            Filter(R.string.filter_genre, current.genres, DiscoverPick.GENRE) {
                it ?: stringResource(R.string.all_genres)
            }
        }

        // Pages can repeat a title; the grid needs unique keys.
        val items = current.items.distinctBy(::cardKey)
        when {
            items.isNotEmpty() -> Box(Modifier.weight(1f)) {
                TitleGrid(
                    cards = items,
                    onOpen = onOpen,
                    focus = focus,
                    onFocusIndex = { index ->
                        if (index >= items.size - LOAD_MORE_BEFORE && current.canLoadMore && !current.loadingMore) {
                            CoreRepository.discoverMore()
                        }
                    },
                )
                focus.Restore(ready = true)
            }
            current.status == LoadStatus.LOADING -> Message(stringResource(R.string.loading))
            current.status == LoadStatus.ERROR && current.catalogs.isEmpty() ->
                Message(stringResource(R.string.no_catalogs))
            current.status == LoadStatus.ERROR -> Message(stringResource(R.string.catalog_error))
            else -> Message(stringResource(R.string.no_titles))
        }
    }
}

@Composable
private fun Filter(caption: Int, choices: List<Choice>, pick: DiscoverPick, label: @Composable (String?) -> String) {
    if (choices.size < 2) return
    Dropdown(
        options = choices.map { label(it.label) },
        selected = choices.indexOfFirst { it.selected },
        onPick = { CoreRepository.selectDiscover(pick, it) },
        caption = stringResource(caption),
    )
}
