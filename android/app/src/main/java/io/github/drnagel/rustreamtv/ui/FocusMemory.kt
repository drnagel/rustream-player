package io.github.drnagel.rustreamtv.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.focus.FocusRequester
import io.github.drnagel.rustreamtv.ffi.TitleCard

/**
 * Where the focus was before leaving a screen, so Back returns to the same place.
 * Lives as long as the process, like the core.
 */
internal object FocusMemory {
    /** Home: key of the row and id of the card the user last moved to. */
    var homeRow: String? = null
    var homeCard: String? = null

    /** Details: the stream played last, per title ("kind/id/video" -> its key in the list). */
    val playedStreams = mutableMapOf<String, String>()

    /** Search, Library, Discover: the card focused last on each, as [cardKey]. */
    val cards = mutableMapOf<String, String>()

    /** Screens that opened a title and should focus their card again when shown. */
    val returning = mutableSetOf<String>()

    /** Opening a screen fresh (e.g. "See all"): focus its first card once it loads. */
    fun focusFirst(screen: String) {
        cards.remove(screen)
        returning += screen
    }
}

internal fun cardKey(card: TitleCard) = "${card.kind}/${card.id}"

/** Focus memory of one screen of posters (Search, Library, Discover). */
internal class CardFocus(private val screen: String) {
    val requester = FocusRequester()

    /** The card that should get the focus, if it's on the screen. */
    val key: String? get() = FocusMemory.cards[screen]

    fun moved(card: TitleCard) {
        FocusMemory.cards[screen] = cardKey(card)
    }

    /** Call before opening a title from this screen. */
    fun leaving() {
        FocusMemory.returning += screen
    }

    fun forget() {
        FocusMemory.cards.remove(screen)
    }

    /** Back from a title (or a new search): focus the card again once [ready]. */
    @Composable
    fun Restore(ready: Boolean, key: Any? = null) {
        LaunchedEffect(ready, key) {
            if (ready && FocusMemory.returning.remove(screen)) {
                withFrameNanos { }
                runCatching { requester.requestFocus() }
            }
        }
    }
}

@Composable
internal fun rememberCardFocus(screen: String) = remember(screen) { CardFocus(screen) }
