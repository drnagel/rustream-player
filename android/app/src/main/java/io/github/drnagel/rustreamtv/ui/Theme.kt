package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.ClickableSurfaceDefaults
import androidx.tv.material3.Border
import androidx.tv.material3.ExperimentalTvMaterial3Api
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Surface
import androidx.tv.material3.Text
import androidx.tv.material3.Typography
import androidx.tv.material3.darkColorScheme
import io.github.drnagel.rustreamtv.R

/**
 * Colores de Rustream Player (escritorio, `theme.slint` de `main` desde la 0.6.0): fondos
 * oscuros con un toque violeta y acento violeta. Todo son colores planos o degradados simples:
 * no cuestan memoria ni CPU.
 */
internal object Palette {
    val Bg = Color(0xFF0D0B13)
    val Panel = Color(0xFF120F1B)
    val Card = Color(0xFF1A1625)
    /** Una tarjeta o fila enfocada. */
    val CardFocused = Color(0xFF241E34)
    val Border = Color(0xFF2A2340)
    /** Acento violeta: detalles (etiquetas, marcas, "TV") y el aro de foco. */
    val Accent = Color(0xFFA58BFF)
    /** Lo seleccionado: violeta translúcido con texto blanco. */
    val Selected = Color(0x338B6CF0)
    val SelectedBorder = Color(0x59A58BFF)
    val FocusRing = Color(0xFFA58BFF)
    val Text = Color(0xFFF2EFF9)
    val Soft = Color(0xFFACA5BF)
    val Muted = Color(0xFF948DA8)
    val Good = Color(0xFF51CF66)
    val Warn = Color(0xFFFCC419)
    val Bad = Color(0xFFFF6B6B)
    val Huge = Color(0xFFFFA94D)

    /** El relleno de los botones principales: degradado violeta con texto blanco. */
    val AccentFill = Brush.horizontalGradient(listOf(Color(0xFF7650E0), Color(0xFF5A3EC4)))

    /** El fondo de un interruptor apagado. */
    val SwitchOff = Brush.horizontalGradient(listOf(Color(0xFF3A3250), Color(0xFF3A3250)))

    /** Resplandor violeta arriba de las pantallas (un degradado, se dibuja una vez). */
    val Glow = Brush.verticalGradient(listOf(Color(0x2E6A4BD0), Color.Transparent))

    /** Barra lateral: degradado vertical apenas más claro arriba. */
    val PanelFill = Brush.verticalGradient(
        0f to Color(0xFF17122A),
        0.6f to Color(0xFF110E19),
        1f to Color(0xFF0F0C16),
    )
}

/** Plus Jakarta Sans, la tipografía del escritorio (tres pesos, ~380 kB). */
internal val AppFont = FontFamily(
    Font(R.font.plusjakartasans_regular, FontWeight.Normal),
    Font(R.font.plusjakartasans_regular, FontWeight.Medium),
    Font(R.font.plusjakartasans_semibold, FontWeight.SemiBold),
    Font(R.font.plusjakartasans_bold, FontWeight.Bold),
    Font(R.font.plusjakartasans_bold, FontWeight.ExtraBold),
)

internal fun appColors() = darkColorScheme(
    primary = Palette.Accent,
    onPrimary = Palette.Bg,
    secondary = Palette.Accent,
    background = Palette.Bg,
    onBackground = Palette.Text,
    surface = Palette.Bg,
    onSurface = Palette.Text,
    surfaceVariant = Palette.Card,
    onSurfaceVariant = Palette.Muted,
    // Lo enfocado en los componentes de serie (botones, listas, chips): fondo claro y texto oscuro.
    // Los botones usan `onSurface` de fondo, así que el texto no puede ser claro.
    inverseSurface = Palette.Text,
    inverseOnSurface = Palette.Bg,
    secondaryContainer = Palette.Selected,
    onSecondaryContainer = Palette.Text,
    border = Palette.Border,
    borderVariant = Palette.Border,
)

internal fun appTypography(): Typography {
    val base = Typography()
    // Sin separación extra entre letras (el escritorio no la usa).
    fun androidx.compose.ui.text.TextStyle.f() = copy(fontFamily = AppFont, letterSpacing = 0.sp)
    return Typography(
        displayLarge = base.displayLarge.f(), displayMedium = base.displayMedium.f(),
        displaySmall = base.displaySmall.f(), headlineLarge = base.headlineLarge.f(),
        headlineMedium = base.headlineMedium.f(), headlineSmall = base.headlineSmall.f(),
        titleLarge = base.titleLarge.f(), titleMedium = base.titleMedium.f(),
        titleSmall = base.titleSmall.f(), bodyLarge = base.bodyLarge.f(),
        bodyMedium = base.bodyMedium.f(), bodySmall = base.bodySmall.f(),
        labelLarge = base.labelLarge.f(), labelMedium = base.labelMedium.f(),
        labelSmall = base.labelSmall.f(),
    )
}

