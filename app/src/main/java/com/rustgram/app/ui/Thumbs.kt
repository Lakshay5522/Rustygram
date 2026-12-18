package com.rustgram.app.ui

import android.util.Base64
import android.util.LruCache
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import android.graphics.BitmapFactory

/**
 * Decodes TDLib's base64 minithumbnails. These are a few hundred bytes each and
 * arrive with the message object, so a scrolling list shows real pixels instead
 * of grey rectangles without a single network request.
 *
 * Decoding happens off the main thread (see ChatScreen) and results are cached
 * by content string in a small bounded cache.
 */
object Thumbs {

    private val cache = object : LruCache<String, ImageBitmap>(96) {
        override fun sizeOf(key: String, value: ImageBitmap): Int = 1
    }

    fun decode(base64: String): ImageBitmap? {
        cache.get(base64)?.let { return it }
        return try {
            val bytes = Base64.decode(base64, Base64.DEFAULT)
            val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: return null
            val image = bitmap.asImageBitmap()
            cache.put(base64, image)
            image
        } catch (t: Throwable) {
            // A malformed thumbnail must never take the list down.
            null
        }
    }
}
