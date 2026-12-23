package io.github.drnagel.rustreamtv.ui

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.content.res.Resources
import io.github.drnagel.rustreamtv.core.CoreRepository
import java.util.Locale

/**
 * El idioma de la interfaz: el del sistema o uno elegido en Ajustes (los del escritorio). Muchas
 * cajas vienen con Android en inglés y sin una forma cómoda de cambiarlo.
 */
internal enum class InterfaceLanguage(val code: String?) {
    AUTOMATIC(null),
    ENGLISH("en"),
    SPANISH("es"),
    ;

    /** El idioma del sistema, que `Locale.getDefault` deja de decir cuando se elige otro. */
    private fun locale(): Locale {
        val system = Resources.getSystem().configuration.locales
        if (code == null) return system[0]
        // Si el sistema ya está en ese idioma, se usa su región (es-AR), por el formato de los números.
        return (0 until system.size()).map { system[it] }.firstOrNull { it.language == code } ?: Locale(code)
    }

    companion object {
        private const val PREF = "interface_language"

        /** Ajustes se vuelve a abrir solo después de cambiar el idioma, con el foco en ese renglón. */
        var reopening = false

        fun current(context: Context): InterfaceLanguage {
            val saved = CoreRepository.prefs(context).getString(PREF, null)
            return entries.firstOrNull { it.name == saved } ?: AUTOMATIC
        }

        fun set(activity: Activity, language: InterfaceLanguage) {
            CoreRepository.prefs(activity).edit().putString(PREF, language.name).apply()
            reopening = true
            activity.recreate()
        }

        /** Lo que hay que cambiarle a la configuración de la pantalla, o null si nada. */
        fun override(context: Context): Configuration? {
            val language = current(context)
            if (language.code == null) return null
            return Configuration().apply {
                fontScale = 0f // que quede el tamaño de letra del sistema
                setLocale(language.locale())
            }
        }

        /** Para lo que no sale de los recursos: nombres de idiomas y números. */
        fun applyDefault(context: Context) = Locale.setDefault(current(context).locale())
    }
}
