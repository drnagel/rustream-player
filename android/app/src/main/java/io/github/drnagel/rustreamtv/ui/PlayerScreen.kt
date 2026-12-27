package io.github.drnagel.rustreamtv.ui

import android.content.Context
import android.net.Uri
import android.util.Log
import android.view.LayoutInflater
import androidx.activity.compose.BackHandler
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.PlayerView
import androidx.media3.ui.SubtitleView
import androidx.tv.material3.Button
import androidx.tv.material3.ListItem
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.OutlinedButton
import androidx.tv.material3.Surface
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.AudioChoice
import io.github.drnagel.rustreamtv.ffi.NextEpisode
import io.github.drnagel.rustreamtv.ffi.PlaybackStart
import io.github.drnagel.rustreamtv.ffi.SkipKind
import io.github.drnagel.rustreamtv.ffi.SubtitleTrack
import io.github.drnagel.rustreamtv.ffi.TitlePrefs
import io.github.drnagel.rustreamtv.ffi.TorrentInfo
import java.text.NumberFormat
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** Seconds before the next episode starts by itself (binge watching). */
private const val NEXT_COUNTDOWN = 5

/** Reintentos si falla un decodificador. */
private const val MAX_DECODER_RETRIES = 2
private const val MAX_READ_RETRIES = 5
private const val READ_RETRY_MS = 2_000L

/** Segundos seguidos sin cargar para olvidar los reintentos anteriores. */
private const val GOOD_SECONDS = 30

/** The next episode is offered this long before the end (the credits). */
private const val NEXT_BEFORE_END_MS = 40_000L

// Colchón del reproductor: espera 5 s de video cargado antes de arrancar o de seguir tras un corte.
// El tope en bytes evita que el buffer de ExoPlayer crezca sin límite en equipos de 1,5 GB de RAM.
private const val MIN_BUFFER_MS = 30_000
private const val MAX_BUFFER_MS = 40_000
private const val START_BUFFER_MS = 5_000
private const val REBUFFER_MS = 5_000
private const val MAX_BUFFER_BYTES = 48 * 1024 * 1024

/** Subtitles kept per language, so the menu stays short and few files are downloaded. */
private const val SUBTITLES_PER_LANGUAGE = 3

/** The controls hide after this long without a key. */
private const val CONTROLS_TIMEOUT_MS = 5_000L

private const val REWIND_MS = 10_000L
private const val FORWARD_MS = 30_000L
private const val DELAY_STEP_MS = 250L

/** How long the "+30 s" hint stays after seeking with the controls hidden. */
private const val SEEK_HINT_MS = 1_500L

/**
 * Lowest subtitle height while the controls show, so the bar doesn't cover them. It's a floor,
 * not an addition: a height already above the bar stays where it is.
 */
private const val CONTROLS_SUB_HEIGHT = 0.27f

/** Espera antes de redibujar un subtítulo en pausa. */
private const val REDRAW_DELAY_MS = 500L

/** Las velocidades que se ofrecen: las mismas que el escritorio. */
private val SPEEDS = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 2f)

/** Cuánto se ofrece saltar la intro con los controles ocultos; después OK vuelve a mostrarlos. */
private const val SKIP_OFFER_MS = 10_000L

/** Cerca del final del tramo ya no tiene sentido saltarlo. */
private const val SKIP_MARGIN_MS = 1_000L

/** Valor guardado cuando se eligió no ver subtítulos. */
private const val SUBTITLES_OFF = "off"

private enum class Panel { None, Subtitles, Audio, Speed }

/**
 * Plays a direct URL with Media3, with controls of our own made for the remote: OK shows them,
 * Left/Right seek, and there are menus for subtitles (with delay), audio and speed. When [tracked],
 * the core gets the progress (resume, Continue watching, watched), the addons' subtitles are added,
 * what's chosen is remembered for the title, the intro can be skipped if the file has chapters, and
 * the next episode is offered before the credits.
 */
