package io.github.drnagel.rustreamtv.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import coil3.compose.AsyncImage
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.DetailsState
import io.github.drnagel.rustreamtv.ffi.Episode
import io.github.drnagel.rustreamtv.ffi.LoadStatus
import io.github.drnagel.rustreamtv.ffi.PlaybackStart

@Composable
fun DetailsScreen(kind: String, id: String, onPlay: (PlaybackStart) -> Unit) {
    val details by CoreRepository.details.collectAsStateWithLifecycle()
    val state = details?.takeIf { it.kind == kind && it.id == id }
    val series = state != null && state.episodes.isNotEmpty()
    // En una serie, las fuentes y los episodios se alternan en la pantalla entera, como en el
    // escritorio. Si ya hay un episodio elegido (al volver del reproductor), se ven sus fuentes.
    var showSources by rememberSaveable(id) { mutableStateOf(state?.videoId != null) }
    BackHandler(enabled = series && showSources) { showSources = false }

    Box(Modifier.fillMaxSize()) {
        state?.backgroundUrl?.let { url ->
            AsyncImage(
                model = url,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier
                    .fillMaxSize()
                    .alpha(0.35f),
            )
        }
        // Velo del fondo: el fondo de la imagen se funde con el de la app (un solo degradado).
        Box(
            Modifier
                .fillMaxSize()
                .background(
                    Brush.verticalGradient(
                        0f to Palette.Bg.copy(alpha = 0.55f),
                        0.5f to Palette.Bg.copy(alpha = 0.9f),
                        1f to Palette.Bg,
                    ),
                ),
        )
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(horizontal = 48.dp, vertical = 22.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            when (state?.status) {
                LoadStatus.READY -> Header(state, compact = series && showSources)
                LoadStatus.ERROR -> Text(stringResource(R.string.details_error))
                else -> Text(stringResource(R.string.loading), color = Palette.Muted)
            }
            when {
                state == null -> {}
                series && !showSources -> Episodes(state, onPick = { showSources = true }, Modifier.weight(1f))
                else -> {
                    if (series) EpisodeTitle(state)
                    StreamList(state, onPlay, Modifier.weight(1f))
                }
            }
        }
    }
}

@Composable
private fun Header(state: DetailsState, compact: Boolean) {
    // Título y botón de la biblioteca en una línea: deja más lugar para las fuentes.
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        Text(
            state.name,
            style = MaterialTheme.typography.headlineMedium,
            fontWeight = FontWeight.ExtraBold,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        // Una serie se marca por episodio o por temporada.
        if (!compact && state.episodes.isEmpty()) {
            WatchedButton(
                stringResource(if (state.watched) R.string.watched else R.string.mark_watched),
                watched = state.watched,
                corner = 20.dp,
            ) { CoreRepository.markWatched(!state.watched) }
        }
        if (!compact) {
            FocusPanel(
                onClick = { CoreRepository.setInLibrary(!state.inLibrary) },
                corner = 20.dp,
                selected = state.inLibrary,
            ) {
                Text(
                    stringResource(if (state.inLibrary) R.string.remove_from_library else R.string.add_to_library),
                    fontWeight = FontWeight.SemiBold,
                    fontSize = 13.sp,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                )
            }
        }
    }
    if (compact) return
    state.description?.let {
        Text(
            it,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.bodyMedium,
            color = Palette.Soft,
            modifier = Modifier.fillMaxWidth(0.8f),
        )
    }
}