/**
 * Un panel enfocable del estilo del escritorio: tarjeta oscura que al enfocar se aclara y
 * recibe un borde blanco. Sin escala ni brillo, para no gastar GPU en equipos modestos.
 */
@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
internal fun FocusPanel(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    selected: Boolean = false,
    corner: Dp = 10.dp,
    onLongClick: (() -> Unit)? = null,
    content: @Composable () -> Unit,
) {
    val shape = RoundedCornerShape(corner)
    Surface(
        onClick = onClick,
        onLongClick = onLongClick,
        enabled = enabled,
        modifier = modifier,
        shape = ClickableSurfaceDefaults.shape(shape, shape, shape, shape, shape),
        colors = ClickableSurfaceDefaults.colors(
            containerColor = if (selected) Palette.Selected else Palette.Card,
            contentColor = Palette.Text,
            focusedContainerColor = Palette.CardFocused,
            focusedContentColor = Palette.Text,
            pressedContainerColor = Palette.CardFocused,
            pressedContentColor = Palette.Text,
            disabledContainerColor = Palette.Card,
            disabledContentColor = Palette.Muted,
        ),
        border = ClickableSurfaceDefaults.border(
            border = Border(
                BorderStroke(1.dp, if (selected) Palette.SelectedBorder else Color.Transparent),
                shape = shape,
            ),
            focusedBorder = Border(BorderStroke(2.dp, Palette.FocusRing), shape = shape),
            pressedBorder = Border(BorderStroke(2.dp, Palette.FocusRing), shape = shape),
        ),
        scale = ClickableSurfaceDefaults.scale(scale = 1f, focusedScale = 1f, pressedScale = 1f),
        content = { content() },
    )
}

/** Los íconos del escritorio (trazos de 24x24), dibujados con la API de trazos de Compose. */
internal object Icons {
    const val HOME = "M3 11 L12 3 L21 11 M5 9.5 L5 21 L19 21 L19 9.5"
    const val DISCOVER = "M12 2 A10 10 0 1 0 12 22 A10 10 0 1 0 12 2 Z M16 8 L14 14 L8 16 L10 10 Z"
    const val LIBRARY = "M4 4 L4 20 M9 4 L9 20 M14 4.5 L19 19.5"
    const val ADDONS = "M12 2 A10 10 0 1 0 12 22 A10 10 0 1 0 12 2 Z M12 7 L12 17 M7 12 L17 12"
    const val SETTINGS = "M12 8 A4 4 0 1 0 12 16 A4 4 0 1 0 12 8 Z M12 1.5 L12 4.5 M12 19.5 L12 22.5 M1.5 12 L4.5 12 M19.5 12 L22.5 12 M4.6 4.6 L6.7 6.7 M17.3 17.3 L19.4 19.4 M4.6 19.4 L6.7 17.3 M17.3 6.7 L19.4 4.6"
    const val CHEVRON_UP = "M6 15 L12 9 L18 15"
    const val TRASH = "M4 7 L20 7 M9 7 L9 4 L15 4 L15 7 M6 7 L7 20 L17 20 L18 7"
    const val CHEVRON_DOWN = "M6 9 L12 15 L18 9"
    const val CHECK = "M5 12.5 L10 17.5 L19 7"
    const val SEARCH = "M11 4 A7 7 0 1 0 11 18 A7 7 0 1 0 11 4 Z M16 16 L21 21"
    const val PLAY = "M7 4 L19 12 L7 20 Z"
    const val USER = "M12 4 A4 4 0 1 0 12 12 A4 4 0 1 0 12 4 Z M4 21 A8 7 0 0 1 20 21"
}

@Composable
internal fun StrokeIcon(path: String, tint: Color, size: Dp = 20.dp, modifier: Modifier = Modifier) {
    val parsed = remember(path) { PathParser().parsePathString(path).toPath() }
    Canvas(modifier.size(size)) {
        val scale = this.size.width / 24f
        withTransform({ scale(scale, scale, pivot = Offset.Zero) }) {
            drawPath(parsed, tint, style = Stroke(width = 2f, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}

/** Un recuadro de color suave con texto, como las etiquetas (Tag) del escritorio. */
@Composable
internal fun Chip(text: String, tint: Color, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(5.dp)
    Box(
        modifier
            .background(tint.copy(alpha = 0.14f), shape)
            .border(1.dp, tint.copy(alpha = 0.35f), shape)
            .padding(horizontal = 6.dp, vertical = 2.dp),
    ) {
        Text(text, color = tint, style = MaterialTheme.typography.labelSmall, maxLines = 1)
    }
}
