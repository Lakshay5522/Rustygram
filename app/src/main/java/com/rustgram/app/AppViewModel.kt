package com.rustgram.app

import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import com.rustgram.app.core.AuthUi
import com.rustgram.app.core.ChatUiState
import com.rustgram.app.core.CoreService
import com.rustgram.app.core.UiChat
import com.rustgram.app.core.UiMessage
import com.rustgram.app.core.toUiChat
import com.rustgram.app.core.toUiMessage
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

/**
 * Turns core events into UI state. Nothing here talks to TDLib directly: every
 * action is a command, every result is an event.
 *
 * Window policy: at most [MAX_WINDOW] messages are held. When a page is added
 * past the cap, the opposite end is dropped and a flag records it, so scrolling
 * back into the dropped region triggers a refetch instead of showing a hole.
 */
class AppViewModel(private val core: CoreService) : ViewModel() {

    companion object {
        const val MAX_WINDOW = 600
        private const val PAGE = 80

        fun factory(core: CoreService): ViewModelProvider.Factory = viewModelFactory {
            initializer { AppViewModel(core) }
        }
    }

    private val _auth = MutableStateFlow<AuthUi>(AuthUi.Loading)
    val auth: StateFlow<AuthUi> = _auth.asStateFlow()

    private val _chats = MutableStateFlow<List<UiChat>>(emptyList())
    val chats: StateFlow<List<UiChat>> = _chats.asStateFlow()

    private val _chat = MutableStateFlow<ChatUiState?>(null)
    val chat: StateFlow<ChatUiState?> = _chat.asStateFlow()

    private val _connection = MutableStateFlow("connectionStateConnecting")
    val connection: StateFlow<String> = _connection.asStateFlow()

    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error.asStateFlow()

    private val chatMap = HashMap<Long, UiChat>()

    init {
        viewModelScope.launch { core.events.collect(::onEvent) }
        viewModelScope.launch {
            core.fatal.collect { message -> if (message != null) _error.value = message }
        }
    }

    // -- actions ------------------------------------------------------------

    fun submitPhone(raw: String) {
        val phone = raw.filter { it.isDigit() || it == '+' }
        if (phone.length < 5) {
            _error.value = "Enter a phone number in international format, e.g. +919876543210"
            return
        }
        core.sendRequest(
            JSONObject()
                .put("@type", "setAuthenticationPhoneNumber")
                .put("phone_number", phone)
                .put(
                    "settings",
                    JSONObject()
                        .put("@type", "phoneNumberAuthenticationSettings")
                        .put("allow_flash_call", false)
                        .put("allow_sms_retriever_api", false)
                        .put("is_current_phone_number", true)
                )
        )
    }

    fun submitCode(code: String) {
        core.sendRequest(
            JSONObject()
                .put("@type", "checkAuthenticationCode")
                .put("code", code.trim())
        )
    }

    fun submitPassword(password: String) {
        core.sendRequest(
            JSONObject()
                .put("@type", "checkAuthenticationPassword")
                .put("password", password)
        )
    }

    fun openChat(chatId: Long) {
        val meta = chatMap[chatId]
        _chat.value = ChatUiState(
            chatId = chatId,
            title = meta?.title ?: "",
            loading = true,
        )
        core.openChat(chatId, PAGE)
    }

    fun closeChat() {
        _chat.value = null
        core.closeChat()
    }

    fun loadOlder() {
        val state = _chat.value ?: return
        if (state.loading || !state.hasOlder) return
        val before = state.messages.lastOrNull()?.id ?: return
        _chat.value = state.copy(loading = true)
        core.loadOlder(state.chatId, before, PAGE)
    }

    fun loadNewer() {
        val state = _chat.value ?: return
        if (!state.trimmedNewest) return
        val after = state.messages.firstOrNull()?.id ?: return
        _chat.value = state.copy(loading = true, trimmedNewest = false)
        core.loadNewer(state.chatId, after, PAGE)
    }

    fun search(query: String) {
        val state = _chat.value ?: return
        val trimmed = query.trim()
        if (trimmed.isEmpty()) return
        _chat.value = state.copy(loading = true, searchQuery = trimmed)
        core.search(state.chatId, trimmed, 50)
    }

    /** Leaves search mode and reloads the live window for the same chat. */
    fun clearSearch() {
        val state = _chat.value ?: return
        if (state.searchQuery.isEmpty()) return
        openChat(state.chatId)
    }

    fun clearError() {
        _error.value = null
    }

    // -- events -------------------------------------------------------------

