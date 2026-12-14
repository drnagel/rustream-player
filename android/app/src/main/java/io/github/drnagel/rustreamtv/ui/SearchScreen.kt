package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.Button
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.LoadStatus
import io.github.drnagel.rustreamtv.ffi.TitleCard

@Composable
fun SearchScreen(onOpen: (TitleCard) -> Unit) {
    val state by CoreRepository.search.collectAsStateWithLifecycle()
    var query by rememberSaveable { mutableStateOf("") }
    var searched by rememberSaveable { mutableStateOf("") }
    val submit = {
        if (query.isNotBlank()) {
            searched = query.trim()
            CoreRepository.search(searched)
        }
    }

    Column(Modifier.fillMaxSize().padding(top = 32.dp), verticalArrangement = Arrangement.spacedBy(24.dp)) {
        Row(
            Modifier.padding(horizontal = 48.dp),
            horizontalArrangement = Arrangement.spacedBy(16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TvTextField(
                value = query,
                onValueChange = { query = it },
                hint = stringResource(R.string.search_hint),
                onSubmit = submit,
                modifier = Modifier.width(480.dp),
            )
            Button(onClick = submit) { Text(stringResource(R.string.search)) }
        }
        when {
            searched.isEmpty() -> Message(stringResource(R.string.search_empty))
            state.rows.isEmpty() && state.status == LoadStatus.LOADING -> Message(stringResource(R.string.loading))
            state.rows.isEmpty() -> Message(stringResource(R.string.no_results))
            else -> LazyColumn(
                contentPadding = PaddingValues(bottom = 32.dp),
                verticalArrangement = Arrangement.spacedBy(24.dp),
            ) {
                items(state.rows, key = { "${it.addonName}/${it.kind}/${it.catalogId}" }) { row ->
                    TitleRow(rowTitle(row), row.items, onOpen)
                }
            }
        }
    }
}
