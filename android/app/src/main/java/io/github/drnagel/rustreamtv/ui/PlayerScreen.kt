package io.github.drnagel.rustreamtv.ui

import android.net.Uri
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import androidx.media3.ui.SubtitleView
import androidx.tv.material3.Button
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.NextEpisode
import io.github.drnagel.rustreamtv.ffi.PlaybackStart
import io.github.drnagel.rustreamtv.ffi.SubtitleTrack
import java.util.Locale
import kotlinx.coroutines.delay

/** Seconds before the next episode starts by itself (binge watching). */
private const val NEXT_COUNTDOWN = 5

/** Subtitles kept per language, so the menu stays short and few files are downloaded. */
private const val SUBTITLES_PER_LANGUAGE = 3

/**
 * Plays a direct URL with Media3; the remote drives the standard controls. When [tracked], the
 * core gets the progress (resume, Continue watching, watched), the addons' subtitles are added
 * and the next episode is offered at the end.
 */
@Composable
fun PlayerScreen(start: PlaybackStart, tracked: Boolean, onClose: () -> Unit) {
    val context = LocalContext.current
    var current by remember(start) { mutableStateOf(start) }
    val settings by CoreRepository.settings.collectAsStateWithLifecycle()
    val state by CoreRepository.player.collectAsStateWithLifecycle()
    var ended by remember { mutableStateOf(false) }
    var applied by remember { mutableStateOf<List<SubtitleTrack>>(emptyList()) }
    val player = remember { ExoPlayer.Builder(context).build() }

    LaunchedEffect(current) {
        ended = false
        applied = emptyList()
        player.setMediaItem(mediaItem(current.url, emptyList()), current.resumeMs?.toLong() ?: 0L)
        player.playWhenReady = true
        player.prepare()
    }

    // Audio and subtitle languages chosen in Settings (codes like "spa"; Media3 normalizes them).
    LaunchedEffect(settings?.audioLanguage, settings?.subtitlesLanguage) {
        player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
            .setPreferredAudioLanguage(settings?.audioLanguage)
            .setPreferredTextLanguage(settings?.subtitlesLanguage)
            .build()
    }

    // The addons' subtitles go into the media item once every addon has answered. That restarts
    // loading from the same position once, usually in the first seconds.
    val tracks = remember(state?.subtitles, settings?.subtitlesLanguage) {
        pickSubtitles(state?.subtitles.orEmpty(), settings?.subtitlesLanguage)
    }
    LaunchedEffect(tracks, state?.subtitlesLoading) {
        if (!tracked || state?.subtitlesLoading != false || tracks.isEmpty() || tracks == applied) {
            return@LaunchedEffect
        }
        applied = tracks
        val position = player.currentPosition
        player.setMediaItem(mediaItem(current.url, tracks), position)
        player.prepare()
    }

    // Progress, once a second while playing.
    LaunchedEffect(player) {
        if (!tracked) return@LaunchedEffect
        while (true) {
            delay(1_000)
            if (player.isPlaying && player.duration > 0) {
                CoreRepository.playerTime(player.currentPosition, player.duration)
            }
        }
    }

    // Leaving the app (Home button) pauses, so the progress stays where the user left.
    LifecycleStartEffect(player) {
        onStopOrDispose { player.pause() }
    }

    DisposableEffect(player) {
        val listener = object : Player.Listener {
            override fun onPlaybackStateChanged(playbackState: Int) {
                if (!tracked) {
                    ended = playbackState == Player.STATE_ENDED
                    return
                }
                when (playbackState) {
                    Player.STATE_READY -> CoreRepository.playerLoaded()
                    Player.STATE_ENDED -> {
                        ended = true
                        CoreRepository.playerEnded()
                    }
                    else -> {}
                }
            }

            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                if (tracked) CoreRepository.playerPaused(!playWhenReady)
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
            if (tracked) CoreRepository.stopPlayback()
        }
    }

    val goNext: () -> Unit = {
        val next = CoreRepository.playNext()
        if (next != null) {
            current = next
        } else {
            onClose()
        }
    }

    val size = settings?.subtitlesSize?.toInt() ?: 100
    val offset = settings?.subtitlesOffset?.toInt() ?: 5
    Box(Modifier.fillMaxSize()) {
        AndroidView(
            factory = { ctx ->
                PlayerView(ctx).apply {
                    this.player = player
                    keepScreenOn = true
                    isFocusable = true
                    requestFocus()
                }
            },
            // Size and height of the subtitles, from Settings.
            update = { view ->
                view.subtitleView?.setFractionalTextSize(SubtitleView.DEFAULT_TEXT_SIZE_FRACTION * size / 100f)
                view.subtitleView?.setBottomPaddingFraction(offset / 100f)
            },
            modifier = Modifier.fillMaxSize(),
        )
        val next = state?.nextEpisode
        if (tracked && ended && next != null) {
            NextEpisodeButton(next, autoplay = settings?.bingeWatching == true, onNext = goNext)
        }
        if (tracked && state?.hasSubtitleAddon == false) {
            NoSubtitleAddonHint()
        }
    }
}