    private fun onEvent(event: JSONObject) {
        when (event.optString("type")) {
            "authState" -> onAuth(event)
            "connection" -> _connection.value = event.optString("state")
            "chatUpsert" -> onChatUpsert(event)
            "page" -> onPage(event)
            "searchResults" -> onSearchResults(event)
            "messageAppended" -> onMessageAppended(event)
            "messagesDeleted" -> onMessagesDeleted(event)
            "error" -> {
                val message = event.optString("message").ifBlank { "Unknown error" }
                _error.value = message
            }
            "fatal" -> _error.value = event.optString("message")
        }
    }

    private fun onAuth(event: JSONObject) {
        _auth.value = when (val state = event.optString("state")) {
            "waitPhoneNumber" -> AuthUi.Phone
            "waitCode" -> AuthUi.Code(
                length = event.optInt("codeLength"),
                via = event.optString("codeType"),
            )
            "waitPassword" -> AuthUi.Password
            "ready" -> AuthUi.Ready
            "closed" -> AuthUi.Blocked("The session was closed by Telegram. Restart the app.")
            "loggingOut" -> AuthUi.Loading
            else -> AuthUi.Blocked("Unsupported sign-in step: $state")
        }
    }

    private fun onChatUpsert(event: JSONObject) {
        val chat = event.optJSONObject("chat")?.toUiChat() ?: return
        chatMap[chat.id] = chat
        _chats.value = chatMap.values
            .sortedWith(compareByDescending<UiChat> { it.order }.thenByDescending { it.lastDate })
    }

    private fun onPage(event: JSONObject) {
        val chatId = event.optLong("chatId")
        val current = _chat.value ?: return
        if (current.chatId != chatId) return
        // A live page must not overwrite search results the user is looking at.
        if (current.searchQuery.isNotEmpty()) return

        val dir = event.optString("dir")
        val incoming = parseMessages(event.optJSONArray("messages"))
        val hasOlder = event.optBoolean("hasOlder", false)

        val merged = when (dir) {
            "older" -> current.messages + incoming
            // "open" is a fresh newest page (local-only first, then network);
            // putting it first lets the fresher copy win the de-duplication.
            "open" -> incoming + current.messages
            else -> incoming + current.messages
        }

        val seen = HashSet<Long>(merged.size)
        var window = merged.filter { seen.add(it.id) }.sortedByDescending { it.id }

        var trimmedNewest = current.trimmedNewest
        var trimmedOldest = current.trimmedOldest
        if (window.size > MAX_WINDOW) {
            window = if (dir == "older") {
                // Scrolling up: keep the old end, drop from the newest side.
                trimmedNewest = true
                window.takeLast(MAX_WINDOW)
            } else {
                trimmedOldest = true
                window.take(MAX_WINDOW)
            }
        }

        _chat.value = current.copy(
            messages = window,
            hasOlder = hasOlder,
            trimmedNewest = trimmedNewest,
            trimmedOldest = trimmedOldest,
            loading = false,
        )
    }

    private fun onMessageAppended(event: JSONObject) {
        val current = _chat.value ?: return
        val chatId = event.optLong("chatId")
        if (current.chatId != chatId) return
        val message = event.optJSONObject("message")?.toUiMessage() ?: return
        if (current.messages.any { it.id == message.id }) return

        var window = (listOf(message) + current.messages).sortedByDescending { it.id }
        if (window.size > MAX_WINDOW) window = window.take(MAX_WINDOW)

        _chat.value = current.copy(messages = window, trimmedOldest = true)
    }

    private fun onSearchResults(event: JSONObject) {
        val current = _chat.value ?: return
        if (current.chatId != event.optLong("chatId")) return
        val results = parseMessages(event.optJSONArray("messages"))
        _chat.value = current.copy(
            messages = results,
            hasOlder = false,
            loading = false,
        )
    }

    private fun onMessagesDeleted(event: JSONObject) {
        val current = _chat.value ?: return
        if (current.chatId != event.optLong("chatId")) return
        val ids = HashSet<Long>()
        event.optJSONArray("ids")?.let { array ->
            for (i in 0 until array.length()) ids.add(array.optLong(i))
        }
        if (ids.isEmpty()) return
        _chat.value = current.copy(messages = current.messages.filterNot { it.id in ids })
    }

    private fun parseMessages(array: JSONArray?): List<UiMessage> {
        if (array == null) return emptyList()
        val out = ArrayList<UiMessage>(array.length())
        for (i in 0 until array.length()) {
            array.optJSONObject(i)?.let { out.add(it.toUiMessage()) }
        }
        return out
    }
}
