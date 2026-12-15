package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.Button
import androidx.tv.material3.ListItem
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository

@Composable
fun AddonsScreen() {
    val addons by CoreRepository.addons.collectAsStateWithLifecycle()
    var url by rememberSaveable { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    // Uninstalling takes two presses, so a stray OK doesn't remove an addon.
    var confirm by remember { mutableStateOf<String?>(null) }
    // One requester per addon, to move the focus to a neighbor before removing one.
    val requesters = remember { mutableMapOf<String, FocusRequester>() }
    val urlField = remember { FocusRequester() }
    val install = {
        if (url.isNotBlank()) {
            error = CoreRepository.install(url)
            if (error == null) url = ""
        }
    }

    Column(
        Modifier.fillMaxSize().padding(horizontal = 48.dp, vertical = 32.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
            TvTextField(
                value = url,
                onValueChange = { url = it; error = null },
                hint = stringResource(R.string.addon_url_hint),
                onSubmit = install,
                focusRequester = urlField,
                keyboardType = KeyboardType.Uri,
                imeAction = ImeAction.Done,
                modifier = Modifier.width(560.dp),
            )
            Button(onClick = install) { Text(stringResource(R.string.install)) }
        }
        error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        LazyColumn(
            contentPadding = PaddingValues(bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.fillMaxWidth(0.8f),
        ) {
            itemsIndexed(addons, key = { _, addon -> addon.url }) { index, addon ->
                ListItem(
                    selected = false,
                    modifier = Modifier.focusRequester(requesters.getOrPut(addon.url) { FocusRequester() }),
                    onClick = {
                        if (addon.removable && confirm == addon.url) {
                            // Keep the focus in the list: on the next addon, or the previous one.
                            val neighbor = addons.getOrNull(index + 1) ?: addons.getOrNull(index - 1)
                            runCatching { (neighbor?.let { requesters[it.url] } ?: urlField).requestFocus() }
                            requesters.remove(addon.url)
                            CoreRepository.uninstall(addon)
                            confirm = null
                        } else if (addon.removable) {
                            confirm = addon.url
                        }
                    },
                    headlineContent = { Text(addon.name) },
                    supportingContent = {
                        Text(
                            when {
                                confirm == addon.url -> stringResource(R.string.confirm_uninstall)
                                else -> addon.description ?: addon.url
                            },
                            maxLines = 2,
                        )
                    },
                    trailingContent = {
                        Text(
                            stringResource(if (addon.removable) R.string.uninstall else R.string.protected_addon),
                        )
                    },
                )
            }
        }
    }
}