@Composable
fun PlayerScreen(start: PlaybackStart, tracked: Boolean, onClose: () -> Unit) {
    val context = LocalContext.current
    var current by remember(start) { mutableStateOf(start) }
    val settings by CoreRepository.settings.collectAsStateWithLifecycle()
    val state by CoreRepository.player.collectAsStateWithLifecycle()
    val style by SubtitleStyle.current.collectAsStateWithLifecycle()
    val player = remember { buildPlayer(context) }
    val shifter = remember { SubtitleShifter(context) }

    var ended by remember { mutableStateOf(false) }
    var playing by remember { mutableStateOf(true) }
    var tracks by remember { mutableStateOf(Tracks.EMPTY) }
    var position by remember { mutableLongStateOf(0L) }
    var duration by remember { mutableLongStateOf(0L) }
    var controls by remember { mutableStateOf(false) }
    var panel by remember { mutableStateOf(Panel.None) }
    var lastKey by remember { mutableLongStateOf(0L) }
    var nextDismissed by remember(current) { mutableStateOf(false) }
    // "+30 s · 12:34" after seeking with the controls hidden, so the jump is visible.
    var seekHint by remember { mutableStateOf<String?>(null) }
    var seekHintAt by remember { mutableLongStateOf(0L) }
    // Not keyed by `current`: the player listener below writes them.
    var loading by remember { mutableStateOf(true) }
    var torrent by remember { mutableStateOf<TorrentInfo?>(null) }
    var error by remember { mutableStateOf<String?>(null) }

    // Subtitles in the media item, local copies moved by the delay, and the one to select again
    // after the item is rebuilt (the old track groups no longer exist then).
    var applied by remember(current) { mutableStateOf<List<SubtitleTrack>>(emptyList()) }
    val localCopies = remember(current) { mutableStateMapOf<String, Uri>() }
    var delayMs by remember(current) { mutableLongStateOf(0L) }
    var reselect by remember { mutableStateOf<String?>(null) }

    // Lo elegido antes para este título (o esta serie); si no hay nada, manda Ajustes.
    val prefs = remember(current) { if (tracked) CoreRepository.playingPrefs() else TitlePrefs(null, null, null) }
    val subtitleLanguage = prefs.subtitles?.takeIf { it != SUBTITLES_OFF } ?: settings?.subtitlesLanguage
    var speed by remember(current) { mutableFloatStateOf(prefs.speed ?: 1f) }

    // La pista de audio que se quiere, y si falta elegirla: el video recién cargó o se armó de nuevo
    // (y las pistas de antes ya no existen). Sin `current` por la misma razón que `loading`.
    var wantedAudio by remember { mutableStateOf<AudioChoice?>(null) }
    var audioPending by remember { mutableStateOf(false) }

    // Cuenta las pistas de subtítulos reelegidas en pausa, para redibujar cada una.
    var redraw by remember { mutableIntStateOf(0) }

    // Reintentos por fallas de un decodificador en lo que se está viendo.
    var decoderRetries by remember { mutableIntStateOf(0) }

    // Reintentos de lectura: el servidor o la red no contestaron.
    var readRetries by remember { mutableIntStateOf(0) }

    fun rebuild() {
        val at = player.currentPosition
        audioPending = true
        player.setMediaItem(mediaItem(current.url, applied, localCopies), at)
        player.prepare()
    }

    LaunchedEffect(current) {
        ended = false
        loading = true
        torrent = null
        error = null
        decoderRetries = 0
        readRetries = 0
        shifter.clear()
        wantedAudio = prefs.audio
        audioPending = true
        // Las pistas elegidas en el video anterior no sirven en este.
        player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
            .clearOverrides()
            .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, prefs.subtitles == SUBTITLES_OFF)
            .setPreferredAudioLanguage(prefs.audio?.language ?: settings?.audioLanguage)
            .setPreferredTextLanguage(subtitleLanguage)
            .build()
        player.setPlaybackSpeed(speed)
        player.setMediaItem(mediaItem(current.url, emptyList(), emptyMap()), current.resumeMs?.toLong() ?: 0L)
        player.playWhenReady = true
        player.prepare()
    }

    // The languages chosen in Settings can arrive after the video opened (codes like "spa"; Media3
    // normalizes them).
    LaunchedEffect(settings?.audioLanguage, subtitleLanguage) {
        player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
            .setPreferredAudioLanguage(prefs.audio?.language ?: settings?.audioLanguage)
            .setPreferredTextLanguage(subtitleLanguage)
            .build()
    }

    // The addons' subtitles go into the media item once every addon has answered. That restarts
    // loading from the same position once, usually in the first seconds.
    val offered = remember(state?.subtitles, subtitleLanguage, settings?.subtitlesLanguage) {
        pickSubtitles(state?.subtitles.orEmpty(), listOfNotNull(subtitleLanguage, settings?.subtitlesLanguage))
    }
    LaunchedEffect(offered, state?.subtitlesLoading) {
        if (!tracked || state?.subtitlesLoading != false || offered.isEmpty() || offered == applied) {
            return@LaunchedEffect
        }
        applied = offered
        reselect = selectedTextId(tracks)
        rebuild()
    }

    // Delay: the selected addon subtitle is replaced by a copy with its times moved.
    val selectedText = selectedTextId(tracks)
    val selectedAddonTrack = selectedText?.let { id -> applied.firstOrNull { sameTrackId(id, it.id) } }
    LaunchedEffect(delayMs) {
        val track = selectedAddonTrack ?: return@LaunchedEffect
        delay(600) // several presses make one change
        if (delayMs == 0L) {
            localCopies.remove(track.id)
        } else {
            val copy = shifter.shifted(track.id, track.url, delayMs) ?: return@LaunchedEffect
            localCopies[track.id] = copy
        }
        reselect = track.id
        rebuild()
    }

    // En pausa la pista nueva no dibuja nada hasta que la posición cambia. Tiene que moverse
    // al menos 1 ms (ExoPlayer ignora un salto al mismo milisegundo), y recién cuando el
    // reproductor está listo y el archivo de subtítulos tuvo tiempo de cargarse.
    LaunchedEffect(redraw) {
        if (redraw == 0) return@LaunchedEffect
        while (player.playbackState == Player.STATE_BUFFERING) delay(50)
        delay(REDRAW_DELAY_MS)
        if (!player.playWhenReady) player.seekTo((player.currentPosition - 1).coerceAtLeast(0))
    }

    // Time and progress, twice a second; the core gets it once a second while playing.
    LaunchedEffect(player) {
        var tick = 0
        while (true) {
            delay(500)
            position = player.currentPosition.coerceAtLeast(0)
            duration = player.duration.takeIf { it > 0 } ?: 0L
            if (tracked && ++tick % 2 == 0 && player.isPlaying && duration > 0) {
                CoreRepository.playerTime(position, duration)
            }
        }
    }

    // Se consulta el torrent durante toda la reproducción: así queda anotado cuánto se bajó y se
    // ajusta el límite de bajada. La pantalla solo lo usa (y se redibuja) mientras carga.
    LaunchedEffect(current) {
        val limiter = DownloadLimiter()
        while (true) {
            val info = withContext(Dispatchers.IO) { CoreRepository.torrentStatus() }
            if (loading || info?.noSpace == true) torrent = info
            if (info != null) {
                // Con el nombre del archivo ya se pueden pedir los subtítulos. Si llegan antes de
                // que arranque el video, sumarlos no lo corta.
                if (tracked && info.fileLength > 0uL) CoreRepository.playerLoaded()
                val limit = limiter.next(loading, player.totalBufferedDuration, info.fileLength.toLong(), player.duration)
                withContext(Dispatchers.IO) { CoreRepository.setDownloadLimit(limit) }
            }
            delay(1_000)
        }
    }

    // Después de una falla de lectura se sigue desde el mismo lugar, esperando un poco más cada vez.
    LaunchedEffect(readRetries) {
        if (readRetries == 0) return@LaunchedEffect
        delay(READ_RETRY_MS * readRetries)
        if (player.playbackState == Player.STATE_IDLE) player.prepare()
    }

    // Si el disco no da abasto por un rato, la conexión con el servidor puede quedar esperando para
    // siempre aunque el torrent siga bajando: con la carga quieta se abre una nueva.
    LaunchedEffect(current) {
        var stall = StallWatch()
        var good = 0
        while (true) {
            delay(1_000)
            val waiting = player.playbackState == Player.STATE_BUFFERING
            good = if (waiting || player.playbackState != Player.STATE_READY) 0 else good + 1
            if (good >= GOOD_SECONDS) {
                readRetries = 0
                stall = StallWatch()
            }
            // Sin peers (buscándolos o revisando lo que ya estaba bajado) o sin lugar, abrir otra
            // conexión no ayuda.
            val ready = torrent?.let { it.fileLength > 0uL && it.peers > 0u && !it.noSpace } == true
            if (stall.next(waiting && ready, player.bufferedPosition)) {
                Log.w("RustreamTV", "The video isn't loading: opening it again at ${player.currentPosition} ms")
                rebuild()
            }
        }
    }

    // The controls hide by themselves; a menu stays until Back.
    LaunchedEffect(controls, lastKey, panel) {
        if (!controls || panel != Panel.None) return@LaunchedEffect
        delay(CONTROLS_TIMEOUT_MS)
        controls = false
    }

    // Leaving the app (Home button) pauses, so the progress stays where the user left.
    LifecycleStartEffect(player) {
        onStopOrDispose { player.pause() }
    }

    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onPlaybackStateChanged(playbackState: Int) {
                loading = playbackState == Player.STATE_BUFFERING ||
                    (playbackState == Player.STATE_IDLE && error == null)
                when (playbackState) {
                    Player.STATE_READY -> {
                        error = null
                        if (tracked) {
                            CoreRepository.playerLoaded()
                            CoreRepository.loadChapters()
                        }
                    }
                    Player.STATE_ENDED -> {
                        ended = true
                        controls = true
                        if (tracked) CoreRepository.playerEnded()
                    }
                    else -> {}
                }
            }

            override fun onPlayerError(e: PlaybackException) {
                // Con el equipo muy cargado un decodificador puede no responder a tiempo: se
                // reintenta desde el mismo lugar antes de mostrar el error.
                val decoder = e.errorCode == PlaybackException.ERROR_CODE_DECODING_FAILED ||
                    e.errorCode == PlaybackException.ERROR_CODE_DECODER_INIT_FAILED
                if (decoder && decoderRetries < MAX_DECODER_RETRIES) {
                    decoderRetries++
                    player.prepare()
                    return
                }
                if (canReadAgain(e) && readRetries < MAX_READ_RETRIES) {
                    loading = true
                    readRetries++
                    return
                }
                error = e.cause?.message ?: e.errorCodeName
                loading = false
                controls = true
            }

            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                playing = playWhenReady
                if (tracked) CoreRepository.playerPaused(!playWhenReady)
            }

            override fun onTracksChanged(newTracks: Tracks) {
                tracks = newTracks
                val audios = newTracks.groups.filter { it.type == C.TRACK_TYPE_AUDIO && it.isSupported }
                if (audioPending && audios.isNotEmpty()) {
                    audioPending = false
                    wantedAudio?.let { wanted -> findAudio(audios, wanted) }
                        ?.takeIf { !it.isSelected }
                        ?.let { select(player, C.TRACK_TYPE_AUDIO, it) }
                }
                val id = reselect ?: return
                val group = newTracks.groups.firstOrNull {
                    it.type == C.TRACK_TYPE_TEXT && it.getTrackFormat(0).id?.let { formatId -> sameTrackId(formatId, id) } == true
                }
                if (group != null) {
                    reselect = null
                    select(player, C.TRACK_TYPE_TEXT, group)
                    if (!player.playWhenReady) redraw++
                }
            }

            override fun onPositionDiscontinuity(
                oldPosition: Player.PositionInfo,
                newPosition: Player.PositionInfo,
                reason: Int,
            ) {
                if (tracked && reason == Player.DISCONTINUITY_REASON_SEEK && player.duration > 0) {
                    CoreRepository.playerSeek(newPosition.positionMs, player.duration)
                }
            }
        }
        player.addListener(listener)
        onDispose {
            if (tracked && player.duration > 0 && player.playbackState != Player.STATE_ENDED) {
                CoreRepository.playerTime(player.currentPosition, player.duration)
            }
            player.removeListener(listener)
            player.release()
            shifter.clear()
            if (tracked) CoreRepository.stopPlayback()
        }
    }

    val goNext: () -> Unit = {
        panel = Panel.None
        // La pista que suena dice en qué idioma seguir, se haya elegido o no.
        val next = CoreRepository.playNext(playingAudio(tracks))
        if (next != null) {
            current = next
        } else {
            onClose()
        }
    }
    fun seekBy(ms: Long) {
        val target = (player.currentPosition + ms).coerceIn(0, player.duration.takeIf { it > 0 } ?: Long.MAX_VALUE)
        player.seekTo(target)
        position = target
        if (!controls) {
            val step = "${if (ms > 0) "+" else "−"}${kotlin.math.abs(ms) / 1_000} s"
            seekHint = "$step · ${formatClock(target)}"
            seekHintAt = System.nanoTime()
        }
    }
    LaunchedEffect(seekHintAt) {
        if (seekHint == null) return@LaunchedEffect
        delay(SEEK_HINT_MS)
        seekHint = null
    }
    fun togglePlay() {
        if (ended) {
            player.seekTo(0)
            ended = false
        }
        player.playWhenReady = !player.playWhenReady
    }

    BackHandler(enabled = panel != Panel.None || (controls && !ended)) {
        if (panel != Panel.None) panel = Panel.None else controls = false
    }

    // La intro (o el resumen) que se está viendo. Con los controles ocultos se ofrece unos segundos,
    // y OK la salta; con los controles a la vista es un botón más.
    val skip = state?.skips?.firstOrNull {
        position >= it.startMs.toLong() && position < it.endMs.toLong() - SKIP_MARGIN_MS
    }
    var skipOffered by remember { mutableStateOf(false) }
    LaunchedEffect(skip) {
        skipOffered = skip != null
        if (skip == null) return@LaunchedEffect
        delay(SKIP_OFFER_MS)
        skipOffered = false
    }
    val doSkip: () -> Unit = {
        skip?.let {
            player.seekTo(it.endMs.toLong())
            position = it.endMs.toLong()
        }
    }

    val next = state?.nextEpisode?.takeIf { tracked }
    val nearEnd = duration > 0 && duration - position <= NEXT_BEFORE_END_MS
    val showNext = next != null && (ended || (nearEnd && !nextDismissed))
    val rootFocus = remember { FocusRequester() }
    var nextFocused by remember { mutableStateOf(false) }

    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black)
            .focusRequester(rootFocus)
            .onPreviewKeyEvent { event ->
                lastKey = System.nanoTime()
                // Back with the controls showing hides them (or closes the player once it ended).
                // It's caught here because Compose would use the first Back to clear the focus.
                // The next-episode button handles its own Back.
                if (event.key == Key.Back && controls && panel == Panel.None && !nextFocused) {
                    if (event.type == KeyEventType.KeyUp) {
                        if (ended) onClose() else controls = false
                    }
                    return@onPreviewKeyEvent true
                }
                if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                when (event.key) {
                    Key.MediaPlayPause -> { togglePlay(); return@onPreviewKeyEvent true }
                    Key.MediaPlay -> { player.play(); return@onPreviewKeyEvent true }
                    Key.MediaPause -> { player.pause(); return@onPreviewKeyEvent true }
                    Key.MediaFastForward -> { seekBy(FORWARD_MS); return@onPreviewKeyEvent true }
                    Key.MediaRewind -> { seekBy(-REWIND_MS); return@onPreviewKeyEvent true }
                }
                if (controls || panel != Panel.None || nextFocused) return@onPreviewKeyEvent false
                // Controls hidden: Left/Right seek, anything else shows them.
                when (event.key) {
                    Key.DirectionLeft -> seekBy(-REWIND_MS)
                    Key.DirectionRight -> seekBy(FORWARD_MS)
                    Key.Back -> {
                        // El primer Atrás solo saca el botón.
                        if (skip == null || !skipOffered) return@onPreviewKeyEvent false
                        skipOffered = false
                    }
                    Key.DirectionCenter, Key.Enter, Key.NumPadEnter ->
                        if (skip != null && skipOffered) doSkip() else controls = true
                    else -> controls = true
                }
                true
            }
            .focusable(),
    ) {
        AndroidView(
            factory = { ctx ->
                // TextureView (layout player_view): el SurfaceView no se ve en algunas cajas.
                (LayoutInflater.from(ctx).inflate(R.layout.player_view, null) as PlayerView).apply {
                    this.player = player
                    useController = false
                    keepScreenOn = true
                    isFocusable = false
                }
            },
            // Size and height of the subtitles, from Settings.
            update = { view ->
                val size = settings?.subtitlesSize?.toInt() ?: 100
                val offset = settings?.subtitlesOffset?.toInt() ?: 5
                // While the controls show, the subtitles go up above the bar.
                val floor = if (controls && panel == Panel.None) CONTROLS_SUB_HEIGHT else 0f
                view.subtitleView?.setStyle(style.caption())
                view.subtitleView?.setFractionalTextSize(SubtitleView.DEFAULT_TEXT_SIZE_FRACTION * size / 100f)
                view.subtitleView?.setBottomPaddingFraction(maxOf(offset / 100f, floor))
            },
            modifier = Modifier.fillMaxSize(),
        )

        val hint = seekHint
        if (hint != null && !controls) {
            Text(
                hint,
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .padding(top = 48.dp)
                    .background(Color.Black.copy(alpha = 0.7f), MaterialTheme.shapes.medium)
                    .padding(horizontal = 24.dp, vertical = 12.dp),
            )
        }

        LoadingInfo(
            error = error,
            torrent = torrent.takeIf { loading || (error != null && it?.noSpace == true) },
            modifier = Modifier.align(Alignment.Center),
        )

        AnimatedVisibility(visible = controls && panel == Panel.None, enter = fadeIn(), exit = fadeOut()) {
            Controls(
                title = current.title,
                playing = playing && !ended,
                position = position,
                duration = duration,
                onTogglePlay = ::togglePlay,
                onSeek = ::seekBy,
                onSubtitles = { panel = Panel.Subtitles },
                onAudio = { panel = Panel.Audio },
                hasAudioChoice = tracks.groups.count { it.type == C.TRACK_TYPE_AUDIO } > 1,
                speed = speed,
                onSpeed = { panel = Panel.Speed },
                skip = skip?.kind,
                onSkip = doSkip,
                onNext = goNext.takeIf { next != null },
            )
        }

        if (panel == Panel.Subtitles) {
            SubtitlesPanel(
                tracks = tracks,
                tracked = tracked,
                hasAddon = state?.hasSubtitleAddon != false,
                loading = state?.subtitlesLoading == true,
                delayMs = delayMs,
                canDelay = selectedAddonTrack != null,
                onSelect = { group ->
                    select(player, C.TRACK_TYPE_TEXT, group)
                    // Una pista que no dice su idioma no sirve para elegir en otro episodio.
                    val language = if (group == null) SUBTITLES_OFF else group.getTrackFormat(0).language
                    if (tracked && language != null) CoreRepository.rememberSubtitles(language)
                },
                onDelay = { delayMs += it },
                onClose = { panel = Panel.None },
            )
        }
        if (panel == Panel.Audio) {
            AudioPanel(
                tracks = tracks,
                onSelect = { group ->
                    select(player, C.TRACK_TYPE_AUDIO, group)
                    group?.let(::audioChoice)?.let {
                        wantedAudio = it
                        if (tracked) CoreRepository.rememberAudio(it)
                    }
                },
                onClose = { panel = Panel.None },
            )
        }
        if (panel == Panel.Speed) {
            SpeedPanel(
                speed = speed,
                onSelect = {
                    speed = it
                    player.setPlaybackSpeed(it)
                    if (tracked) CoreRepository.rememberSpeed(it)
                },
                onClose = { panel = Panel.None },
            )
        }
        if (skip != null && skipOffered && !controls && panel == Panel.None) {
            SkipHint(skip.kind, Modifier.align(Alignment.BottomEnd))
        }

        if (showNext && next != null && panel == Panel.None) {
            NextEpisodeButton(
                next = next,
                autoplay = ended && settings?.bingeWatching == true,
                takeFocus = ended || !controls,
                onNext = goNext,
                onFocus = { nextFocused = it },
                onDismiss = { nextDismissed = true },
            )
        }
    }

    LaunchedEffect(Unit) { runCatching { rootFocus.requestFocus() } }
    // When the controls or a menu close, the remote goes back to the player.
    LaunchedEffect(controls, panel, showNext) {
        if (!controls && panel == Panel.None && !showNext) runCatching { rootFocus.requestFocus() }
    }
}

