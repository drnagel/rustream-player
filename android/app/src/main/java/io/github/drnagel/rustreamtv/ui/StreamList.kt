package io.github.drnagel.rustreamtv.ui

import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.DetailsState
import io.github.drnagel.rustreamtv.ffi.DownloadItem
import io.github.drnagel.rustreamtv.ffi.DownloadStatus
import io.github.drnagel.rustreamtv.ffi.PlaybackStart
import io.github.drnagel.rustreamtv.ffi.StreamItem
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// Anchos de las columnas, iguales en el encabezado y en cada fila para comparar de un vistazo.
private val QUALITY_W = 54.dp
private val SIZE_W = 68.dp
private val SEEDS_W = 58.dp
private val ORIGIN_W = 92.dp
private val PLAY_W = 30.dp
private val ROW_GAP = 10.dp
private val HUGE_BYTES = 25L * 1024 * 1024 * 1024

/** Color de la calidad: 4K violeta, 1080p verde azulado, 720p celeste, SD gris. */
private fun qualityColor(quality: String): Color = when (quality) {
    "4K" -> Color(0xFFF2C46D)
    "1080p" -> Color(0xFF63C2B2)
    "720p" -> Color(0xFF74C0FC)
    "SD" -> Color(0xFFADB5BD)
    else -> Palette.Muted
}

private fun seedersColor(seeders: UInt?): Color = when {
    seeders == null -> Palette.Muted
    seeders >= 50u -> Palette.Good
    seeders >= 10u -> Palette.Warn
    else -> Palette.Bad
}

internal fun formatSize(bytes: Long): String {
    val gb = bytes / (1024.0 * 1024 * 1024)
    return if (gb >= 1.0) String.format(Locale.getDefault(), "%.1f GB", gb)
    else String.format(Locale.getDefault(), "%.0f MB", bytes / (1024.0 * 1024))
}

/** Lo que muestra la lista: un título por addon (con su cantidad de fuentes) y las fuentes. */
private sealed interface Entry {
    data class Header(val addon: String, val count: Int, val key: String) : Entry
    data class Source(val stream: StreamItem, val key: String) : Entry
}

/** Filtro por calidad (como en el escritorio): todas, solo 1080p u otras. */
private val QUALITY_FILTERS = listOf(R.string.filter_any, R.string.filter_1080p, R.string.filter_other)

/** Orden de las fuentes dentro de cada complemento: el que dieron, más semillas, más chica, más grande. */
private val SORTS = listOf(R.string.sort_recommended, R.string.sort_seeders, R.string.sort_smallest, R.string.sort_largest)

private fun entriesOf(streams: List<StreamItem>, quality: Int, sort: Int): List<Entry> {
    val out = mutableListOf<Entry>()
    val repeated = mutableMapOf<String, Int>()
    streams.groupBy { it.addon }.forEach { (addon, all) ->
        val ordered = all.filter {
            when (if (it.lastUsed) 0 else quality) {
                1 -> it.quality == "1080p"
                2 -> it.quality != "1080p"
                else -> true
            }
        }.let { kept ->
            when (sort) {
                1 -> kept.sortedByDescending { it.seeders ?: 0u }
                2 -> kept.sortedBy { it.size ?: ULong.MAX_VALUE }
                3 -> kept.sortedByDescending { it.size ?: 0uL }
                else -> kept
            }
        }
        // La fuente de la última vez va primera en su grupo, con cualquier orden o filtro, y las
        // que no entran en el disco van al final.
        val list = ordered.sortedBy { if (it.oversize != null) 2 else if (it.lastUsed) 0 else 1 }
        if (list.isEmpty()) return@forEach
        out += Entry.Header(addon, list.size, "h:$addon")
        // La posición cambia cuando responde otro addon, así que no sirve para saber cuál es cuál.
        list.forEach {
            val name = "$addon/${it.title}/${it.file}"
            val times = repeated.merge(name, 1, Int::plus)
            out += Entry.Source(it, "s:$name/$times")
        }
    }
    return out
}

