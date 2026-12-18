//! The single thread that owns TDLib.
//!
//! Storage decision: **TDLib is the only database.** It already keeps a
//! persistent message database (`use_message_database`), a chat-info database
//! and an encrypted session store, and its `getChatHistory` serves cached
//! regions from that database without a network round trip. A second SQLite
//! index would duplicate every message and every byte of text for no gain, so
//! this core keeps only:
//!
//! * an in-memory chat list (bounded), for instant list rendering;
//! * a byte-bounded cache of serialised message JSON (`cache.rs`);
//! * the open-chat window, which the Kotlin side owns and trims.
//!
//! Layout of the loop:
//!
//! * **Commands arrive on a channel**, never as a direct JNI call into this
//!   thread, so a tap cannot block on TDLib's internal locks.
//! * **Network work is fire-and-forget.** Every request is tagged with
//!   `@extra`; the answer arrives later as an update and is emitted then.
//!   Nothing on the UI path waits for the network.
//! * **Idle costs nothing.** When there are no commands the thread blocks in
//!   `td_json_client_receive`, so a backgrounded app burns no CPU.

use crate::cache::MessageCache;
use crate::core::{Command, Config, EventQueue};
use crate::error::{CoreError, Result};
use crate::model;
use crate::tdlib::TdClient;
use crossbeam_channel::Receiver;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

const DEFAULT_PAGE: usize = 80;
const MAX_LIMIT: usize = 100; // TDLib's hard cap on getChatHistory
const MAX_TRACKED_CHATS: usize = 500;
const CACHE_BUDGET_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug)]
struct ChatEntry {
    id: i64,
    title: String,
    kind: String,
    last_text: String,
    last_date: i32,
    order: i64,
    unread: i32,
}

impl ChatEntry {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "kind": self.kind,
            "lastText": self.last_text,
            "lastDate": self.last_date,
            "order": self.order,
            "unread": self.unread,
        })
    }
}

pub struct Worker {
    td: TdClient,
    out: Arc<EventQueue>,
    config: Config,
    params_sent: bool,
    open_chat: Option<i64>,
    chats: HashMap<i64, ChatEntry>,
    cache: MessageCache,
}

impl Worker {
    pub fn new(config: Config, out: Arc<EventQueue>) -> Result<Self> {
        std::fs::create_dir_all(&config.database_dir)?;
        std::fs::create_dir_all(&config.files_dir)?;

        let td = TdClient::open(config.tdjson_path.as_deref().map(Path::new))?;

        Ok(Worker {
            td,
            out,
            config,
            params_sent: false,
            open_chat: None,
            chats: HashMap::new(),
            cache: MessageCache::new(CACHE_BUDGET_BYTES),
        })
    }

    pub fn run(mut self, rx: Receiver<Command>) {
        self.emit(json!({"type": "coreReady"}));
        loop {
            let mut did_work = false;

            while let Ok(cmd) = rx.try_recv() {
                did_work = true;
                if matches!(cmd, Command::Shutdown) {
                    self.emit(json!({"type": "coreStopped"}));
                    return;
                }
                if let Err(e) = self.handle_command(cmd) {
                    self.emit(json!({"type": "error", "message": e.to_string()}));
                }
            }

            // TDLib's receive *is* the sleep: 20 ms when work was just done, so
            // a follow-up update is not delayed, and blocking when idle.
            let timeout = if did_work { 0.0 } else { 0.02 };
            if let Some(raw) = self.td.receive(timeout) {
                if let Err(e) = self.handle_update(&raw) {
                    self.emit(json!({"type": "error", "message": e.to_string()}));
                }
            }
        }
    }

    // -- commands -----------------------------------------------------------

