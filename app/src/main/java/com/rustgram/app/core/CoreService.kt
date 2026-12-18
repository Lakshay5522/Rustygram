package com.rustgram.app.core

import android.app.Application
import android.os.Build
import com.rustgram.app.BuildConfig
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * Owns the native core and the polling loop that drains its event queue.
 *
 * Threading contract:
 * * [start] and [send] may be called from any thread — they only enqueue.
 * * [events] is emitted from a single IO coroutine, in the order TDLib produced
 *   the updates, so the UI never has to reorder anything.
 *
 * The polling call blocks for up to [POLL_TIMEOUT_MS] inside native code. While
 * it blocks, the core thread is parked in TDLib's own receive, so an idle app
 * uses no CPU; this coroutine is the only thing waiting.
 */
class CoreService(private val app: Application) {

    companion object {
        private const val POLL_TIMEOUT_MS = 250
        private const val REPLAY = 32
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /**
     * Replay keeps startup events (coreReady, the first authState) from being
     * lost if the ViewModel subscribes a few milliseconds after the core starts.
     */
    private val _events = MutableSharedFlow<JSONObject>(
        replay = REPLAY,
        extraBufferCapacity = 128,
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )
    val events: SharedFlow<JSONObject> = _events.asSharedFlow()

    private val _fatal = MutableStateFlow<String?>(null)
    val fatal: StateFlow<String?> = _fatal.asStateFlow()

    @Volatile
    private var handle: Long = 0L

    private var pollJob: Job? = null

    fun start() {
        if (handle != 0L) return

        CoreBridge.loadError?.let {
            _fatal.value = it
            return
        }

        val tdlibDir = File(app.filesDir, "tdlib").apply { mkdirs() }
        val filesDir = File(app.filesDir, "td_files").apply { mkdirs() }

        val config = JSONObject().apply {
            put("apiId", BuildConfig.TG_API_ID)
            put("apiHash", BuildConfig.TG_API_HASH)
            put("androidVersion", "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})")
            put(
                "tdjsonPath",
                File(app.applicationInfo.nativeLibraryDir, "libtdjson.so").absolutePath
            )
        }

        val h = try {
            CoreBridge.nativeInit(tdlibDir.absolutePath, filesDir.absolutePath, config.toString())
        } catch (t: Throwable) {
            _fatal.value = "nativeInit failed: ${t.message}"
            0L
        }

        if (h <= 0L) {
            val reason = CoreBridge.nativeLastError().ifBlank { "unknown error" }
            _fatal.value = "Core failed to start: $reason"
            return
        }

        handle = h
        pollJob = scope.launch { pollLoop() }
        // The chat list is requested by the core itself once TDLib reports the
        // authorisation state as ready; asking before that is an error.
    }

    private suspend fun pollLoop() {
        while (currentCoroutineContext().isActive && handle != 0L) {
            val batch = try {
                CoreBridge.nativePoll(handle, POLL_TIMEOUT_MS)
            } catch (t: Throwable) {
                _fatal.value = "nativePoll failed: ${t.message}"
                null
            }
            if (batch.isNullOrEmpty()) continue
            val array = JSONArray(batch)
            for (i in 0 until array.length()) {
                _events.emit(array.getJSONObject(i))
            }
        }
    }

    fun send(command: JSONObject): Boolean {
        val h = handle
        if (h == 0L) return false
        return try {
            CoreBridge.nativeSend(h, command.toString())
        } catch (t: Throwable) {
            _fatal.value = "nativeSend failed: ${t.message}"
            false
        }
    }

    /** Sends a raw TDLib request, e.g. an authentication step. */
    fun sendRequest(request: JSONObject) {
        send(JSONObject().put("cmd", "send").put("request", request))
    }

    fun loadChats(limit: Int = 100) {
        send(JSONObject().put("cmd", "loadChats").put("limit", limit))
    }

    fun openChat(chatId: Long, limit: Int = 80) {
        send(JSONObject().put("cmd", "openChat").put("chatId", chatId).put("limit", limit))
    }

    fun closeChat() {
        send(JSONObject().put("cmd", "closeChat"))
    }

    fun loadOlder(chatId: Long, before: Long, limit: Int = 80) {
        send(
            JSONObject()
                .put("cmd", "loadOlder")
                .put("chatId", chatId)
                .put("before", before)
                .put("limit", limit)
        )
    }

    fun loadNewer(chatId: Long, after: Long, limit: Int = 80) {
        send(
            JSONObject()
                .put("cmd", "loadNewer")
                .put("chatId", chatId)
                .put("after", after)
                .put("limit", limit)
        )
    }

    fun search(chatId: Long, query: String, limit: Int = 50) {
        send(
            JSONObject()
                .put("cmd", "search")
                .put("chatId", chatId)
                .put("query", query)
                .put("limit", limit)
        )
    }

    fun shutdown() {
        pollJob?.cancel()
        val h = handle
        handle = 0L
        if (h != 0L) {
            try {
                CoreBridge.nativeRelease(h)
            } catch (_: Throwable) {
                // Nothing useful to do while tearing down.
            }
        }
    }

    fun version(): String = try {
        CoreBridge.nativeVersion()
    } catch (t: Throwable) {
        "unavailable (${t.message})"
    }
}
