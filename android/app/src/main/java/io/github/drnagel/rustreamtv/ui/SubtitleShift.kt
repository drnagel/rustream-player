package io.github.drnagel.rustreamtv.ui

import android.content.Context
import android.net.Uri
import java.io.File
import java.net.URL
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Subtitle delay for the addons' subtitles: Media3 has no delay setting, so the file is
 * downloaded once, its times are moved and Media3 gets the copy. Works with SubRip and WebVTT.
 */
internal class SubtitleShifter(context: Context) {
    private val dir = File(context.cacheDir, "subtitles").apply { mkdirs() }
    private val originals = mutableMapOf<String, String>()

    /** A local copy of the subtitle at [url] with every time moved by [delayMs]. */
    suspend fun shifted(id: String, url: String, delayMs: Long): Uri? = withContext(Dispatchers.IO) {
        runCatching {
            val text = originals.getOrPut(url) { URL(url).openStream().use { it.readBytes() }.decodeToString() }
            val file = File(dir, "${id.hashCode().toUInt()}_$delayMs.sub")
            if (!file.exists()) file.writeText(shiftTimes(text, delayMs))
            Uri.fromFile(file)
        }.getOrNull()
    }

    /** The copies are only for this playback. */
    fun clear() {
        dir.listFiles()?.forEach { it.delete() }
    }
}

private val TIME = Regex("""(?:(\d{1,2}):)?(\d{2}):(\d{2})([,.])(\d{3})""")

/** Moves the times on the cue lines ("00:01:02,500 --> 00:01:04,000") by [delayMs]. */
internal fun shiftTimes(text: String, delayMs: Long): String =
    text.lineSequence().joinToString("\n") { line ->
        if (!line.contains("-->")) return@joinToString line
        TIME.replace(line) { match ->
            val (hours, minutes, seconds, separator, millis) = match.destructured
            val total = (hours.toLongOrNull() ?: 0) * 3_600_000 + minutes.toLong() * 60_000 +
                seconds.toLong() * 1_000 + millis.toLong() + delayMs
            formatTime(total.coerceAtLeast(0), separator)
        }
    }

private fun formatTime(ms: Long, separator: String): String =
    String.format(Locale.ROOT, "%02d:%02d:%02d%s%03d", ms / 3_600_000, ms / 60_000 % 60, ms / 1_000 % 60, separator, ms % 1_000)
