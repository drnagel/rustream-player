package io.github.drnagel.rustreamtv

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.RectangleShape
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Surface
import androidx.tv.material3.darkColorScheme
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ui.DetailsScreen
import io.github.drnagel.rustreamtv.ui.HomeScreen
import io.github.drnagel.rustreamtv.ui.PlayerScreen

/** The screens of the proof of concept. */
internal sealed interface Screen {
    data object Home : Screen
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
    // Simple back stack: Home -> Details -> Player.
    var stack by remember { mutableStateOf(start) }
    val push = { screen: Screen -> stack = stack + screen }
    BackHandler(enabled = stack.size > 1) { stack = stack.dropLast(1) }

    when (val screen = stack.last()) {
        Screen.Home -> HomeScreen(onOpen = { card ->
            CoreRepository.open(card)
            push(Screen.Details(card.kind, card.id))
        })
        is Screen.Details -> DetailsScreen(
            kind = screen.kind,
            id = screen.id,
            onPlay = { url -> push(Screen.Player(url)) },
        )
        is Screen.Player -> PlayerScreen(url = screen.url)
    }
}
