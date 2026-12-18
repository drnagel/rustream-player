package io.github.drnagel.rustreamtv.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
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
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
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
    var season by rememberSaveable(state.id) { mutableStateOf(current ?: seasons.first()) }
    val episodes = state.episodes.filter { it.season.toInt() == season }
    val target = remember { FocusRequester() }
    val targetPosition = episodes.indexOfFirst { it.videoId == state.videoId }.coerceAtLeast(0)

    // Otro episodio elegido sin la lista (el reproductor pasó al siguiente): se ve su temporada.
    LaunchedEffect(current) {
        if (current != null) season = current
    }
    // Al mostrar la lista, el foco va al episodio elegido (o al primero).
    LaunchedEffect(state.id) {
        withFrameNanos { } // los episodios de la temporada pueden cambiar antes
        runCatching { target.requestFocus() }
    }

    Column(modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(
            stringResource(R.string.episodes),
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.Bold,
        )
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
                    FocusPanel(
                        onClick = { season = number },
                        corner = 18.dp,
                        selected = number == season,
                        modifier = if (number == season) Modifier.focusRequester(chosen) else Modifier,
                    ) {
                        Text(
                            label,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 13.sp,
                            color = Palette.Text,
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 7.dp),
                        )
                    }
                }
            }
        }
        LazyColumn(
            contentPadding = PaddingValues(bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            itemsIndexed(episodes, key = { _, e -> e.videoId }) { position, episode ->
                EpisodeRow(
                    episode,
                    selected = episode.videoId == state.videoId,
                    onClick = {
                        CoreRepository.openEpisode(episode.videoId)
                        onPick()
                    },
                    modifier = if (position == targetPosition) Modifier.focusRequester(target) else Modifier,
                )
            }
        }
    }
}

/** Un episodio: miniatura, número y nombre. */
@Composable
private fun EpisodeRow(episode: Episode, selected: Boolean, onClick: () -> Unit, modifier: Modifier) {
    FocusPanel(onClick = onClick, selected = selected, modifier = modifier.fillMaxWidth()) {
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
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
            Text(
                stringResource(R.string.episode, episode.episode.toInt(), episode.title),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                fontWeight = FontWeight.SemiBold,
                fontSize = 16.sp,
                color = if (selected) Palette.Accent else Palette.Text,
                modifier = Modifier.weight(1f),
            )
        }
    }
}
