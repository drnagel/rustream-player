package io.github.drnagel.rustreamtv.ui

import java.util.Locale

/**
 * Languages offered for audio and subtitles: the ISO 639-2 code the core and the subtitle
 * addons use (the bibliographic one, as OpenSubtitles does: "fre", "ger"), and the BCP 47 tag
 * that gives its name in the TV's language. The desktop has its own list; sharing one through
 * rustream-common is left for later (see PLAN.md).
 */
internal val LANGUAGES = listOf(
    "eng" to "en", "spa" to "es", "por" to "pt", "fre" to "fr", "ger" to "de", "ita" to "it",
    "jpn" to "ja", "kor" to "ko", "chi" to "zh", "rus" to "ru",
)

/** Other codes the addons use, with the tag for their name. */
private val OTHER_CODES = mapOf(
    "pob" to "pt-BR", "fra" to "fr", "deu" to "de", "zho" to "zh", "ara" to "ar", "dut" to "nl",
    "nld" to "nl", "pol" to "pl", "tur" to "tr", "swe" to "sv", "heb" to "he", "gre" to "el",
    "ell" to "el", "rum" to "ro", "ron" to "ro", "cze" to "cs", "ces" to "cs", "hun" to "hu",
)

private fun tagOf(code: String): String? = LANGUAGES.firstOrNull { it.first == code }?.second ?: OTHER_CODES[code]

/** Whether two codes ("fre" and "fra", "por" and "pob") are the same language. */
internal fun sameLanguage(a: String, b: String): Boolean =
    a == b || (tagOf(a) ?: a).substringBefore('-') == (tagOf(b) ?: b).substringBefore('-')

/** The language's name in the TV's language, or the code if it isn't known. */
internal fun languageName(code: String): String {
    // Media3 gives BCP 47 tags ("es"); the addons give ISO 639-2 codes ("spa").
    val tag = tagOf(code) ?: code
    val locale = Locale.getDefault()
    val language = Locale.forLanguageTag(tag)
    val name = if (tag.contains('-')) language.getDisplayName(locale) else language.getDisplayLanguage(locale)
    if (name.isBlank() || name == tag) return code
    return name.replaceFirstChar { it.titlecase(locale) }
}
