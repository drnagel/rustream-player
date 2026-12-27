package io.github.drnagel.rustreamtv.ui

/**
 * Avisa cuando la carga del video no avanza. La primera vez espera [FIRST_SECONDS] y después cada
 * vez más: una pieza grande con pocos peers también tarda, y empezar de nuevo no la apura.
 */
internal class StallWatch {
    private var buffered = -1L
    private var seconds = 0
    private var patience = FIRST_SECONDS

    /** Se llama una vez por segundo. Devuelve si hay que abrir el video de nuevo. */
    fun next(loading: Boolean, bufferedMs: Long): Boolean {
        if (!loading || bufferedMs != buffered) {
            buffered = bufferedMs
            seconds = 0
            return false
        }
        if (++seconds < patience) return false
        seconds = 0
        patience = minOf(patience * 2, MAX_SECONDS)
        return true
    }

    private companion object {
        const val FIRST_SECONDS = 20
        const val MAX_SECONDS = 80
    }
}