    fn handle_command(&mut self, cmd: Command) -> Result<()> {
        match cmd {
            Command::Shutdown => Ok(()),

            Command::Raw(request) => self.td.send_json(&request),

            Command::LoadChats { limit } => self.td.send_json(
                &json!({
                    "@type": "loadChats",
                    "limit": limit,
                    "chat_list": {"@type": "chatListMain"},
                    "@extra": "loadChats"
                })
                .to_string(),
            ),

            Command::OpenChat { chat_id, limit } => {
                let limit = clamp_limit(limit);
                self.open_chat = Some(chat_id);

                self.td
                    .send_json(&json!({"@type": "openChat", "chat_id": chat_id}).to_string())?;

                // Two requests for one screen: the local-only one paints
                // instantly from TDLib's database (works offline), the other
                // refreshes from the server. The UI merges by message id.
                self.request_history(chat_id, 0, limit, "open", true)?;
                self.request_history(chat_id, 0, limit, "open", false)
            }

            Command::CloseChat => {
                if let Some(chat_id) = self.open_chat.take() {
                    self.td.send_json(
                        &json!({"@type": "closeChat", "chat_id": chat_id}).to_string(),
                    )?;
                }
                Ok(())
            }

            Command::LoadOlder {
                chat_id,
                before,
                limit,
            } => {
                let limit = clamp_limit(limit);
                let anchor = before.unwrap_or(0);
                if anchor == 0 {
                    return Ok(());
                }
                // from_message_id is inclusive, so ask for one extra and drop
                // the anchor in on_history_response to keep pages contiguous.
                self.request_history(chat_id, anchor, limit + 1, "older", false)
            }

            Command::LoadNewer {
                chat_id,
                after,
                limit,
            } => {
                let limit = clamp_limit(limit);
                if after == 0 {
                    return self.request_history(chat_id, 0, limit, "open", false);
                }
                // A negative offset asks TDLib for messages *newer* than
                // from_message_id; the API caps that offset at 99.
                let offset = -(limit.min(99) as i64);
                self.td.send_json(
                    &json!({
                        "@type": "getChatHistory",
                        "chat_id": chat_id,
                        "from_message_id": after,
                        "offset": offset,
                        "limit": limit,
                        "only_local": false,
                        "@extra": format!("hist|newer|{after}|{limit}|0")
                    })
                    .to_string(),
                )
            }

            Command::Search {
                chat_id,
                query,
                limit,
            } => {
                let limit = clamp_limit(limit);
                if query.trim().is_empty() {
                    return Ok(());
                }
                // TDLib searches its local database first and reaches the
                // server only when it must, so this is the whole search path.
                self.td.send_json(
                    &json!({
                        "@type": "searchChatMessages",
                        "chat_id": chat_id,
                        "query": query,
                        "from_message_id": 0,
                        "offset": 0,
                        "limit": limit,
                        "message_thread_id": 0,
                        "@extra": format!("search|{chat_id}|{limit}")
                    })
                    .to_string(),
                )
            }
        }
    }

    fn request_history(
        &mut self,
        chat_id: i64,
        from: i64,
        limit: usize,
        dir: &str,
        only_local: bool,
    ) -> Result<()> {
        let limit = clamp_limit(limit);
        self.td.send_json(
            &json!({
                "@type": "getChatHistory",
                "chat_id": chat_id,
                "from_message_id": from,
                "offset": 0,
                "limit": limit,
                "only_local": only_local,
                "@extra": format!(
                    "hist|{dir}|{from}|{limit}|{}",
                    if only_local { 1 } else { 0 }
                )
            })
            .to_string(),
        )
    }

    // -- updates ------------------------------------------------------------

