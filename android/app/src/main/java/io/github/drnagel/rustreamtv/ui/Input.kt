package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.tv.material3.Border
import androidx.tv.material3.ClickableSurfaceDefaults
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Surface
import androidx.tv.material3.Text

private val fieldShape = RoundedCornerShape(8.dp)

/**
 * One-line text field for the remote. Moving over it with the arrows doesn't open the
 * keyboard: OK does. While typing, up and down (and left or right at the ends of the text)
 * move on to the next control, Back leaves the field, and the keyboard's action key submits
 * and closes the keyboard. A plain text field keeps the arrows to move its cursor and traps
 * the focus.
 */
@Composable
internal fun TvTextField(
    value: String,
    onValueChange: (String) -> Unit,
    hint: String,
    onSubmit: () -> Unit,
    modifier: Modifier = Modifier,
    keyboardType: KeyboardType = KeyboardType.Text,
    imeAction: ImeAction = ImeAction.Search,
    focusRequester: FocusRequester = remember { FocusRequester() },
) {
    var editing by remember { mutableStateOf(false) }
    // Give the focus back to the box when editing ends without moving on (Back, submit).
    var refocus by remember { mutableStateOf(false) }
    var text by remember { mutableStateOf(TextFieldValue(value, TextRange(value.length))) }
    if (text.text != value) text = TextFieldValue(value, TextRange(value.length))
    val keyboard = LocalSoftwareKeyboardController.current
    val focusManager = LocalFocusManager.current
    val colors = MaterialTheme.colorScheme

    fun stop() {
        keyboard?.hide()
        refocus = true
        editing = false
    }

    LaunchedEffect(editing) {
        if (!editing && refocus) {
            refocus = false
            runCatching { focusRequester.requestFocus() }
        }
    }

    Box(modifier) {
        if (editing) {
            val field = remember { FocusRequester() }
            var hadFocus by remember { mutableStateOf(false) }
            LaunchedEffect(Unit) {
                runCatching { field.requestFocus() }
                keyboard?.show()
            }
            BasicTextField(
                value = text,
                onValueChange = {
                    text = it
                    if (it.text != value) onValueChange(it.text)
                },
                singleLine = true,
                textStyle = MaterialTheme.typography.titleMedium.copy(color = colors.onSurface),
                cursorBrush = SolidColor(colors.onSurface),
                keyboardOptions = KeyboardOptions(keyboardType = keyboardType, imeAction = imeAction),
                keyboardActions = KeyboardActions(onAny = {
                    stop()
                    onSubmit()
                }),
                modifier = Modifier
                    .fillMaxWidth()
                    .focusRequester(field)
                    .onFocusChanged {
                        if (it.isFocused) {
                            hadFocus = true
                        } else if (hadFocus) {
                            // The focus moved on: show the box again, without the keyboard.
                            keyboard?.hide()
                            editing = false
                        }
                    }
                    .onPreviewKeyEvent { event ->
                        val direction = when (event.key) {
                            Key.DirectionUp -> FocusDirection.Up
                            Key.DirectionDown -> FocusDirection.Down
                            Key.DirectionLeft -> FocusDirection.Left.takeIf { text.selection.start == 0 }
                            Key.DirectionRight ->
                                FocusDirection.Right.takeIf { text.selection.end == text.text.length }
                            else -> null
                        }
                        when {
                            event.key == Key.Back -> {
                                if (event.type == KeyEventType.KeyUp) stop()
                                true
                            }
                            event.key == Key.DirectionCenter -> {
                                if (event.type == KeyEventType.KeyUp) keyboard?.show()
                                true
                            }
                            direction != null -> {
                                if (event.type == KeyEventType.KeyDown) {
                                    keyboard?.hide()
                                    focusManager.moveFocus(direction)
                                }
                                true
                            }
                            else -> false
                        }
                    },
                decorationBox = { inner ->
                    Box(
                        Modifier
                            .border(3.dp, colors.onSurface, fieldShape)
                            .padding(horizontal = 16.dp, vertical = 12.dp),
                    ) {
                        if (text.text.isEmpty()) Hint(hint)
                        inner()
                    }
                },
            )
        } else {
            Surface(
                onClick = { editing = true },
                modifier = Modifier
                    .fillMaxWidth()
                    .focusRequester(focusRequester),
                shape = ClickableSurfaceDefaults.shape(fieldShape),
                scale = ClickableSurfaceDefaults.scale(focusedScale = 1f),
                colors = ClickableSurfaceDefaults.colors(
                    containerColor = Color.Transparent,
                    focusedContainerColor = colors.surfaceVariant,
                    contentColor = colors.onSurface,
                    focusedContentColor = colors.onSurface,
                ),
                border = ClickableSurfaceDefaults.border(
                    border = Border(BorderStroke(1.dp, colors.border), shape = fieldShape),
                    focusedBorder = Border(BorderStroke(3.dp, colors.onSurface), shape = fieldShape),
                ),
            ) {
                Box(Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
                    if (value.isEmpty()) {
                        Hint(hint)
                    } else {
                        Text(value, style = MaterialTheme.typography.titleMedium, maxLines = 1)
                    }
                }
            }
        }
    }
}

@Composable
private fun Hint(hint: String) {
    Text(
        hint,
        style = MaterialTheme.typography.titleMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 1,
    )
}