@Composable
private fun Controls(
    title: String,
    playing: Boolean,
    position: Long,
    duration: Long,
    onTogglePlay: () -> Unit,
    onSeek: (Long) -> Unit,
    onSubtitles: () -> Unit,
    onAudio: () -> Unit,
    hasAudioChoice: Boolean,
    speed: Float,
    onSpeed: () -> Unit,
    skip: SkipKind?,
    onSkip: () -> Unit,
    onNext: (() -> Unit)?,
) {
    val playFocus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { playFocus.requestFocus() } }
    Box(Modifier.fillMaxSize()) {
        Text(
            title,
            style = MaterialTheme.typography.headlineSmall,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier
                .fillMaxWidth()
                .background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.8f), Color.Transparent)))
                .padding(horizontal = 48.dp, vertical = 32.dp),
        )
        Column(
            Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.85f))))
                .padding(horizontal = 48.dp, vertical = 32.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            SeekBar(position, duration, onSeek)
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Button(onClick = onTogglePlay, modifier = Modifier.focusRequester(playFocus)) {
                    Text(stringResource(if (playing) R.string.pause else R.string.play))
                }
                OutlinedButton(onClick = { onSeek(-REWIND_MS) }) { Text(stringResource(R.string.rewind)) }
                OutlinedButton(onClick = { onSeek(FORWARD_MS) }) { Text(stringResource(R.string.forward)) }
                OutlinedButton(onClick = onSubtitles) { Text(stringResource(R.string.subtitles)) }
                if (hasAudioChoice) {
                    OutlinedButton(onClick = onAudio) { Text(stringResource(R.string.audio)) }
                }
                OutlinedButton(onClick = onSpeed) {
                    Text(if (speed == 1f) stringResource(R.string.speed) else speedLabel(speed))
                }
                if (skip != null) {
                    OutlinedButton(onClick = onSkip) { Text(stringResource(skipLabel(skip))) }
                }
                if (onNext != null) {
                    OutlinedButton(onClick = onNext) { Text(stringResource(R.string.next_episode_short)) }
                }
            }
        }
    }
}