/** Las fuentes de la ficha, a todo el ancho. */
@Composable
internal fun StreamList(state: DetailsState, onPlay: (PlaybackStart) -> Unit, modifier: Modifier) {
    val context = LocalContext.current
    val target = remember { FocusRequester() }
    val streams = state.streams
    val titleKey = "${state.kind}/${state.id}/${state.videoId.orEmpty()}"
    var quality by rememberSaveable { mutableIntStateOf(0) }
    var sort by rememberSaveable { mutableIntStateOf(0) }
    val entries = remember(streams, quality, sort) { entriesOf(streams, quality, sort) }

    // La fuente reproducida recién (al volver del reproductor), si no la última usada, si no la
    // primera de la lista que se pueda reproducir: así el control tiene dónde empezar.
    val sources = entries.filterIsInstance<Entry.Source>()
    val playable = sources.filter { it.stream.playable && it.stream.oversize == null }
    val played = FocusMemory.playedStreams[titleKey]
    val targetKey = (
        playable.firstOrNull { it.key == played }
            ?: playable.firstOrNull { it.stream.lastUsed }
            ?: playable.firstOrNull()
            ?: sources.firstOrNull()
        )?.key

    // Los addons responden de a uno y la fuente que corresponde puede llegar después: el foco la
    // sigue hasta que se toca el control.
    var moved by remember(state.videoId) { mutableStateOf(false) }
    val list = rememberLazyListState()
    LaunchedEffect(targetKey, state.videoId) {
        if (targetKey == null || moved) return@LaunchedEffect
        // Las que llegan antes en la lista la corren: hay que traerla a la vista para enfocarla.
        list.scrollToItem((entries.indexOfFirst { it is Entry.Source && it.key == targetKey } - 1).coerceAtLeast(0))
        withFrameNanos { }
        runCatching { target.requestFocus() }
    }

    // Las descargas avanzan solas: se consultan mientras se ve la lista.
    val downloads by produceState(emptyMap<String, DownloadItem>()) {
        while (true) {
            value = withContext(Dispatchers.IO) { CoreRepository.downloads() }.associateBy { it.key }
            delay(1_000)
        }
    }
    var menu by remember(state.videoId) { mutableStateOf<String?>(null) }

    Column(
        modifier.onPreviewKeyEvent {
            if (it.type == KeyEventType.KeyDown) moved = true
            false
        },
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (streams.isEmpty()) {
            val series = state.episodes.isNotEmpty()
            Text(
                stringResource(if (series && state.videoId == null) R.string.pick_episode else R.string.no_streams),
                color = Palette.Muted,
            )
            return@Column
        }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                pluralStringResource(R.plurals.sources_count, streams.size, streams.size),
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.Bold,
            )
            Text(stringResource(R.string.hold_to_download), color = Palette.Muted, fontSize = 12.sp)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            QUALITY_FILTERS.forEachIndexed { i, label ->
                FilterChip(stringResource(label), selected = quality == i) { quality = i }
            }
            Box(Modifier.width(12.dp))
            SORTS.forEachIndexed { i, label ->
                FilterChip(stringResource(label), selected = sort == i) { sort = i }
            }
        }
        ColumnsHeader()
        LazyColumn(
            state = list,
            contentPadding = PaddingValues(bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            items(entries.size, key = { i ->
                when (val e = entries[i]) {
                    is Entry.Header -> e.key
                    is Entry.Source -> e.key
                }
            }) { i ->
                when (val e = entries[i]) {
                    is Entry.Header -> if (entries.count { it is Entry.Header } > 1) {
                        Text(
                            stringResource(
                                R.string.addon_sources,
                                e.addon,
                                pluralStringResource(R.plurals.sources_count, e.count, e.count),
                            ),
                            style = MaterialTheme.typography.labelLarge,
                            color = Palette.Soft,
                            modifier = Modifier.padding(top = 8.dp, start = 4.dp),
                        )
                    }
                    is Entry.Source -> {
                        val stream = e.stream
                        val download = stream.downloadKey?.let(downloads::get)
                        val play = {
                            if (stream.oversize != null) showNoRoom(context, stream) else CoreRepository.play(stream)?.let { start ->
                                FocusMemory.playedStreams[titleKey] = e.key
                                onPlay(start)
                            }
                            Unit
                        }
                        Box {
                            StreamRow(
                                stream,
                                download,
                                fallbackTitle = state.name,
                                onClick = play,
                                onLongClick = { menu = e.key },
                                modifier = if (e.key == targetKey) Modifier.focusRequester(target) else Modifier,
                            )
                            if (menu == e.key) StreamMenu(stream, download, play) { menu = null }
                        }
                    }
                }
            }
        }
    }
}

/** Avisa cuánto ocupa una fuente que no entra y cuánto lugar hay. */
private fun showNoRoom(context: Context, stream: StreamItem) {
    val needed = stream.oversize ?: return
    CoroutineScope(Dispatchers.Main).launch {
        val room = withContext(Dispatchers.IO) { CoreRepository.storageInfo() }?.limit ?: 0uL
        val text = context.getString(R.string.no_room_to_play, formatSize(needed.toLong()), formatSize(room.toLong()))
        Toast.makeText(context, text, Toast.LENGTH_LONG).show()
    }
}

