package io.github.drnagel.rustreamtv.ui

import android.graphics.Paint
import java.util.Locale

/**
 * Banderas de los idiomas del audio. Los addons mandan el país en emoji (🇬🇧); aquí se arma
 * el emoji a partir del código ("GB") y solo se usa si la tipografía del equipo lo dibuja.
 * Si no, se muestra el código. No hay imágenes: no gasta memoria.
 */
private val paint = Paint()
private val drawable = HashMap<String, Boolean>()

internal fun flagEmoji(region: String): String =
    String(intArrayOf(0x1F1E6 + (region[0] - 'A'), 0x1F1E6 + (region[1] - 'A')), 0, 2)

/** La bandera si se puede dibujar, o el código del país. */
internal fun flagText(region: String): String {
    if (region.length != 2) return region
    val emoji = flagEmoji(region)
    val ok = drawable.getOrPut(region) { paint.hasGlyph(emoji) }
    return if (ok) emoji else region
}

/** La etiqueta de idioma (BCP 47) que corresponde a un país, como en el escritorio. */
private fun languageTag(region: String): String? = when (region) {
    "GB", "US", "AU", "CA" -> "en"
    "ES" -> "es"
    "MX", "AR", "CO", "CL", "PE" -> "es-419"
    "FR" -> "fr"
    "DE", "AT" -> "de"
    "IT" -> "it"
    "PT" -> "pt"
    "BR" -> "pt-BR"
    "RU" -> "ru"
    "UA" -> "uk"
    "PL" -> "pl"
    "NL" -> "nl"
    "JP" -> "ja"
    "KR" -> "ko"
    "CN", "TW", "HK" -> "zh"
    "IN" -> "hi"
    "TR" -> "tr"
    "SE" -> "sv"
    "NO" -> "nb"
    "DK" -> "da"
    "FI" -> "fi"
    "GR" -> "el"
    "HU" -> "hu"
    "CZ" -> "cs"
    "RO" -> "ro"
    "IL" -> "he"
    "SA", "AE", "EG" -> "ar"
    "TH" -> "th"
    "VN" -> "vi"
    "ID" -> "id"
    else -> null
}

/** El nombre del idioma de ese país en el idioma de la TV, o null si no se conoce. */
internal fun flagLanguage(region: String): String? {
    val tag = languageTag(region) ?: return null
    val locale = Locale.getDefault()
    val language = Locale.forLanguageTag(tag)
    val name = if (tag.contains('-')) language.getDisplayName(locale) else language.getDisplayLanguage(locale)
    return name.takeIf { it.isNotBlank() }?.replaceFirstChar { it.titlecase(locale) }
}
