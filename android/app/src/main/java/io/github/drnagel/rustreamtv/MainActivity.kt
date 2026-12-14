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
private sealed interface Screen {
    data object Home : Screen
    data class Details(val kind: String, val id: String) : Screen
    data class Player(val url: String) : Screen
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme(colorScheme = darkColorScheme()) {
                Surface(modifier = Modifier.fillMaxSize(), shape = RectangleShape) {
                    App()
                }
            }
        }
    }
}

@Composable
private fun App() {
    // Simple back stack: Home -> Details -> Player.
    var stack by remember { mutableStateOf(listOf<Screen>(Screen.Home)) }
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