    fn handle_update(&mut self, raw: &str) -> Result<()> {
        let v: Value = serde_json::from_str(raw)
            .map_err(|e| CoreError::Other(format!("malformed TDLib update: {e}")))?;
        let ty = v.get("@type").and_then(|x| x.as_str()).unwrap_or("");

        match ty {
            "updateAuthorizationState" => self.on_auth_state(&v),
            "updateConnectionState" => {
                let state = v
                    .get("state")
                    .and_then(|s| s.get("@type"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("unknown");
                self.emit(json!({"type": "connection", "state": state}));
                Ok(())
            }
            "updateNewChat" => {
                if let Some(chat) = v.get("chat") {
                    self.upsert_chat(chat, None);
                }
                Ok(())
            }
            "updateChatLastMessage" => {
                let chat_id = v.get("chat_id").and_then(|x| x.as_i64()).unwrap_or(0);
                let order = v.get("order").and_then(|x| x.as_i64()).unwrap_or(0);
                if let Some(lm) = v.get("last_message") {
                    if !lm.is_null() {
                        let (_, text, date) =
                            model::last_message_of(&json!({"last_message": lm}));
                        self.upsert_chat(
                            &json!({"id": chat_id, "last_message": lm}),
                            Some((order, text, date)),
                        );
                    }
                }
                Ok(())
            }
            "updateNewMessage" => {
                if let Some(msg) = v.get("message") {
                    let chat_id = model::message_chat_id(msg);
                    if self.open_chat == Some(chat_id) {
                        let mj = self.message_json(msg);
                        self.emit(json!({
                            "type": "messageAppended",
                            "chatId": chat_id,
                            "message": mj,
                        }));
                    }
                }
                Ok(())
            }
            "updateDeleteMessages" => {
                let chat_id = v.get("chat_id").and_then(|x| x.as_i64()).unwrap_or(0);
                let ids: Vec<i64> = v
                    .get("message_ids")
                    .and_then(|x| x.as_array())
                    .map(|a| a.iter().filter_map(|i| i.as_i64()).collect())
                    .unwrap_or_default();
                self.emit(json!({"type": "messagesDeleted", "chatId": chat_id, "ids": ids}));
                Ok(())
            }
            "messages" => self.on_messages(&v),
            "error" => {
                let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(0);
                let message = v
                    .get("message")
                    .and_then(|x| x.as_str())
                    .unwrap_or("unknown error");
                let extra = v.get("@extra").and_then(|x| x.as_str()).unwrap_or("");
                // 404 from loadChats only means every chat is already loaded.
                if extra == "loadChats" && code == 404 {
                    return Ok(());
                }
                self.emit(json!({
                    "type": "error",
                    "code": code,
                    "message": message,
                    "extra": extra
                }));
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn on_auth_state(&mut self, v: &Value) -> Result<()> {
        let state = v.get("authorization_state").cloned().unwrap_or(Value::Null);
        let kind = state
            .get("@type")
            .and_then(|x| x.as_str())
            .unwrap_or("authorizationStateUnknown");

        if kind == "authorizationStateWaitTdlibParameters" {
            return self.send_tdlib_parameters();
        }

        let mut event = json!({
            "type": "authState",
            "state": kind.trim_start_matches("authorizationState"),
        });
        if kind == "authorizationStateWaitCode" {
            if let Some(info) = state.get("code_info") {
                event["codeType"] = json!(
                    info.get("type")
                        .and_then(|t| t.get("@type"))
                        .and_then(|t| t.as_str())
                        .unwrap_or("")
                );
                event["codeLength"] =
                    json!(info.get("code_length").and_then(|x| x.as_i64()).unwrap_or(0));
            }
        }
        self.emit(event);

        // The chat list can only be requested once authorisation is ready;
        // asking earlier makes TDLib answer with an error.
        if kind == "authorizationStateReady" {
            self.td.send_json(
                &json!({
                    "@type": "loadChats",
                    "limit": 100,
                    "chat_list": {"@type": "chatListMain"},
                    "@extra": "loadChats"
                })
                .to_string(),
            )?;
        }
        Ok(())
    }

    fn send_tdlib_parameters(&mut self) -> Result<()> {
        if self.params_sent {
            return Ok(());
        }
        if self.config.api_id == 0 || self.config.api_hash.is_empty() {
            return Err(CoreError::Config(
                "api_id / api_hash are missing. Put rustgram.apiId and \
                 rustgram.apiHash in local.properties (see README.md), then rebuild."
                    .to_string(),
            ));
        }
        self.params_sent = true;
        let req = json!({
            "@type": "setTdlibParameters",
            "use_test_dc": false,
            "database_directory": self.config.database_dir,
            "files_directory": self.config.files_dir,
            "use_file_database": true,
            "use_chat_info_database": true,
            "use_message_database": true,
            "use_secret_chats": false,
            "api_id": self.config.api_id,
            "api_hash": self.config.api_hash,
            "system_language_code": "en",
            "device_model": "Rustgram",
            "system_version": self.config.android_version,
            "application_version": env!("CARGO_PKG_VERSION"),
            "enable_storage_optimizer": true,
            "ignore_file_names": false
        });
        self.td.send_json(&req.to_string())
    }

    fn on_messages(&mut self, v: &Value) -> Result<()> {
        let extra = v.get("@extra").and_then(|x| x.as_str()).unwrap_or("");
        let total_count = v.get("total_count").and_then(|x| x.as_i64()).unwrap_or(0);
        let messages: Vec<Value> = match v.get("messages").and_then(|x| x.as_array()) {
            Some(a) => a.clone(),
            None => return Ok(()),
        };

        if let Some(rest) = extra.strip_prefix("hist|") {
            let parts: Vec<&str> = rest.split('|').collect();
            if parts.len() != 4 {
                return Ok(());
            }
            let dir = parts[0];
            let anchor: i64 = parts[1].parse().unwrap_or(0);
            let limit: usize = parts[2].parse().unwrap_or(DEFAULT_PAGE);

            let filtered: Vec<Value> = messages
                .into_iter()
                .filter(|m| match model::message_id(m) {
                    Some(id) => match dir {
                        // Pages must not overlap what the UI already holds.
                        "older" => anchor == 0 || id < anchor,
                        "newer" => id > anchor,
                        _ => true,
                    },
                    None => false,
                })
                .collect();

            let has_older = match dir {
                // A page that came back full means there is probably more.
                "older" => filtered.len() >= limit,
                // For the newest page, total_count is authoritative.
                _ => filtered.len() >= limit || total_count > filtered.len() as i64,
            };
            let out: Vec<Value> = filtered.iter().map(|m| self.message_json(m)).collect();
            let chat_id = out
                .first()
                .and_then(|m| m.get("chatId"))
                .and_then(|x| x.as_i64())
                .or(self.open_chat)
                .unwrap_or(0);

            self.emit(json!({
                "type": "page",
                "chatId": chat_id,
                "dir": dir,
                "anchor": anchor,
                "messages": out,
                "hasOlder": has_older,
                "totalCount": total_count,
            }));
            return Ok(());
        }

        if let Some(rest) = extra.strip_prefix("search|") {
            let parts: Vec<&str> = rest.split('|').collect();
            let chat_id: i64 = parts.first().and_then(|p| p.parse().ok()).unwrap_or(0);
            let out: Vec<Value> = messages.iter().map(|m| self.message_json(m)).collect();
            self.emit(json!({
                "type": "searchResults",
                "chatId": chat_id,
                "messages": out,
                "totalCount": total_count,
            }));
        }
        Ok(())
    }

    // -- helpers ------------------------------------------------------------

    /// Merges a chat object into the bounded in-memory list and emits it.
    fn upsert_chat(&mut self, chat: &Value, extra: Option<(i64, String, i32)>) {
        let chat_id = match chat.get("id").and_then(|x| x.as_i64()) {
            Some(id) => id,
            None => return,
        };
        let (_, last_text, last_date) = model::last_message_of(chat);

        let entry = self.chats.entry(chat_id).or_insert_with(|| ChatEntry {
            id: chat_id,
            title: String::new(),
            kind: String::new(),
            last_text: String::new(),
            last_date: 0,
            order: 0,
            unread: 0,
        });

        if let Some(title) = chat.get("title").and_then(|x| x.as_str()) {
            entry.title = title.to_string();
        }
        if let Some(kind) = chat
            .get("type")
            .and_then(|t| t.get("@type"))
            .and_then(|x| x.as_str())
        {
            entry.kind = kind.to_string();
        }
        if let Some(u) = chat.get("unread_count").and_then(|x| x.as_i64()) {
            entry.unread = u as i32;
        }
        entry.last_text = last_text;
        entry.last_date = last_date;
        if let Some((order, text, date)) = extra {
            entry.order = entry.order.max(order);
            entry.last_text = text;
            entry.last_date = date;
        }

        let payload = entry.to_json();
        self.emit(json!({"type": "chatUpsert", "chat": payload}));
        self.trim_chats();
    }

    fn trim_chats(&mut self) {
        if self.chats.len() <= MAX_TRACKED_CHATS {
            return;
        }
        let mut entries: Vec<(i64, i64)> = self
            .chats
            .values()
            .map(|c| (c.id, c.order))
            .collect();
        entries.sort_by_key(|(_, order)| *order);
        let drop_count = entries.len() - MAX_TRACKED_CHATS;
        for (id, _) in entries.into_iter().take(drop_count) {
            self.chats.remove(&id);
        }
    }

    fn message_json(&mut self, m: &Value) -> Value {
        let id = model::message_id(m).unwrap_or(0);
        if let Some(cached) = self.cache.get(id) {
            if let Ok(v) = serde_json::from_str::<Value>(cached) {
                return v;
            }
        }
        let content = m.get("content").cloned().unwrap_or(Value::Null);
        let v = json!({
            "id": id,
            "chatId": model::message_chat_id(m),
            "date": m.get("date").and_then(|x| x.as_i64()).unwrap_or(0),
            "senderId": sender_id(m),
            "out": m.get("is_outgoing").and_then(|x| x.as_bool()).unwrap_or(false),
            "text": model::text_of(&content),
            "type": content.get("@type").and_then(|x| x.as_str()).unwrap_or("unknown"),
            "thumb": model::thumb_of(&content),
        });
        self.cache.put(id, v.to_string());
        v
    }

    fn emit(&self, v: Value) {
        self.out.push(v.to_string());
    }
}

fn sender_id(m: &Value) -> i64 {
    match m.get("sender_id") {
        Some(sid) => {
            for key in ["user_id", "chat_id", "message_sender_id"] {
                if let Some(id) = sid.get(key).and_then(|x| x.as_i64()) {
                    if id != 0 {
                        return id;
                    }
                }
            }
            0
        }
        None => 0,
    }
}

fn clamp_limit(limit: usize) -> usize {
    if limit == 0 {
        DEFAULT_PAGE
    } else {
        limit.min(MAX_LIMIT)
    }
}
