package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import androidx.tv.material3.Text

/** Cuántas opciones quedan a la vista por encima de la elegida al abrir la lista. */
private const val ABOVE_SELECTED = 2

/**
 * Un desplegable como los del escritorio: un botón con lo elegido (y arriba, si hay, el nombre del
 * filtro) que al apretarlo abre la lista vertical, con lo elegido marcado y enfocado. La lista es
 * perezosa y solo existe mientras está abierta, así que un menú largo no cuesta nada.
 */
@Composable
internal fun Dropdown(
    options: List<String>,
    selected: Int,
    onPick: (Int) -> Unit,
    modifier: Modifier = Modifier,
    caption: String? = null,
    listWidth: Dp = 260.dp,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        FocusPanel(onClick = { open = true }, corner = 18.dp, selected = open, modifier = modifier) {
            Row(
                Modifier.padding(horizontal = 16.dp, vertical = 7.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (caption != null) Text(caption, fontSize = 13.sp, color = Palette.Muted)
                Text(
                    options.getOrNull(selected).orEmpty(),
                    fontWeight = FontWeight.SemiBold,
                    fontSize = 13.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.widthIn(max = 220.dp),
                )
                StrokeIcon(Icons.CHEVRON_DOWN, Palette.Soft, 12.dp)
            }
        }
        if (open) {
            DropdownList(options, selected, listWidth, Alignment.TopStart, onPick) { open = false }
        }
    }
}

/** La lista abierta de un desplegable, [drop] más abajo que el borde de arriba de quien la muestra. */
@Composable
internal fun DropdownList(
    options: List<String>,
    selected: Int,
    width: Dp,
    alignment: Alignment,
    onPick: (Int) -> Unit,
    drop: Dp = 40.dp,
    onClose: () -> Unit,
) {
    val chosen = remember { FocusRequester() }
    val target = selected.coerceIn(0, (options.size - 1).coerceAtLeast(0))
    val list = rememberLazyListState((target - ABOVE_SELECTED).coerceAtLeast(0))
    LaunchedEffect(Unit) { runCatching { chosen.requestFocus() } }
    // Si se abrió manteniendo OK, la tecla sigue apretada: hasta que se la vuelva a apretar no cuenta,
    // o al soltarla se elegiría la primera opción.
    var armed by remember { mutableStateOf(false) }
    val below = with(LocalDensity.current) { drop.roundToPx() }
    Popup(
        alignment = alignment,
        offset = IntOffset(0, below),
        onDismissRequest = onClose,
        properties = PopupProperties(focusable = true),
    ) {
        LazyColumn(
            state = list,
            modifier = Modifier
                .onPreviewKeyEvent {
                    if (it.type == KeyEventType.KeyDown && it.nativeKeyEvent.repeatCount == 0) armed = true
                    !armed
                }
                .width(width)
                .heightIn(max = 300.dp)
                .background(Palette.Card, RoundedCornerShape(12.dp))
                .border(1.dp, Palette.Border, RoundedCornerShape(12.dp))
                .padding(6.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            itemsIndexed(options) { index, option ->
                FocusPanel(
                    onClick = {
                        onClose()
                        if (index != selected) onPick(index)
                    },
                    selected = index == selected,
                    modifier = Modifier
                        .fillMaxWidth()
                        .then(if (index == target) Modifier.focusRequester(chosen) else Modifier),
                ) {
                    Row(
                        Modifier.padding(horizontal = 14.dp, vertical = 9.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            option,
                            fontSize = 14.sp,
                            fontWeight = if (index == selected) FontWeight.Bold else FontWeight.Medium,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                        if (index == selected) StrokeIcon(Icons.CHECK, Palette.Accent, 14.dp)
                    }
                }
            }
        }
    }
}

/** Un interruptor. Solo dibuja: el foco y el clic son de la fila que lo contiene. */
@Composable
internal fun Switch(on: Boolean, modifier: Modifier = Modifier) {
    Box(
        modifier
            .width(38.dp)
            .background(if (on) Palette.AccentFill else Palette.SwitchOff, RoundedCornerShape(11.dp))
            .padding(3.dp),
        contentAlignment = if (on) Alignment.CenterEnd else Alignment.CenterStart,
    ) {
        Box(Modifier.background(Palette.Text, RoundedCornerShape(8.dp)).padding(8.dp))
    }
}

/** El nombre de una opción y, debajo, para qué sirve. */
@Composable
internal fun TitleAndHelp(title: String, help: String?, modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(title, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
        if (help != null) Text(help, fontSize = 12.sp, color = Palette.Muted)
    }
}