/** A playback error, or the torrent's state while it loads. */
@Composable
private fun LoadingInfo(error: String?, torrent: TorrentInfo?, modifier: Modifier) {
    val text = when {
        torrent?.noSpace == true -> stringResource(R.string.no_space_left)
        error != null -> stringResource(R.string.playback_error, error)
        torrent == null -> return
        torrent.searching -> stringResource(R.string.torrent_searching)
        else -> stringResource(
            R.string.torrent_status,
            torrent.peers.toInt(),
            String.format(Locale.getDefault(), "%.1f", torrent.downloadSpeed.toDouble() / 1_000_000),
            torrent.percent.toInt(),
        )
    }
    Text(
        text,
        style = MaterialTheme.typography.titleMedium,
        modifier = modifier
            .background(Color.Black.copy(alpha = 0.7f), MaterialTheme.shapes.medium)
            .padding(horizontal = 24.dp, vertical = 12.dp),
    )
}

/** Si la falla es de la conexión. Una respuesta con error (no existe, no hay lugar) no cambia sola. */
private fun canReadAgain(e: PlaybackException) = when (e.errorCode) {
    PlaybackException.ERROR_CODE_IO_UNSPECIFIED,
    PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
    PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> true
    else -> false
}

/**
 * Media3 with longer HTTP timeouts: the torrent server answers once it has the metadata and
 * the first pieces, which can take much longer than the default 8 s. With a bigger start
 * buffer and a cap on the buffer size.
 */
