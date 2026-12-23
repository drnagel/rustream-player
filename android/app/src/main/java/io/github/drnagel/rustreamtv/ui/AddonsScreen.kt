package io.github.drnagel.rustreamtv.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.R
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.AddonInstall
import io.github.drnagel.rustreamtv.ffi.AddonItem

/**
 * Los addons, como en el escritorio: instalar desde la URL, y en cada uno un interruptor (OK sobre
 * la fila) y a la derecha los botones para ordenarlo y desinstalarlo. Uno apagado sigue en la lista,
 * en su lugar, pero no se le pide nada.
 */
@Composable
fun AddonsScreen() {
    val addons by CoreRepository.addons.collectAsStateWithLifecycle()
    var url by rememberSaveable { mutableStateOf("") }
    val status by CoreRepository.addonInstall.collectAsStateWithLifecycle()
    // Uninstalling takes two presses, so a stray OK doesn't remove an addon.
    var confirm by remember { mutableStateOf<String?>(null) }
    // One requester per addon, to move the focus to a neighbor before removing one.
    val requesters = remember { mutableMapOf<String, FocusRequester>() }
    val urlField = remember { FocusRequester() }
    val install = { if (url.isNotBlank()) CoreRepository.install(url) }
    DisposableEffect(Unit) {
        CoreRepository.clearAddonInstall()
        onDispose { CoreRepository.clearAddonInstall() }
    }
    LaunchedEffect(status) { if (status is AddonInstall.Installed) url = "" }

    Column(
        Modifier.fillMaxSize().padding(start = 48.dp, end = 48.dp, top = 32.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(stringResource(R.string.menu_addons), style = MaterialTheme.typography.headlineSmall)
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            TvTextField(
                value = url,
                onValueChange = {
                    url = it
                    CoreRepository.clearAddonInstall()
                },
                hint = stringResource(R.string.addon_url_hint),
                onSubmit = install,
                focusRequester = urlField,
                keyboardType = KeyboardType.Uri,
                imeAction = ImeAction.Done,
                modifier = Modifier.width(500.dp),
            )
            FocusPanel(onClick = install, corner = 18.dp) {
                Text(
                    stringResource(R.string.install),
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.padding(horizontal = 18.dp, vertical = 9.dp),
                )
            }
        }
        InstallStatus(status)
        Text(stringResource(R.string.addons_order), fontSize = 12.sp, color = Palette.Muted)
        LazyColumn(
            contentPadding = PaddingValues(bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.fillMaxWidth(),
        ) {
            itemsIndexed(addons, key = { _, addon -> addon.url }) { index, addon ->
                AddonRow(
                    addon,
                    confirming = confirm == addon.url,
                    modifier = Modifier.focusRequester(requesters.getOrPut(addon.url) { FocusRequester() }),
                    onAsk = { confirm = if (it) addon.url else null },
                    onUninstall = {
                        // Keep the focus in the list: on the next addon, or the previous one.
                        val neighbor = addons.getOrNull(index + 1) ?: addons.getOrNull(index - 1)
                        runCatching { (neighbor?.let { requesters[it.url] } ?: urlField).requestFocus() }
                        requesters.remove(addon.url)
                        confirm = null
                        CoreRepository.uninstall(addon)
                    },
                )
            }
        }
    }
}

/** Cómo va la instalación. */
@Composable
private fun InstallStatus(status: AddonInstall?) {
    val (text, color) = when (status) {
        null -> return
        is AddonInstall.Installing -> stringResource(R.string.installing) to Palette.Soft
        is AddonInstall.Installed -> stringResource(
            if (status.updated) R.string.addon_updated else R.string.addon_installed,
            status.name,
        ) to Palette.Good
        is AddonInstall.NeedsConfiguration ->
            stringResource(R.string.addon_needs_configuration, status.name, status.page) to Palette.Warn
        is AddonInstall.Failed -> stringResource(R.string.addon_failed, status.reason) to Palette.Bad
    }
    Text(text, color = color, fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
}

@Composable
private fun AddonRow(
    addon: AddonItem,
    confirming: Boolean,
    modifier: Modifier,
    onAsk: (Boolean) -> Unit,
    onUninstall: () -> Unit,
) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        FocusPanel(
            onClick = { if (addon.removable) CoreRepository.setAddonEnabled(addon, !addon.enabled) },
            modifier = modifier.weight(1f),
        ) {
            Row(
                Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(14.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                AddonInfo(addon, confirming, Modifier.weight(1f).alpha(if (addon.enabled) 1f else 0.5f))
                if (addon.removable) {
                    Switch(addon.enabled)
                } else {
                    Text(stringResource(R.string.protected_addon), fontSize = 12.sp, color = Palette.Muted)
                }
            }
        }
        if (addon.removable) {
            // Los que no se pueden usar quedan apagados pero enfocables: al llegar al final de la
            // lista el foco no se pierde.
            IconButton(Icons.CHEVRON_UP, active = addon.canUp) { CoreRepository.moveAddon(addon, down = false) }
            IconButton(Icons.CHEVRON_DOWN, active = addon.canDown) { CoreRepository.moveAddon(addon, down = true) }
            IconButton(
                Icons.TRASH,
                tint = if (confirming) Palette.Bad else Palette.Text,
                modifier = Modifier.onFocusChanged { if (!it.isFocused && confirming) onAsk(false) },
            ) { if (confirming) onUninstall() else onAsk(true) }
        } else {
            // El mismo ancho que las filas con botones.
            Box(Modifier.width(IconSize * 3 + 16.dp))
        }
    }
}

@Composable
private fun AddonInfo(addon: AddonItem, confirming: Boolean, modifier: Modifier) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(
            Modifier.size(36.dp).background(Palette.Selected, RoundedCornerShape(9.dp)),
            contentAlignment = Alignment.Center,
        ) { StrokeIcon(Icons.ADDONS, Palette.Accent, 18.dp) }
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    addon.name,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                Text("v${addon.version}", fontSize = 12.sp, color = Palette.Muted, maxLines = 1)
            }
            Text(
                if (confirming) stringResource(R.string.confirm_uninstall) else addon.description ?: addon.url,
                fontSize = 12.sp,
                color = if (confirming) Palette.Bad else Palette.Muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val kinds = addon.kinds.map { kindName(it) }
            if (kinds.isNotEmpty()) {
                Text(
                    kinds.joinToString(" · "),
                    fontSize = 11.sp,
                    color = Palette.Accent,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun kindName(kind: String): String = when (kind) {
    "movie" -> stringResource(R.string.movies)
    "series" -> stringResource(R.string.series)
    "channel" -> stringResource(R.string.channels)
    "tv" -> "TV"
    else -> kind
}

private val IconSize = 36.dp

@Composable
private fun IconButton(
    icon: String,
    modifier: Modifier = Modifier,
    active: Boolean = true,
    tint: Color = Palette.Text,
    onClick: () -> Unit,
) {
    FocusPanel(onClick = { if (active) onClick() }, corner = IconSize / 2, modifier = modifier.size(IconSize)) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            StrokeIcon(icon, tint, 16.dp, Modifier.alpha(if (active) 1f else 0.3f))
        }
    }
}
