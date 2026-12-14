package io.github.drnagel.rustreamtv.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.TitleCard

@Composable
fun LibraryScreen(onOpen: (TitleCard) -> Unit) {
    val items by CoreRepository.library.collectAsStateWithLifecycle()
    if (items.isEmpty()) {
        Message(stringResource(R.string.library_empty))
    } else {
        TitleGrid(items, onOpen)
    }
}