@OptIn(UnstableApi::class)
private fun buildPlayer(context: Context): ExoPlayer {
    val http = DefaultHttpDataSource.Factory()
        .setConnectTimeoutMs(30_000)
        .setReadTimeoutMs(120_000)
        .setAllowCrossProtocolRedirects(true)
    val loadControl = DefaultLoadControl.Builder()
        .setBufferDurationsMs(MIN_BUFFER_MS, MAX_BUFFER_MS, START_BUFFER_MS, REBUFFER_MS)
        .setTargetBufferBytes(MAX_BUFFER_BYTES)
        .setPrioritizeTimeOverSizeThresholds(false)
        .build()
    return ExoPlayer.Builder(context)
        .setMediaSourceFactory(DefaultMediaSourceFactory(DefaultDataSource.Factory(context, http)))
        .setLoadControl(loadControl)
        .build()
}

/** Progress and times. Focused, Left/Right seek. */
@Composable
private fun SeekBar(position: Long, duration: Long, onSeek: (Long) -> Unit) {
    var focused by remember { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Box(
            Modifier
                .fillMaxWidth()
                .height(if (focused) 10.dp else 6.dp)
                .background(Color.White.copy(alpha = 0.3f), MaterialTheme.shapes.small)
                .onFocusChanged { focused = it.isFocused }
                .onPreviewKeyEvent { event ->
                    if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                    when (event.key) {
                        Key.DirectionLeft -> { onSeek(-REWIND_MS); true }
                        Key.DirectionRight -> { onSeek(FORWARD_MS); true }
                        else -> false
                    }
                }
                .focusable(),
        ) {
            val fraction = if (duration > 0) (position.toFloat() / duration).coerceIn(0f, 1f) else 0f
            Box(
                Modifier
                    .fillMaxWidth(fraction)
                    .fillMaxHeight()
                    .background(if (focused) Color.White else MaterialTheme.colorScheme.primary, MaterialTheme.shapes.small),
            )
        }
        Text(
            "${formatClock(position)} / ${if (duration > 0) formatClock(duration) else "--:--"}",
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

/** Key of the "Off" item and of the delay buttons in [PanelFocus]; tracks use their index. */
private const val ITEM_OFF = -1
private const val ITEM_EARLIER = -2
private const val ITEM_LATER = -3

/**
 * Keeps the remote's focus inside a menu whose items are rebuilt when the tracks change
 * (choosing a track or moving the delay rebuilds them, and the focused item disappears).
 */
private class PanelFocus(var last: Int) {
    private val requesters = mutableMapOf<Int, FocusRequester>()
    var focused = false

    fun requester(key: Int): FocusRequester = requesters.getOrPut(key) { FocusRequester() }

    /** Focuses the last focused item, or "Off" / the first track if it's gone. */
    fun restore() {
        for (key in listOf(last, ITEM_OFF, 0)) {
            if (runCatching { requester(key).requestFocus() }.isSuccess) return
        }
    }

    fun item(key: Int): Modifier = Modifier
        .focusRequester(requester(key))
        .onFocusChanged { if (it.isFocused) last = key }
}

/** After the tracks change, gives the focus back to the menu if it lost it. */
@Composable
private fun KeepPanelFocus(focus: PanelFocus, vararg keys: Any?) {
    LaunchedEffect(*keys) {
        delay(100) // the focus moves when the rebuilt items are placed
        if (!focus.focused) focus.restore()
    }
}

/**
 * A menu on the right, over the video. Back closes it: it's caught here because Compose would
 * use the first Back to clear the focus instead.
 */
@Composable
private fun SidePanel(
    title: String,
    focus: PanelFocus,
    onClose: () -> Unit,
    content: @Composable () -> Unit,
) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterEnd) {
        Surface(
            shape = MaterialTheme.shapes.medium,
            modifier = Modifier
                .fillMaxHeight()
                .width(420.dp)
                .padding(24.dp)
                .onFocusChanged { focus.focused = it.hasFocus }
                .onPreviewKeyEvent { event ->
                    if (event.key != Key.Back) return@onPreviewKeyEvent false
                    if (event.type == KeyEventType.KeyUp) onClose()
                    true
                },
        ) {
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(title, style = MaterialTheme.typography.titleLarge)
                content()
            }
        }
    }
}

