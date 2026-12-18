package com.rustgram.app.core

import org.json.JSONObject

/** One message as the list needs it. No media bytes, only the minithumbnail. */
data class UiMessage(
    val id: Long,
    val chatId: Long,
    val date: Int,
    val senderId: Long,
    val outgoing: Boolean,
    val text: String,
    val type: String,
    val thumb: String?,
)

data class UiChat(
    val id: Long,
    val title: String,
    val kind: String,
    val lastText: String,
    val lastDate: Int,
    val order: Long,
    val unread: Int,
)

/** Authentication, as far as the UI cares. */
sealed interface AuthUi {
    data object Loading : AuthUi
    data object Phone : AuthUi
    data class Code(val length: Int, val via: String) : AuthUi
    data object Password : AuthUi
    data object Ready : AuthUi
    data class Blocked(val message: String) : AuthUi
}

/**
 * The open chat's window.
 *
 * [messages] is newest-first and is the *only* copy of the window: TDLib owns
 * the storage, this list is what is currently rendered. [trimmedNewest] and
 * [trimmedOldest] record that a page was dropped from an end, so scrolling back
 * knows it must ask the core for that region again.
 */
data class ChatUiState(
    val chatId: Long,
    val title: String,
    val messages: List<UiMessage> = emptyList(),
    val hasOlder: Boolean = true,
    val trimmedNewest: Boolean = false,
    val trimmedOldest: Boolean = false,
    val loading: Boolean = false,
    /** Non-empty while showing search results instead of the live window. */
    val searchQuery: String = "",
)

fun JSONObject.toUiMessage(): UiMessage = UiMessage(
    id = optLong("id"),
    chatId = optLong("chatId"),
    date = optInt("date"),
    senderId = optLong("senderId"),
    outgoing = optBoolean("out"),
    text = optString("text"),
    type = optString("type"),
    thumb = if (isNull("thumb")) null else optString("thumb").ifEmpty { null },
)

fun JSONObject.toUiChat(): UiChat = UiChat(
    id = optLong("id"),
    title = optString("title"),
    kind = optString("kind"),
    lastText = optString("lastText"),
    lastDate = optInt("lastDate"),
    order = optLong("order"),
    unread = optInt("unread"),
)
