package io.github.drnagel.rustreamtv

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.tv.material3.ListItem
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Surface
import androidx.tv.material3.Text
import androidx.tv.material3.darkColorScheme
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ffi.TitleCard
import io.github.drnagel.rustreamtv.ui.AddonsScreen
import io.github.drnagel.rustreamtv.ui.DetailsScreen
import io.github.drnagel.rustreamtv.ui.HomeScreen
import io.github.drnagel.rustreamtv.ui.LibraryScreen
import io.github.drnagel.rustreamtv.ui.PlayerScreen
import io.github.drnagel.rustreamtv.ui.SearchScreen

/** The screens of the proof of concept. */
internal sealed interface Screen {
    data object Home : Screen
    data object Search : Screen
    data object Library : Screen
    data object Addons : Screen
    data class Details(val kind: String, val id: String) : Screen
    data class Player(val url: String) : Screen
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val start = if (BuildConfig.DEBUG && savedInstanceState == null) debugStart() else null
        setContent {
            MaterialTheme(colorScheme = darkColorScheme()) {
                Surface(modifier = Modifier.fillMaxSize(), shape = RectangleShape) {
                    App(start ?: listOf(Screen.Home))
                }
            }
        }
    }

    /**
     * Debug builds only: open a screen straight from the intent, to test without an addon.
     *   adb shell am start -n io.github.drnagel.rustreamtv/.MainActivity --es video <url>
     *   adb shell am start -n io.github.drnagel.rustreamtv/.MainActivity --es page movie/tt0063350
     */
    private fun debugStart(): List<Screen>? {
        intent.getStringExtra("video")?.takeIf { it.isNotBlank() }?.let { url ->
            return listOf(Screen.Home, Screen.Player(url))
        }
        val page = intent.getStringExtra("page")?.split("/", limit = 2)
        if (page != null && page.size == 2 && page.all { it.isNotBlank() }) {
            val (kind, id) = page
            CoreRepository.open(kind, id)
            return listOf(Screen.Home, Screen.Details(kind, id))
        }
        return null
    }
}

@Composable
private fun App(start: List<Screen>) {
    // Simple back stack. The menu's sections replace it; Back from a section goes Home.
    var stack by remember { mutableStateOf(start) }
    val push = { screen: Screen -> stack = stack + screen }
    val open = { card: TitleCard ->
        CoreRepository.open(card)
        push(Screen.Details(card.kind, card.id))
    }
    BackHandler(enabled = stack.size > 1 || stack.last() != Screen.Home) {
        stack = if (stack.size > 1) stack.dropLast(1) else listOf(Screen.Home)
    }

    when (val screen = stack.last()) {
        is Screen.Details -> DetailsScreen(
            kind = screen.kind,
            id = screen.id,
            onPlay = { url -> push(Screen.Player(url)) },
        )
        is Screen.Player -> PlayerScreen(url = screen.url)
        else -> Row(Modifier.fillMaxSize()) {
            SideMenu(current = screen, onSelect = { stack = listOf(it) })
            Box(Modifier.weight(1f)) {
                when (screen) {
                    Screen.Search -> SearchScreen(onOpen = open)
                    Screen.Library -> LibraryScreen(onOpen = open)
                    Screen.Addons -> AddonsScreen()
                    else -> HomeScreen(onOpen = open)
                }
            }
        }
    }
}

/** The sections, on the left of every top-level screen. */
@Composable
private fun SideMenu(current: Screen, onSelect: (Screen) -> Unit) {
    val sections = listOf(
        Screen.Home to R.string.menu_home,
        Screen.Search to R.string.menu_search,
        Screen.Library to R.string.menu_library,
        Screen.Addons to R.string.menu_addons,
    )
    Column(
        Modifier
            .width(200.dp)
            .fillMaxHeight()
            .padding(start = 24.dp, top = 32.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            stringResource(R.string.app_name),
            style = MaterialTheme.typography.titleLarge,
            modifier = Modifier.padding(start = 12.dp, bottom = 16.dp),
        )
        sections.forEach { (screen, label) ->
            ListItem(
                selected = screen == current,
                onClick = { if (screen != current) onSelect(screen) },
                headlineContent = { Text(stringResource(label)) },
            )
        }
    }
}