@Composable
private fun NextEpisodeButton(next: NextEpisode, autoplay: Boolean, onNext: () -> Unit) {
    val focus = remember { FocusRequester() }
    var seconds by remember(next.videoId) { mutableIntStateOf(NEXT_COUNTDOWN) }
    LaunchedEffect(next.videoId) {
        runCatching { focus.requestFocus() }
        if (!autoplay) return@LaunchedEffect
        while (seconds > 0) {
            delay(1_000)
            seconds--
        }
        onNext()
    }
    Box(Modifier.fillMaxSize().padding(48.dp), contentAlignment = Alignment.BottomEnd) {
        Button(onClick = onNext, modifier = Modifier.focusRequester(focus)) {
            Column {
                Text(stringResource(R.string.next_episode, next.season.toInt(), next.episode.toInt()))
                Text(next.title, style = MaterialTheme.typography.bodySmall)
                if (autoplay) {
                    Text(stringResource(R.string.next_episode_in, seconds), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

/** With no subtitle addon there's nothing to choose; say so for a few seconds at the start. */
@Composable
private fun NoSubtitleAddonHint() {
    var visible by remember { mutableStateOf(true) }
    LaunchedEffect(Unit) {
        delay(6_000)
        visible = false
    }
    if (!visible) return
    Box(Modifier.fillMaxSize().padding(32.dp), contentAlignment = Alignment.TopCenter) {
        Text(
            stringResource(R.string.no_subtitle_addon),
            modifier = Modifier
                .background(Color.Black.copy(alpha = 0.7f), MaterialTheme.shapes.small)
                .padding(horizontal = 16.dp, vertical = 8.dp),
        )
    }
}

/**
 * The subtitles worth offering: the language chosen in Settings, the TV's language and
 * English, a few of each. Each one is a file Media3 downloads, so not all of them.
 */
private fun pickSubtitles(all: List<SubtitleTrack>, preferred: String?): List<SubtitleTrack> {
    val languages = listOfNotNull(preferred, runCatching { Locale.getDefault().isO3Language }.getOrNull(), "eng")
        .distinct()
    return languages
        .flatMap { lang -> all.filter { sameLanguage(it.lang, lang) }.take(SUBTITLES_PER_LANGUAGE) }
        .distinctBy { it.id }
}

private fun mediaItem(url: String, subtitles: List<SubtitleTrack>): MediaItem {
    val configurations = subtitles.map { track ->
        val language = languageName(track.lang)
        MediaItem.SubtitleConfiguration.Builder(Uri.parse(track.url))
            .setId(track.id)
            .setLanguage(track.lang)
            .setLabel(listOfNotNull(track.label ?: language, track.addon).joinToString(" · "))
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

