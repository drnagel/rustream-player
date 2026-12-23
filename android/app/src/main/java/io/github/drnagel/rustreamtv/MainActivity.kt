package io.github.drnagel.rustreamtv

import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import android.os.SystemClock
import android.view.KeyEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Surface
import androidx.tv.material3.Text
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.core.UpdateState
import io.github.drnagel.rustreamtv.core.Updates
import io.github.drnagel.rustreamtv.ffi.PlaybackStart
import io.github.drnagel.rustreamtv.ffi.TitleCard
import io.github.drnagel.rustreamtv.ui.AddonsScreen
import io.github.drnagel.rustreamtv.ui.DetailsScreen
import io.github.drnagel.rustreamtv.ui.DiscoverScreen
import io.github.drnagel.rustreamtv.ui.FocusMemory
import io.github.drnagel.rustreamtv.ui.FocusPanel
import io.github.drnagel.rustreamtv.ui.Icons
import io.github.drnagel.rustreamtv.ui.Palette
import io.github.drnagel.rustreamtv.ui.StrokeIcon
import io.github.drnagel.rustreamtv.ui.appColors
import io.github.drnagel.rustreamtv.ui.appTypography
import io.github.drnagel.rustreamtv.ui.HomeScreen
import io.github.drnagel.rustreamtv.ui.InterfaceLanguage
import io.github.drnagel.rustreamtv.ui.LibraryScreen
import io.github.drnagel.rustreamtv.ui.PlayerScreen
import io.github.drnagel.rustreamtv.ui.SearchScreen
import io.github.drnagel.rustreamtv.ui.SettingsScreen

/** The screens of the app. */
internal sealed interface Screen {
    data object Home : Screen
    data object Search : Screen
    data object Discover : Screen
    data object Library : Screen
    data object Addons : Screen
    data object Settings : Screen
    data class Details(val kind: String, val id: String) : Screen
    /** [tracked]: the core knows what plays (progress, subtitles, next episode). */
    data class Player(val start: PlaybackStart, val tracked: Boolean) : Screen
}

/** The stack the app starts with; a new one (debug intent) rebuilds the screens. */
private data class Launch(val generation: Int, val screens: List<Screen>)

/** Time in the background after which the torrent cache is emptied. */
private const val CLEAR_CACHE_AFTER_MS = 10 * 60 * 1000L

class MainActivity : ComponentActivity() {
    private var launch by mutableStateOf(Launch(0, listOf(Screen.Home)))

    // El idioma elegido en Ajustes se aplica antes de crear nada.
    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(newBase)
        InterfaceLanguage.override(newBase)?.let(::applyOverrideConfiguration)
    }

    // Android vuelve a poner el idioma del sistema por defecto en cada cambio de configuración.
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        InterfaceLanguage.applyDefault(this)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        InterfaceLanguage.applyDefault(this)
        if (InterfaceLanguage.reopening) launch = Launch(0, listOf(Screen.Settings))
        if (BuildConfig.DEBUG && savedInstanceState == null) {
            debugStart(intent)?.let { launch = Launch(0, it) }
        }
        setContent {
            MaterialTheme(colorScheme = appColors(), typography = appTypography()) {
                Surface(modifier = Modifier.fillMaxSize(), shape = RectangleShape) {
                    // Resplandor violeta arriba, como en el escritorio.
                    Box(Modifier.fillMaxSize().background(Palette.Glow)) {
                        key(launch.generation) { App(launch.screens) }
                    }
                }
            }
        }
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) CoreRepository.userActive()
        return super.dispatchKeyEvent(event)
    }

    private var stoppedAt = 0L

    override fun onStop() {
        super.onStop()
        stoppedAt = SystemClock.elapsedRealtime()
    }

    // Android gives no reliable "on exit", so the torrent cache is also emptied when the app
    // comes back after a while in the background (PLAN.md, Torrent cache).
    override fun onStart() {
        super.onStart()
        val away = SystemClock.elapsedRealtime() - stoppedAt
        if (stoppedAt > 0 && away > CLEAR_CACHE_AFTER_MS && CoreRepository.player.value == null) {
            CoreRepository.clearTorrentCache()
        }
        Updates.onForeground(this)
    }

    // singleTask: a second "am start" arrives here instead of opening another instance.
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (BuildConfig.DEBUG) {
            debugStart(intent)?.let { launch = Launch(launch.generation + 1, it) }
        }
    }

    /**
     * Debug builds only: open a screen straight from the intent, to test without an addon.
     *   adb shell am start -n io.github.drnagel.rustreamtv/.MainActivity --es video <url>
     *   adb shell am start -n io.github.drnagel.rustreamtv/.MainActivity --es page movie/tt0063350
     * Both together open the page and play the video as a stream of that title, so the core
     * saves the progress (Continue watching, resume). For an episode add --es episode <video id>.
     */
    private fun debugStart(intent: Intent): List<Screen>? {
        val screens = mutableListOf<Screen>(Screen.Home)
        val page = intent.getStringExtra("page")?.split("/", limit = 2)
            ?.takeIf { it.size == 2 && it.all(String::isNotBlank) }
        if (page != null) {
            val (kind, id) = page
            CoreRepository.open(kind, id)
            screens += Screen.Details(kind, id)
        }
        val video = intent.getStringExtra("video")?.takeIf { it.isNotBlank() }
        if (video != null) {
            val tracked = page?.let { (kind, id) ->
                CoreRepository.playUrlFor(kind, id, intent.getStringExtra("episode"), video)
            }
            screens += Screen.Player(tracked ?: PlaybackStart(video, video, null), tracked = tracked != null)
        }
        return screens.takeIf { it.size > 1 }
    }
}