/** Lo que se puede hacer con una fuente al mantener OK: bajarla antes de verla o borrar lo bajado. */
@Composable
private fun StreamMenu(stream: StreamItem, download: DownloadItem?, onPlay: () -> Unit, onClose: () -> Unit) {
    val key = stream.downloadKey
    // Lo que quedó de haberla reproducido también se puede borrar. Hasta saberlo no se abre, para
    // que las opciones no se corran con el foco puesto.
    val downloaded by produceState<Boolean?>(null, key) {
        value = key != null && withContext(Dispatchers.IO) { CoreRepository.hasDownloaded(key) }
    }
    val some = downloaded ?: return
    // Las opciones son las del momento en que se abrió, aunque la descarga cambie de estado.
    val status = remember { download?.status }
    val options = buildList<Pair<Int, () -> Unit>> {
        if (stream.oversize == null) add(R.string.play to onPlay)
        if (key == null) {
            add(R.string.download_only_torrents to {})
        } else {
            when (status) {
                null, DownloadStatus.NO_SPACE -> if (stream.oversize == null) add(R.string.download to { CoreRepository.download(stream) })
                DownloadStatus.STOPPED -> add(R.string.download_resume to { CoreRepository.download(stream) })
                DownloadStatus.DONE -> {}
                else -> add(R.string.download_stop to { CoreRepository.stopDownload(key) })
            }
            if (status != null || some) add(R.string.download_delete to { CoreRepository.deleteDownload(key) })
        }
        add(R.string.cancel to {})
    }
    DropdownList(
        options.map { stringResource(it.first) },
        selected = -1,
        width = 340.dp,
        alignment = Alignment.TopStart,
        drop = 60.dp,
        onPick = { options[it].second() },
        onClose = onClose,
    )
}

/** Cómo va lo bajado de una fuente. */
@Composable
private fun DownloadChip(stream: StreamItem, download: DownloadItem?) {
    val percent = download?.percent?.toInt() ?: 0
    when (download?.status) {
        null -> if (stream.downloaded >= 0.99f) {
            Chip(stringResource(R.string.downloaded), Palette.Good)
        } else if (stream.downloaded > 0.005f) {
            Chip(stringResource(R.string.downloaded_percent, (stream.downloaded * 100).toInt()), Palette.Good)
        }
        DownloadStatus.PREPARING -> Chip(stringResource(R.string.download_preparing), Palette.Warn)
        DownloadStatus.DOWNLOADING ->
            Chip(stringResource(R.string.download_running, percent, megabytes(download.speed.toLong())), Palette.Warn)
        DownloadStatus.WAITING -> Chip(stringResource(R.string.download_waiting, percent), Palette.Warn)
        DownloadStatus.STOPPED -> Chip(stringResource(R.string.download_stopped, percent), Palette.Soft)
        DownloadStatus.NO_SPACE -> Chip("⚠ " + stringResource(R.string.download_no_space), Palette.Huge)
        DownloadStatus.DONE -> Chip(stringResource(R.string.download_kept), Palette.Good)
    }
}

private fun megabytes(bytes: Long) = String.format(Locale.getDefault(), "%.1f", bytes / 1_000_000.0)

@Composable
private fun FilterChip(label: String, selected: Boolean, onClick: () -> Unit) {
    FocusPanel(onClick = onClick, corner = 16.dp, selected = selected) {
        Text(
            label,
            fontSize = 12.sp,
            fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 5.dp),
        )
    }
}

@Composable
private fun ColumnsHeader() {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(start = 12.dp, end = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(ROW_GAP),
    ) {
        HeaderLabel(stringResource(R.string.col_quality), Modifier.width(QUALITY_W), TextAlign.Center)
        HeaderLabel(stringResource(R.string.col_file), Modifier.weight(1f), TextAlign.Start)
        HeaderLabel(stringResource(R.string.col_size), Modifier.width(SIZE_W), TextAlign.End)
        HeaderLabel(stringResource(R.string.col_seeders), Modifier.width(SEEDS_W), TextAlign.End)
        HeaderLabel(stringResource(R.string.col_source), Modifier.width(ORIGIN_W), TextAlign.Start)
        Box(Modifier.width(PLAY_W))
    }
}

@Composable
private fun HeaderLabel(text: String, modifier: Modifier, align: TextAlign) {
    Text(
        text,
        modifier = modifier,
        textAlign = align,
        maxLines = 1,
        overflow = TextOverflow.Clip,
        color = Palette.Muted,
        style = MaterialTheme.typography.labelSmall,
        fontWeight = FontWeight.Bold,
    )
}