/** El episodio elegido, sobre la lista de fuentes: "T1 · E3 — Título". */
@Composable
private fun EpisodeTitle(state: DetailsState) {
    val episode = state.episodes.firstOrNull { it.videoId == state.videoId } ?: return
    Text(
        stringResource(R.string.episode_header, episode.season.toInt(), episode.episode.toInt()) +
            "  ·  " + episode.title,
        style = MaterialTheme.typography.titleMedium,
        color = Palette.Accent,
        fontWeight = FontWeight.SemiBold,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

/**
 * Las temporadas como botones y los episodios de la elegida. El botón elegido es el mismo
 * nodo antes y después de elegirlo, así el foco se queda en él; al subir desde los episodios
 * se entra a la fila por la temporada elegida.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
private fun Episodes(state: DetailsState, onPick: () -> Unit, modifier: Modifier) {
    val seasons = state.episodes.map { it.season.toInt() }.distinct()
    val current = state.episodes.firstOrNull { it.videoId == state.videoId }?.season?.toInt()
    // Al abrir la ficha se empieza por donde se iba. Queda fijo: marcar un episodio como visto pasa
    // al siguiente, y el foco no tiene que saltar.
    val start = rememberSaveable(state.id) { state.currentVideoId.orEmpty() }
    var season by rememberSaveable(state.id) {
        mutableStateOf(current ?: state.episodes.firstOrNull { it.videoId == start }?.season?.toInt() ?: seasons.first())
    }
    val episodes = state.episodes.filter { it.season.toInt() == season }
    val target = remember { FocusRequester() }
    val targetPosition = episodes.indexOfFirst { it.videoId == (state.videoId ?: start) }.coerceAtLeast(0)
    val list = rememberLazyListState()
    var menu by remember { mutableStateOf<String?>(null) }

    // Otro episodio elegido sin la lista (el reproductor pasó al siguiente): se ve su temporada.
    LaunchedEffect(current) {
        if (current != null) season = current
    }
    // Al mostrar la lista, el foco va al episodio elegido (o al primero).
    LaunchedEffect(state.id) {
        withFrameNanos { } // los episodios de la temporada pueden cambiar antes
        list.scrollToItem((targetPosition - 1).coerceAtLeast(0))
        withFrameNanos { }
        runCatching { target.requestFocus() }
    }

    Column(modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(
            stringResource(R.string.episodes),
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.Bold,
        )
        SeasonBar(seasons, season, episodes) { season = it }
        LazyColumn(
            state = list,
            contentPadding = PaddingValues(bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            itemsIndexed(episodes, key = { _, e -> e.videoId }) { position, episode ->
                Box {
                    EpisodeRow(
                        episode,
                        selected = episode.videoId == state.videoId,
                        onClick = {
                            CoreRepository.openEpisode(episode.videoId)
                            onPick()
                        },
                        onLongClick = { menu = episode.videoId },
                        modifier = if (position == targetPosition) Modifier.focusRequester(target) else Modifier,
                    )
                    if (menu == episode.videoId) {
                        val mark = if (episode.watched) R.string.mark_unwatched else R.string.mark_watched
                        DropdownList(
                            listOf(stringResource(mark), stringResource(R.string.cancel)),
                            selected = -1,
                            width = 260.dp,
                            alignment = Alignment.TopStart,
                            onPick = { if (it == 0) CoreRepository.markWatched(episode, !episode.watched) },
                            onClose = { menu = null },
                        )
                    }
                }
            }
        }
    }
}

/**
 * Las temporadas en un desplegable (como en el escritorio), para que una serie con muchas no
 * haga una fila larga, y el botón para marcar vista la elegida.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Suppress("DEPRECATION") // `enter`, replaced by `onEnter` in newer Compose
@Composable
private fun SeasonBar(seasons: List<Int>, season: Int, episodes: List<Episode>, onPick: (Int) -> Unit) {
    val specials = stringResource(R.string.specials)
    val names = seasons.map { if (it == 0) specials else stringResource(R.string.season, it) }
    val watched = episodes.isNotEmpty() && episodes.all { it.watched }
    // Al subir desde los episodios se entra por el desplegable: por cercanía caería en el botón, y un
    // OK distraído marcaría la temporada entera.
    val picker = remember { FocusRequester() }
    val several = seasons.size > 1
    Row(
        Modifier
            .focusProperties { enter = { if (several) picker else FocusRequester.Default } }
            .focusGroup(),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (several) {
            Dropdown(
                names,
                seasons.indexOf(season),
                onPick = { onPick(seasons[it]) },
                modifier = Modifier.focusRequester(picker),
                listWidth = 220.dp,
            )
        }
        WatchedButton(
            stringResource(if (watched) R.string.mark_season_unwatched else R.string.mark_season_watched),
            watched,
            corner = 18.dp,
        ) { CoreRepository.markSeasonWatched(season, !watched) }
        Text(
            pluralStringResource(R.plurals.episodes_count, episodes.size, episodes.size) +
                "  ·  " + stringResource(R.string.hold_to_mark),
            color = Palette.Muted,
            fontSize = 13.sp,
        )
    }
}

@Composable
private fun WatchedButton(text: String, watched: Boolean, corner: Dp, onClick: () -> Unit) {
    FocusPanel(onClick = onClick, corner = corner, selected = watched) {
        Row(
            Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (watched) StrokeIcon(Icons.CHECK, Palette.Accent, 12.dp)
            Text(text, fontWeight = FontWeight.SemiBold, fontSize = 13.sp)
        }
    }
}

/** Un episodio: miniatura (con la marca de visto o cuánto se vio), número y nombre. */
@Composable
private fun EpisodeRow(
    episode: Episode,
    selected: Boolean,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
    modifier: Modifier,
) {
    FocusPanel(
        onClick = onClick,
        onLongClick = onLongClick,
        selected = selected,
        modifier = modifier.fillMaxWidth(),
    ) {
        Row(
            Modifier.padding(8.dp),
            horizontalArrangement = Arrangement.spacedBy(14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                Modifier
                    .width(112.dp)
                    .height(63.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .background(Palette.Panel),
            ) {
                episode.thumbnailUrl?.let {
                    AsyncImage(
                        model = it,
                        contentDescription = null,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.fillMaxSize().alpha(if (episode.watched) 0.45f else 1f),
                    )
                }
                if (episode.watched) {
                    Box(
                        Modifier
                            .align(Alignment.TopEnd)
                            .padding(5.dp)
                            .size(18.dp)
                            .background(Palette.AccentFill, CircleShape),
                        contentAlignment = Alignment.Center,
                    ) { StrokeIcon(Icons.CHECK, Palette.Text, 11.dp) }
                }
                if (episode.progress > 0f) {
                    Box(
                        Modifier
                            .align(Alignment.BottomStart)
                            .fillMaxWidth(episode.progress.coerceIn(0.02f, 1f))
                            .height(4.dp)
                            .background(Palette.Accent),
                    )
                }
            }
            Text(
                stringResource(R.string.episode, episode.episode.toInt(), episode.title),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                fontWeight = FontWeight.SemiBold,
                fontSize = 16.sp,
                color = when {
                    selected -> Palette.Accent
                    episode.watched -> Palette.Muted
                    else -> Palette.Text
                },
                modifier = Modifier.weight(1f),
            )
        }
    }
}
