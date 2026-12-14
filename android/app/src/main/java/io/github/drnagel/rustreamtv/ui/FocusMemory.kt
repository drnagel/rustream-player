package io.github.drnagel.rustreamtv.ui

/**
 * Where the focus was before leaving a screen, so Back returns to the same place.
 * Lives as long as the process, like the core.
 */
internal object FocusMemory {
    /** Home: key of the row and id of the card the user last moved to. */
    var homeRow: String? = null
    var homeCard: String? = null

    /** Details: the stream played last, per title ("kind/id" -> stream index). */
    val playedStreams = mutableMapOf<String, UInt>()
}