@Composable
private fun SubtitlesPanel(
    tracks: Tracks,
    tracked: Boolean,
    hasAddon: Boolean,
    loading: Boolean,
    delayMs: Long,
    canDelay: Boolean,
    onSelect: (Tracks.Group?) -> Unit,
    onDelay: (Long) -> Unit,
    onClose: () -> Unit,
) {
    val groups = tracks.groups.filter { it.type == C.TRACK_TYPE_TEXT && it.isSupported }
    val noneSelected = groups.none { it.isSelected }
    val focus = remember { PanelFocus(groups.indexOfFirst { it.isSelected }.takeIf { it >= 0 } ?: ITEM_OFF) }
    KeepPanelFocus(focus, tracks, canDelay)
    val labels = subtitleLabels(groups)
    SidePanel(stringResource(R.string.subtitles), focus, onClose) {
        // Asked by Demian: with no subtitle addon, say so here.
        if (tracked && !hasAddon) {
            Text(stringResource(R.string.no_subtitle_addon), style = MaterialTheme.typography.bodyMedium)
        } else if (tracked && loading) {
            Text(stringResource(R.string.searching_subtitles), style = MaterialTheme.typography.bodyMedium)
        }
        if (canDelay) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                OutlinedButton(onClick = { onDelay(-DELAY_STEP_MS) }, modifier = focus.item(ITEM_EARLIER)) {
                    Text(stringResource(R.string.delay_earlier))
                }
                Text(stringResource(R.string.subtitle_delay, formatDelay(delayMs)))
                OutlinedButton(onClick = { onDelay(DELAY_STEP_MS) }, modifier = focus.item(ITEM_LATER)) {
                    Text(stringResource(R.string.delay_later))
                }
            }
        } else if (!noneSelected) {
            Text(stringResource(R.string.delay_only_addons), style = MaterialTheme.typography.bodySmall)
        }
        LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            item {
                ListItem(
                    selected = noneSelected,
                    onClick = { onSelect(null) },
                    headlineContent = { Text(stringResource(R.string.subtitles_off)) },
                    modifier = focus.item(ITEM_OFF),
                )
            }
            items(groups.withIndex().toList(), key = { it.index }) { (index, group) ->
                ListItem(
                    selected = group.isSelected,
                    onClick = { onSelect(group) },
                    headlineContent = { Text(labels.getOrNull(index) ?: trackLabel(group, index), maxLines = 2) },
                    modifier = focus.item(index),
                )
            }
        }
    }
}

