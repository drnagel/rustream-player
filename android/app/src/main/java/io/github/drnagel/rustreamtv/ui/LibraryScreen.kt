package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.TitleCard

@Composable
fun LibraryScreen(onOpen: (TitleCard) -> Unit) {
    val items by CoreRepository.library.collectAsStateWithLifecycle()
    val focus = rememberCardFocus("library")
    if (items.isEmpty()) {
        Column(Modifier.padding(horizontal = 48.dp, vertical = 32.dp)) {
            Text(stringResource(R.string.menu_library), style = MaterialTheme.typography.headlineSmall)
        }
        Message(stringResource(R.string.library_empty))
    } else {
        TitleGrid(items, onOpen, focus, title = stringResource(R.string.menu_library))
        focus.Restore(ready = true)
    }
}
