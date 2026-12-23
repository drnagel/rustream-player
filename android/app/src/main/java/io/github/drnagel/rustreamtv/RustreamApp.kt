package io.github.drnagel.rustreamtv

import android.app.Application
import io.github.drnagel.rustreamtv.core.CoreRepository
import io.github.drnagel.rustreamtv.ui.SubtitleStyle

/** Starts the core once per process (the process outlives the Activity). */
class RustreamApp : Application() {
    override fun onCreate() {
        super.onCreate()
        SubtitleStyle.load(this)
        CoreRepository.start(this)
    }
}