@Composable
private fun AudioPanel(tracks: Tracks, onSelect: (Tracks.Group?) -> Unit, onClose: () -> Unit) {
    val groups = tracks.groups.filter { it.type == C.TRACK_TYPE_AUDIO && it.isSupported }
    val focus = remember { PanelFocus(groups.indexOfFirst { it.isSelected }.coerceAtLeast(0)) }
    KeepPanelFocus(focus, tracks)
    SidePanel(stringResource(R.string.audio), focus, onClose) {
        LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            items(groups.withIndex().toList(), key = { it.index }) { (index, group) ->
                ListItem(
                    selected = group.isSelected,
                    onClick = { onSelect(group) },
                    headlineContent = { Text(trackLabel(group, index)) },
                    modifier = focus.item(index),
                )
            }
        }
    }
}

@Composable
private fun SpeedPanel(speed: Float, onSelect: (Float) -> Unit, onClose: () -> Unit) {
    val focus = remember { PanelFocus(SPEEDS.indexOf(speed).coerceAtLeast(0)) }
    KeepPanelFocus(focus)
    SidePanel(stringResource(R.string.speed), focus, onClose) {
        LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            itemsIndexed(SPEEDS) { index, option ->
                ListItem(
                    selected = option == speed,
                    onClick = { onSelect(option) },
                    headlineContent = { Text(if (option == 1f) stringResource(R.string.speed_normal) else speedLabel(option)) },
                    modifier = focus.item(index),
                )
            }
        }
    }
}

/** "1,25×", con la coma o el punto del idioma de la TV. */
private fun speedLabel(speed: Float): String = NumberFormat.getNumberInstance().format(speed) + "×"

private fun skipLabel(kind: SkipKind): Int = when (kind) {
    SkipKind.RECAP -> R.string.skip_recap
    SkipKind.INTRO -> R.string.skip_intro
    SkipKind.CREDITS -> R.string.skip_credits
}

/**
 * El aviso de que OK salta la intro. No toma el foco (la tecla la atiende el reproductor), así
 * Izquierda y Derecha siguen moviendo el video.
 */
