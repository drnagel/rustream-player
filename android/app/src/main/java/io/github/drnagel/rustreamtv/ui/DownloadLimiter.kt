package io.github.drnagel.rustreamtv.ui

/**
 * Cuánto dejar bajar de un torrent mientras se reproduce. Bajar a toda velocidad (15-25 MB/s)
 * ocupa el procesador, la memoria y el disco de un equipo chico: el video se traba y hasta puede
 * fallar un decodificador. Al cargar (o si el colchón se achica) se deja bajar bastante, para
 * arrancar rápido; con el video corriendo alcanza con varias veces lo que consume.
 */
internal class DownloadLimiter {
    private var steady = false

    /** El límite en bytes por segundo. Se llama una vez por segundo. */
    fun next(loading: Boolean, bufferedMs: Long, fileBytes: Long, durationMs: Long): Long {
        val known = fileBytes > 0 && durationMs > 0
        // Dos umbrales distintos, para no cambiar el límite a cada rato.
        steady = known && !loading && bufferedMs >= if (steady) LOW_BUFFER_MS else SAFE_BUFFER_MS
        val needed = if (known) fileBytes * 1000 / durationMs * BITRATE_TIMES else 0
        return maxOf(needed, if (steady) STEADY_LIMIT else LOADING_LIMIT)
    }

    private companion object {
        const val LOW_BUFFER_MS = 15_000L
        const val SAFE_BUFFER_MS = 25_000L
        const val BITRATE_TIMES = 3
        const val LOADING_LIMIT = 6L * 1024 * 1024
        const val STEADY_LIMIT = 2L * 1024 * 1024
    }
}
