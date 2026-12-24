package com.margelo.nitro.app.t3markdown

import android.graphics.Typeface
import android.graphics.fonts.Font
import android.graphics.fonts.FontFamily
import android.os.Build
import androidx.annotation.RequiresApi
import com.margelo.nitro.renderer.AndroidHost
import java.io.File
import java.util.concurrent.ConcurrentHashMap

private val families = ConcurrentHashMap<List<String>, Typeface>()

/**
 * Fonts imported in JS, by asset name from the regular weight up, as one typeface: bold and medium
 * text then take their own file instead of a thickened regular one. Null stands for the system font.
 */
internal fun loadFontFamily(names: List<String>): Typeface? {
  val assets = names.filter { it.isNotEmpty() }
  if (assets.isEmpty()) return null
  families[assets]?.let { return it }
  val made = runCatching {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) makeFamily(assets) else loadRegular(assets[0])
  }.getOrNull() ?: return null
  families[assets] = made
  return made
}

@RequiresApi(Build.VERSION_CODES.Q)
private fun makeFamily(assets: List<String>): Typeface? {
  val fonts = assets.mapNotNull(::loadFont)
  if (fonts.isEmpty()) return null
  val family = FontFamily.Builder(fonts[0])
  for (font in fonts.drop(1)) family.addFont(font)
  return Typeface.CustomFallbackBuilder(family.build()).setSystemFallback("sans-serif").build()
}

@RequiresApi(Build.VERSION_CODES.Q)
private fun loadFont(name: String): Font? {
  val id = fontResource(name)
  if (id != 0) return Font.Builder(AndroidHost.context.resources, id).build()
  return devServerFile(name)?.let { Font.Builder(it).build() }
}

private fun loadRegular(name: String): Typeface? {
  val id = fontResource(name)
  if (id != 0) return AndroidHost.context.resources.getFont(id)
  return devServerFile(name)?.let { Typeface.createFromFile(it) }
}

private fun fontResource(name: String): Int {
  val context = AndroidHost.context
  return context.resources.getIdentifier(name, "font", context.packageName)
}

/** Where nitro-ui-renderer's AssetFonts, which is internal to it, writes a dev server's font. */
private fun devServerFile(name: String): File? =
  File(File(AndroidHost.context.cacheDir, "fonts"), name).takeIf { it.exists() }