@Composable
private fun SkipHint(kind: SkipKind, modifier: Modifier) {
    Row(
        modifier
            .padding(48.dp)
            .background(Palette.AccentFill, RoundedCornerShape(20.dp))
            .padding(horizontal = 20.dp, vertical = 11.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(stringResource(skipLabel(kind)), fontWeight = FontWeight.Bold)
        Text("OK", style = MaterialTheme.typography.labelSmall, color = Palette.Text.copy(alpha = 0.75f))
    }
}

@Composable
private fun trackLabel(group: Tracks.Group, index: Int): String {
    val format = group.getTrackFormat(0)
    val language = format.language?.takeIf { it != C.LANGUAGE_UNDETERMINED }?.let(::languageName)
    val channels = format.channelCount.takeIf { it > 0 && group.type == C.TRACK_TYPE_AUDIO }?.let {
        when (it) {
            1 -> "mono"
            2 -> "stereo"
            6 -> "5.1"
            8 -> "7.1"
            else -> "$it ch"
        }
    }
    val name = format.label ?: language ?: stringResource(R.string.track, index + 1)
    return listOfNotNull(name, channels).joinToString(" · ")
}

/** Track labels, numbered when several are the same ("Spanish · OpenSubtitles v3 · 2"). */
@Composable
private fun subtitleLabels(groups: List<Tracks.Group>): List<String> {
    val base = groups.mapIndexed { index, group -> trackLabel(group, index) }
    val totals = base.groupingBy { it }.eachCount()
    val seen = mutableMapOf<String, Int>()
    return base.map { label ->
        if ((totals[label] ?: 0) < 2) {
            label
        } else {
            val n = (seen[label] ?: 0) + 1
            seen[label] = n
            "$label · $n"
        }
    }
}

@Composable
private fun NextEpisodeButton(
    next: NextEpisode,
    autoplay: Boolean,
    takeFocus: Boolean,
    onNext: () -> Unit,
    onFocus: (Boolean) -> Unit,
    onDismiss: () -> Unit,
) {
    val focus = remember { FocusRequester() }
    var seconds by remember(next.videoId, autoplay) { mutableIntStateOf(NEXT_COUNTDOWN) }
    LaunchedEffect(next.videoId, takeFocus) {
        if (takeFocus) runCatching { focus.requestFocus() }
    }
    LaunchedEffect(next.videoId, autoplay) {
        if (!autoplay) return@LaunchedEffect
        while (seconds > 0) {
            delay(1_000)
            seconds--
        }
        onNext()
    }
    Box(Modifier.fillMaxSize().padding(48.dp), contentAlignment = Alignment.TopEnd) {
        Button(
            onClick = onNext,
            modifier = Modifier
                .focusRequester(focus)
                .onFocusChanged { onFocus(it.hasFocus) }
                .onPreviewKeyEvent { event ->
                    // Back hides the offer (before the end) and goes back to the video.
                    if (event.key == Key.Back && event.type == KeyEventType.KeyUp && !autoplay) {
                        onFocus(false)
                        onDismiss()
                        true
                    } else {
                        false
                    }
                },
        ) {
            Column {
                Text(stringResource(R.string.next_episode, next.season.toInt(), next.episode.toInt()))
                Text(next.title, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (autoplay) {
                    Text(stringResource(R.string.next_episode_in, seconds), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

private fun select(player: Player, type: Int, group: Tracks.Group?) {
    player.trackSelectionParameters = player.trackSelectionParameters.buildUpon().apply {
        clearOverridesOfType(type)
        if (group == null) {
            setTrackTypeDisabled(type, true)
        } else {
            setTrackTypeDisabled(type, false)
            setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, 0))
        }
    }.build()
}

/** Lo que se repite de una pista de audio entre episodios; null si no dice ni idioma ni nombre. */
private fun audioChoice(group: Tracks.Group): AudioChoice? {
    val format = group.getTrackFormat(0)
    val language = format.language?.takeIf { it != C.LANGUAGE_UNDETERMINED }
    return AudioChoice(language, format.label).takeIf { it.language != null || it.label != null }
}

private fun playingAudio(tracks: Tracks): AudioChoice? =
    tracks.groups.firstOrNull { it.type == C.TRACK_TYPE_AUDIO && it.isSelected }?.let(::audioChoice)

/** La pista más parecida a la elegida: el mismo idioma y nombre; si no, el mismo idioma. */
private fun findAudio(groups: List<Tracks.Group>, wanted: AudioChoice): Tracks.Group? {
    val sameLanguage = groups.filter { audioChoice(it)?.language == wanted.language }
    return sameLanguage.firstOrNull { it.getTrackFormat(0).label == wanted.label }
        ?: sameLanguage.firstOrNull().takeIf { wanted.language != null }
}

/** Id of the selected text track (the addon subtitle's id for the addons' ones). */
private fun selectedTextId(tracks: Tracks): String? =
    tracks.groups.firstOrNull { it.type == C.TRACK_TYPE_TEXT && it.isSelected }?.getTrackFormat(0)?.id

/**
 * Whether a Media3 track id belongs to the subtitle [id]. With side-loaded subtitles Media3 merges
 * several sources and prefixes each track id with its source index ("1:<id>").
 */
internal fun sameTrackId(formatId: String, id: String): Boolean =
    formatId == id || (formatId.endsWith(":$id") && formatId.substringBefore(':').all { it.isDigit() })

private fun formatClock(ms: Long): String {
    val total = ms / 1_000
    val h = total / 3_600
    val m = total / 60 % 60
    val s = total % 60
    return if (h > 0) String.format(Locale.ROOT, "%d:%02d:%02d", h, m, s) else String.format(Locale.ROOT, "%d:%02d", m, s)
}

private fun formatDelay(ms: Long): String {
    val text = String.format(Locale.getDefault(), "%.2f s", ms / 1_000.0)
    return if (ms > 0) "+$text" else text
}

/**
 * The subtitles worth offering: the title's language, the one chosen in Settings, the TV's and
 * English, a few of each. Each one is a file Media3 downloads, so not all of them.
 */
private fun pickSubtitles(all: List<SubtitleTrack>, preferred: List<String>): List<SubtitleTrack> {
    val device = runCatching { Locale.getDefault().isO3Language }.getOrNull()
    val languages = mutableListOf<String>()
    (preferred + listOfNotNull(device, "eng")).forEach { code ->
        if (languages.none { sameLanguage(it, code) }) languages += code
    }
    return languages
        .flatMap { lang -> all.filter { sameLanguage(it.lang, lang) }.take(SUBTITLES_PER_LANGUAGE) }
        .distinctBy { it.id }
}

private fun mediaItem(url: String, subtitles: List<SubtitleTrack>, local: Map<String, Uri>): MediaItem {
    val configurations = subtitles.map { track ->
        MediaItem.SubtitleConfiguration.Builder(local[track.id] ?: Uri.parse(track.url))
            .setId(track.id)
            .setLanguage(track.lang)
            .setLabel(listOfNotNull(track.label ?: languageName(track.lang), track.addon).joinToString(" · "))
            .setMimeType(subtitleMimeType(track.url))
            .setSelectionFlags(0)
            .build()
    }
    return MediaItem.Builder()
        .setUri(url)
        .setSubtitleConfigurations(configurations)
        .build()
}

/** Addons rarely say the format; most serve SubRip, so that's the default. */
private fun subtitleMimeType(url: String): String {
    val path = Uri.parse(url).path.orEmpty().lowercase(Locale.ROOT)
    return when {
        path.endsWith(".vtt") -> MimeTypes.TEXT_VTT
        path.endsWith(".ass") || path.endsWith(".ssa") -> MimeTypes.TEXT_SSA
        path.endsWith(".ttml") || path.endsWith(".dfxp") -> MimeTypes.APPLICATION_TTML
        else -> MimeTypes.APPLICATION_SUBRIP
    }
}
