package com.rustgram.app.core

/**
 * The only place Kotlin touches native code.
 *
 * Load order matters: `libtdjson.so` is loaded first so that when the Rust core
 * calls `dlopen("libtdjson.so")` the linker returns the already-loaded library
 * instead of looking for a file. That is why no absolute path is required.
 *
 * A failure to load is recorded rather than thrown, so the app can show the
 * reason instead of dying at class-load time.
 */
object CoreBridge {

    var loadError: String? = null
        private set

    init {
        try {
            System.loadLibrary("tdjson")
        } catch (t: Throwable) {
            loadError = "libtdjson.so: ${t.message}"
        }
        try {
            System.loadLibrary("rustgram_core")
        } catch (t: Throwable) {
            loadError = listOfNotNull(loadError, "librustgram_core.so: ${t.message}")
                .joinToString("; ")
        }
    }

    /** Returns a core handle, or 0 on failure (see [nativeLastError]). */
    external fun nativeInit(configDir: String, filesDir: String, configJson: String): Long

    /** Queues one command; true when it was accepted. */
    external fun nativeSend(handle: Long, commandJson: String): Boolean

    /** Blocks up to [timeoutMs]; returns a JSON array of events, or null. */
    external fun nativePoll(handle: Long, timeoutMs: Int): String?

    external fun nativeRelease(handle: Long)

    external fun nativeLastError(): String

    external fun nativeVersion(): String
}
