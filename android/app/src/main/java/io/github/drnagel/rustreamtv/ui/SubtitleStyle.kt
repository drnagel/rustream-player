package io.github.drnagel.rustreamtv.ui

import android.content.Context
import android.graphics.Color
import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.CaptionStyleCompat
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Los colores de los subtítulos que se ofrecen: los mismos que el escritorio. */
internal enum class SubtitleColor(val label: Int, val argb: Int) {
    WHITE(R.string.color_white, 0xFFFFFFFF.toInt()),
    YELLOW(R.string.color_yellow, 0xFFFFE14D.toInt()),
    CYAN(R.string.color_cyan, 0xFF7FD8FF.toInt()),
    GREEN(R.string.color_green, 0xFF8CF08C.toInt()),
    GRAY(R.string.color_gray, 0xFFC8C8C8.toInt()),
}

/** Lo que separa los subtítulos de la imagen. */
internal enum class SubtitleBackground(val label: Int) {
    OUTLINE(R.string.background_outline),
    SHADOW(R.string.background_shadow),
    BOX(R.string.background_box),
    SOLID(R.string.background_solid),
}

/** Cómo se ven los subtítulos. El núcleo no guarda esto: va en las preferencias de la app. */
internal data class SubtitleStyle(
    val color: SubtitleColor = SubtitleColor.WHITE,
    val background: SubtitleBackground = SubtitleBackground.OUTLINE,
) {
    @OptIn(UnstableApi::class)
    fun caption(): CaptionStyleCompat {
        val box = when (background) {
            SubtitleBackground.BOX -> 0x99000000.toInt()
            SubtitleBackground.SOLID -> Color.BLACK
            else -> Color.TRANSPARENT
        }
        val edge = when (background) {
            SubtitleBackground.OUTLINE -> CaptionStyleCompat.EDGE_TYPE_OUTLINE
            SubtitleBackground.SHADOW -> CaptionStyleCompat.EDGE_TYPE_DROP_SHADOW
            else -> CaptionStyleCompat.EDGE_TYPE_NONE
        }
        return CaptionStyleCompat(color.argb, box, Color.TRANSPARENT, edge, Color.BLACK, null)
    }

    companion object {
        private const val PREF_COLOR = "subtitle_color"
        private const val PREF_BACKGROUND = "subtitle_background"

        private val state = MutableStateFlow(SubtitleStyle())
        val current: StateFlow<SubtitleStyle> = state.asStateFlow()

        fun load(context: Context) {
            val prefs = CoreRepository.prefs(context)
            fun saved(key: String) = prefs.getString(key, null)
            state.value = SubtitleStyle(
                SubtitleColor.entries.firstOrNull { it.name == saved(PREF_COLOR) } ?: SubtitleColor.WHITE,
                SubtitleBackground.entries.firstOrNull { it.name == saved(PREF_BACKGROUND) }
                    ?: SubtitleBackground.OUTLINE,
            )
        }

        fun set(context: Context, style: SubtitleStyle) {
            CoreRepository.prefs(context).edit()
                .putString(PREF_COLOR, style.color.name)
                .putString(PREF_BACKGROUND, style.background.name)
                .apply()
            state.value = style
        }
    }
}