/** Una fuente: calidad, archivo con etiquetas e idiomas, tamaño, semillas y origen. */
@Composable
private fun StreamRow(
    stream: StreamItem,
    download: DownloadItem?,
    fallbackTitle: String,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
    modifier: Modifier,
) {
    val quality = qualityColor(stream.quality)
    FocusPanel(
        onClick = onClick,
        onLongClick = onLongClick,
        enabled = stream.playable,
        modifier = modifier
            .fillMaxWidth()
            .alpha(if (stream.playable && stream.oversize == null) 1f else 0.55f),
    ) {
        Box {
            Row(
                Modifier
                    .fillMaxWidth()
                    .height(58.dp)
                    .padding(horizontal = 12.dp),
                horizontalArrangement = Arrangement.spacedBy(ROW_GAP),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                // Calidad
                Box(
                    Modifier
                        .width(QUALITY_W)
                        .height(38.dp)
                        .background(quality.copy(alpha = 0.14f), RoundedCornerShape(8.dp)),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        stream.quality.ifBlank { "—" },
                        color = quality,
                        fontWeight = FontWeight.ExtraBold,
                        fontSize = if (stream.quality.length > 4) 12.sp else 15.sp,
                        maxLines = 1,
                    )
                }
                // Archivo, etiquetas e idiomas
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                    Text(
                        stream.file.ifBlank { fallbackTitle },
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 14.sp,
                    )
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.height(20.dp),
                    ) {
                        if (!stream.playable) Chip(stringResource(R.string.not_supported), Palette.Bad)
                        // El de la descarga dice lo mismo.
                        if (stream.oversize != null && download?.status != DownloadStatus.NO_SPACE) {
                            Chip("⚠ " + stringResource(R.string.too_big_short), Palette.Huge)
                        }
                        if (stream.lastUsed) Chip(stringResource(R.string.last_used), Palette.Accent)
                        DownloadChip(stream, download)
                        if (stream.instant) Chip(stringResource(R.string.instant), Palette.Good)
                        stream.tags.take(3).forEach { Chip(it, Palette.Soft) }
                        Languages(stream.flags)
                    }
                }
                // Tamaño
                Text(
                    stream.size?.let { formatSize(it.toLong()) } ?: "—",
                    modifier = Modifier.width(SIZE_W),
                    textAlign = TextAlign.End,
                    maxLines = 1,
                    fontWeight = FontWeight.Bold,
                    fontSize = 14.sp,
                    color = when {
                        stream.size == null -> Palette.Muted
                        stream.size!!.toLong() > HUGE_BYTES -> Palette.Huge
                        else -> Palette.Text
                    },
                )
                // Semillas
                val seedsColor = seedersColor(stream.seeders)
                Row(
                    Modifier.width(SEEDS_W),
                    horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.End),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (stream.seeders != null) StrokeIcon(Icons.USER, seedsColor, 13.dp)
                    Text(
                        stream.seeders?.toString() ?: "—",
                        color = seedsColor,
                        fontWeight = FontWeight.Bold,
                        fontSize = 14.sp,
                        maxLines = 1,
                    )
                }
                // Origen
                Text(
                    stream.origin.orEmpty(),
                    modifier = Modifier.width(ORIGIN_W),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    color = Palette.Soft,
                    fontSize = 12.sp,
                )
                // Reproducir
                Box(
                    Modifier
                        .size(PLAY_W)
                        .background(Palette.Selected, CircleShape),
                    contentAlignment = Alignment.Center,
                ) {
                    StrokeIcon(Icons.PLAY, Color.White, 13.dp, Modifier.padding(start = 1.dp))
                }
            }
            // Cuánto se vio con esta fuente: una barra finita abajo, como en el escritorio.
            if (stream.watched > 0.005f) {
                Box(
                    Modifier
                        .align(Alignment.BottomStart)
                        .padding(horizontal = 12.dp, vertical = 2.dp)
                        .fillMaxWidth()
                        .height(2.dp)
                        .background(Palette.Border, CircleShape),
                )
                Box(
                    Modifier
                        .align(Alignment.BottomStart)
                        .padding(horizontal = 12.dp, vertical = 2.dp)
                        .fillMaxWidth(stream.watched.coerceAtMost(1f))
                        .height(2.dp)
                        .background(Palette.Accent, CircleShape),
                )
            }
        }
    }
}

/** Banderas del audio (hasta 4) y el nombre de los dos primeros idiomas. */
@Composable
private fun Languages(flags: List<String>) {
    if (flags.isEmpty()) return
    flags.take(4).forEach { Text(flagText(it), fontSize = 13.sp, maxLines = 1) }
    if (flags.size > 4) Text("+${flags.size - 4}", color = Palette.Muted, fontSize = 11.sp)
    val names = flags.mapNotNull { flagLanguage(it) }.distinct().take(2)
    if (names.isNotEmpty()) {
        Text(
            names.joinToString(" · "),
            color = Palette.Soft,
            fontSize = 11.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
