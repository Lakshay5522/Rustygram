//! Conversion from TDLib's JSON objects to the flat shapes the UI consumes.
//!
//! The message objects here are already the ones TDLib keeps in its own local
//! database, so nothing is duplicated: this module only reshapes them for
//! Kotlin and extracts the two fields the list needs before any media byte is
//! downloaded (text and the base64 minithumbnail).

use serde_json::Value;

fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key)
}

fn as_i64(v: Option<&Value>, default: i64) -> i64 {
    v.and_then(|x| x.as_i64()).unwrap_or(default)
}

fn as_str<'a>(v: Option<&'a Value>, default: &'a str) -> &'a str {
    v.and_then(|x| x.as_str()).unwrap_or(default)
}

/// The string we show in the list and use as the search snippet: the message
/// text, or the caption of a media message. Empty for sticker/service messages.
pub fn text_of(content: &Value) -> String {
    let kind = as_str(get(content, "@type"), "");
    let holder = match kind {
        "messageText" | "messageAnimatedEmoji" => Some("text"),
        "messagePhoto" | "messageVideo" | "messageDocument" | "messageAnimation"
        | "messageAudio" | "messageVoiceNote" | "messageVideoNote" => Some("caption"),
        _ => None,
    };
    match holder.and_then(|field| get(content, field)) {
        Some(obj) => as_str(get(obj, "text"), "").to_string(),
        None => String::new(),
    }
}

/// TDLib ships a tiny base64 JPEG/WebP minithumbnail inside the content object.
/// Painting it costs one decode and zero network requests, which is what keeps
/// a fast scroll from showing grey boxes.
pub fn thumb_of(content: &Value) -> Option<String> {
    let candidates = [
        get(content, "minithumbnail"),
        get(content, "photo").and_then(|p| get(p, "minithumbnail")),
        get(content, "video").and_then(|p| get(p, "minithumbnail")),
        get(content, "animation").and_then(|p| get(p, "minithumbnail")),
        get(content, "audio").and_then(|p| get(p, "album_cover_minithumbnail")),
        get(content, "document").and_then(|p| get(p, "minithumbnail")),
    ];
    for c in candidates.into_iter().flatten() {
        if let Some(data) = get(c, "data").and_then(|d| d.as_str()) {
            if !data.is_empty() {
                return Some(data.to_string());
            }
        }
    }
    None
}

pub fn message_id(m: &Value) -> Option<i64> {
    get(m, "id").and_then(|x| x.as_i64())
}

pub fn message_chat_id(m: &Value) -> i64 {
    as_i64(get(m, "chat_id"), 0)
}

/// `(last_message_id, last_text, last_date)` from a chat object.
pub fn last_message_of(chat: &Value) -> (i64, String, i32) {
    match get(chat, "last_message") {
        Some(lm) if !lm.is_null() => {
            let content = get(lm, "content").cloned().unwrap_or(Value::Null);
            (
                as_i64(get(lm, "id"), 0),
                text_of(&content),
                as_i64(get(lm, "date"), 0) as i32,
            )
        }
        _ => (0, String::new(), 0),
    }
}
