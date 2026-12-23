package io.github.drnagel.rustreamtv

import android.app.Application
import io.github.drnagel.rustreamtv.core.CoreRepository

/** Starts the core once per process (the process outlives the Activity). */
class RustreamApp : Application() {
    override fun onCreate() {
        super.onCreate()
        CoreRepository.start(this)
    }
}