/** A screen on the stack, with an id so its saved state (scroll, text) belongs to it alone. */
private data class Entry(val id: Int, val screen: Screen)

@Composable
private fun App(start: List<Screen>) {
    // Simple back stack. The menu's sections replace it; Back from a section goes Home.
    var nextId by remember { mutableIntStateOf(start.size) }
    var stack by remember { mutableStateOf(start.mapIndexed { i, s -> Entry(i, s) }) }
    val saved = rememberSaveableStateHolder()
    fun replace(screens: List<Entry>) {
        (stack - screens.toSet()).forEach { saved.removeState(it.id) }
        stack = screens
    }
    fun entry(screen: Screen) = Entry(nextId++, screen)
    val push = { screen: Screen -> replace(stack + entry(screen)) }
    val open = { card: TitleCard ->
        CoreRepository.open(card)
        push(Screen.Details(card.kind, card.id))
    }
    val top = stack.last()
    BackHandler(enabled = stack.size > 1 || top.screen != Screen.Home) {
        replace(if (stack.size > 1) stack.dropLast(1) else listOf(entry(Screen.Home)))
    }

    saved.SaveableStateProvider(top.id) {
        when (val screen = top.screen) {
            is Screen.Details -> DetailsScreen(
                kind = screen.kind,
                id = screen.id,
                onPlay = { start -> push(Screen.Player(start, tracked = true)) },
            )
            is Screen.Player -> PlayerScreen(
                start = screen.start,
                tracked = screen.tracked,
                onClose = { replace(stack.dropLast(1)) },
            )
            else -> Row(Modifier.fillMaxSize()) {
                SideMenu(current = screen, onSelect = { replace(listOf(entry(it))) })
                // Up or Down past the screen's edge stays on the screen (it used to jump to the menu).
                Box(Modifier.weight(1f).verticalFocusWall()) {
                    when (screen) {
                        Screen.Search -> SearchScreen(onOpen = open)
                        Screen.Discover -> DiscoverScreen(onOpen = open)
                        Screen.Library -> LibraryScreen(onOpen = open)
                        Screen.Addons -> AddonsScreen()
                        Screen.Settings -> SettingsScreen()
                        else -> HomeScreen(
                            onOpen = open,
                            onSeeAll = { row ->
                                CoreRepository.seeAll(row)
                                FocusMemory.focusFirst("discover")
                                push(Screen.Discover)
                            },
                        )
                    }
                }
            }
        }
    }
}

/** The sections, on the left of every top-level screen. */
@OptIn(ExperimentalComposeUiApi::class)
@Suppress("DEPRECATION") // `enter`/`exit`, replaced by `onEnter`/`onExit` in newer Compose
@Composable
private fun SideMenu(current: Screen, onSelect: (Screen) -> Unit) {
    val sections = listOf(
        Triple(Screen.Home, R.string.menu_home, Icons.HOME),
        Triple(Screen.Search, R.string.menu_search, Icons.SEARCH),
        Triple(Screen.Discover, R.string.discover, Icons.DISCOVER),
        Triple(Screen.Library, R.string.menu_library, Icons.LIBRARY),
        Triple(Screen.Addons, R.string.menu_addons, Icons.ADDONS),
        Triple(Screen.Settings, R.string.menu_settings, Icons.SETTINGS),
    )
    // Entering the menu lands on the open section, not on the nearest one, and Up/Down at its
    // ends don't leave it.
    val active = remember { FocusRequester() }
    val update by Updates.state.collectAsStateWithLifecycle()
    Column(
        Modifier
            .width(210.dp)
            .fillMaxHeight()
            .background(Palette.PanelFill)
            .padding(start = 14.dp, end = 14.dp, top = 28.dp)
            .focusProperties { enter = { active } }
            .verticalFocusWall(),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Column(Modifier.padding(start = 10.dp, bottom = 20.dp)) {
            Text(
                "Rustream",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.ExtraBold,
            )
            Text(
                "TV",
                color = Palette.Accent,
                fontSize = 11.sp,
                fontWeight = FontWeight.Bold,
                letterSpacing = 3.sp,
            )
        }
        sections.forEach { (screen, label, icon) ->
            val selected = screen == current
            FocusPanel(
                onClick = { if (!selected) onSelect(screen) },
                selected = selected,
                modifier = Modifier
                    .fillMaxWidth()
                    .then(if (selected) Modifier.focusRequester(active) else Modifier),
            ) {
                Row(
                    Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    StrokeIcon(icon, if (selected) Palette.Accent else Palette.Soft, 18.dp)
                    Text(
                        stringResource(label),
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                        fontSize = 14.sp,
                        modifier = Modifier.weight(1f),
                    )
                    // Hay una versión nueva: un punto en Ajustes, donde está el botón para instalarla.
                    if (screen == Screen.Settings && update is UpdateState.Available) {
                        Box(Modifier.size(8.dp).background(Palette.Accent, CircleShape))
                    }
                }
            }
        }
        (update as? UpdateState.Available)?.let {
            Text(
                stringResource(R.string.update_menu, it.release.version),
                color = Palette.Accent,
                fontSize = 12.sp,
                modifier = Modifier.padding(start = 12.dp, top = 6.dp),
            )
        }
    }
}

/** Focus can't leave this group going up or down; left and right work as usual. */
@OptIn(ExperimentalComposeUiApi::class)
@Suppress("DEPRECATION")
private fun Modifier.verticalFocusWall(): Modifier = this
    .focusProperties {
        exit = { direction ->
            if (direction == FocusDirection.Up || direction == FocusDirection.Down) {
                FocusRequester.Cancel
            } else {
                FocusRequester.Default
            }
        }
    }
    .focusGroup()
