# Architecture

```
┌─────────────────────────────────────────────────────────────┐
│ Compose UI (Kotlin)                                         │
│   LoginScreen · ChatListScreen · ChatScreen (LazyColumn)    │
│   State: StateFlow<AuthUi> · StateFlow<List<UiChat>> ·      │
│          StateFlow<ChatUiState?>                            │
└───────────────────────────▲─────────────────────────────────┘
                            │ JSON events (one SharedFlow)
┌───────────────────────────┴─────────────────────────────────┐
│ CoreService (Kotlin)                                        │
│   one IO coroutine → CoreBridge.nativePoll(250 ms)          │
└───────────────────────────▲─────────────────────────────────┘
                            │ JNI: init / send / poll
┌───────────────────────────┴─────────────────────────────────┐
│ Rust core — one thread ("rustgram-core")                    │
│   command channel → Worker → EventQueue                     │
│   Worker owns: TdClient, chat map, message JSON cache       │
└───────────────────────────▲─────────────────────────────────┘
                            │ dlopen + td_json_client_*
┌───────────────────────────┴─────────────────────────────────┐
│ TDLib (C++) — protocol, session store, message database     │
└─────────────────────────────────────────────────────────────┘
```

## 1. Why Rust is here at all

TDLib already does the protocol, the encryption, the network and the local
message database. Rewriting any of that would be the classic way to make a
messaging client both slower and less secure.

Rust is used for the layer that decides **what to ask TDLib for, when, and what
the UI is allowed to hold in memory**:

- one thread that owns the TDLib client, so no lock contention on the UI path;
- request correlation through `@extra` tags instead of callbacks;
- page shaping (deduplication, anchoring, `hasOlder`) in native code;
- a byte-bounded message cache;
- a bounded in-memory chat list.

That is the part that gets messy in Kotlin when it is spread across callbacks,
and it is the part that runs on every scroll.

## 2. Threading contract

| Thread | Owns | Never does |
|---|---|---|
| UI thread | Compose state, LazyColumn | any JNI call that can block on the network |
| `CoreService` IO coroutine | the poll loop | touch TDLib directly |
| `rustgram-core` | TDLib client, chat map, cache | block on the UI |

Rules that make this safe:

- **Commands are queued, never executed inline.** `nativeSend` pushes onto a
  `crossbeam_channel`; the worker drains it at the top of each loop iteration.
- **The worker sleeps inside TDLib.** When idle, it blocks in
  `td_json_client_receive(0.02)`. No spin loop, no timer.
- **Events are drained in batches.** `nativePoll` waits up to 250 ms for the
  first event and then returns everything queued, as one JSON array. One JNI
  round trip per batch instead of one per message.
- **No panic crosses the boundary.** Every JNI entry point wraps its body in
  `catch_unwind`; a failure returns 0/null and a message readable through
  `nativeLastError()`.

## 3. Wire protocol

Two JSON channels, both documented by the code that produces them.

### Commands (Kotlin → Rust)

| `cmd` | Fields | Effect |
|---|---|---|
| `send` | `request` | verbatim TDLib request (auth steps, and anything not wrapped yet) |
| `openChat` | `chatId`, `limit` | `openChat` + local-only history + network history |
| `closeChat` | — | `closeChat` |
| `loadOlder` | `chatId`, `before`, `limit` | history strictly older than `before` |
| `loadNewer` | `chatId`, `after`, `limit` | history strictly newer than `after` |
| `loadChats` | `limit` | `loadChats` on the main list |
| `search` | `chatId`, `query`, `limit` | `searchChatMessages` |

### Events (Rust → Kotlin)

| `type` | Payload |
|---|---|
| `coreReady` / `coreStopped` | — |
| `authState` | `state`, and for the code step `codeType`, `codeLength` |
| `connection` | `state` (`connectionStateReady`, …) |
| `chatUpsert` | `chat { id, title, kind, lastText, lastDate, order, unread }` |
| `page` | `chatId`, `dir` (`open`/`older`/`newer`), `anchor`, `messages[]`, `hasOlder`, `totalCount` |
| `messageAppended` | `chatId`, `message` |
| `messagesDeleted` | `chatId`, `ids[]` |
| `searchResults` | `chatId`, `messages[]`, `totalCount` |
| `error` | `code`, `message`, `extra` |
| `fatal` | `message` (startup failure, readable by the user) |

`dir: "open"` is sent twice on purpose: once from TDLib's local database
(`only_local = true`, paints instantly, works offline) and once from the network.
The UI merges by message id, newest copy winning.

## 4. Opening a channel with millions of messages

The performance story is three separate guarantees.

**a. The cost of opening does not depend on history size.**
`getChatHistory(chat_id, from_message_id = 0, limit = 80)` asks for the *newest*
80 messages. TDLib resolves that from its own index; there is no `OFFSET` and no
row count anywhere on the path. Opening a 5-million-message channel performs the
same work as opening an 80-message one.

**b. Nothing blocks the first frame.**
The UI opens the chat with an empty window and a spinner state; the page arrives
as an event. `MainActivity` starts the core on an IO coroutine after
`setContent`, so TDLib's database open never lands on the critical path of the
first frame.

**c. Scrolling is bounded, and the bound is explicit.**
`AppViewModel` holds at most `MAX_WINDOW = 600` messages. When a page pushes past
the cap, the far end is dropped and a flag records which end went:

- `trimmedNewest` — the newest messages were dropped while scrolling up;
- `trimmedOldest` — the oldest were dropped while scrolling down.

Scrolling back into a dropped region fires `loadNewer` / `loadOlder` for exactly
that region. The window is never silently holed, and memory does not grow with
the channel.

**d. Pages cannot overlap.**
`getChatHistory`'s `from_message_id` is *inclusive*, so an "older" request asks
for `limit + 1` and the Rust side drops every message `>= anchor`. The UI
additionally de-duplicates by id, so a retried or overlapping response cannot
duplicate a row (which in Compose would be a duplicate-key crash).

## 5. Storage decision, and its trade-off

**Decision: TDLib is the only database.** No second SQLite index.

What that buys:

- one copy of every message instead of two, so roughly half the disk and half
  the write amplification;
- no schema to migrate, no divergence between TDLib's view and ours;
- TDLib's `getChatHistory` already serves cached regions without a network round
  trip, which is the behaviour we wanted from an index anyway;
- search is `searchChatMessages`, which searches the local database first and
  reaches the server only when it must.

What it costs, honestly:

- **Search is TDLib's FTS, not yours.** You cannot add custom tokenisers,
  ranking, or cross-chat filters beyond what TDLib exposes.
- **No cheap aggregate queries.** "How many messages in this chat?" comes from
  `total_count` on a history response, not from a `COUNT(*)` you control.
- **You cannot page by an arbitrary key.** Anything that needs a custom index
  (for example, "all messages from this sender, oldest first, across chats")
  needs TDLib's own search endpoints or a new index.
- **TDLib's storage format is not yours.** It changes between TDLib versions;
  you must not read its files directly.

If a future feature needs an index TDLib does not provide, add a *derived* index
(message id + the one field you need) rather than a copy of the messages.

## 6. Memory

| Budget | Where | Enforced by |
|---|---|---|
| ≤ 600 messages in the window | `AppViewModel.MAX_WINDOW` | trim on every page merge |
| 8 MiB of serialised message JSON | `cache.rs` | second-chance eviction, oversized entries rejected |
| ≤ 500 tracked chats | `worker.rs` | evict lowest `order` |
| 96 decoded minithumbnails | `Thumbs.kt` | `LruCache` |
| ≤ 4096 queued events | `core.rs` | oldest dropped when the UI stops draining |

The event cap matters: a paused app that stops polling must not grow an
unbounded queue.

## 7. Not implemented yet

Stubbed, in the order worth doing next:

1. **Notifications.** Needs a notification channel, grouping per chat, and
   `updateNewMessage` routing when the app is backgrounded. `POST_NOTIFICATIONS`
   is already declared.
2. **Downloads / media viewer.** TDLib exposes `downloadFile` with progress
   updates; nothing in this scaffold calls it, and `ChatScreen` shows the
   minithumbnail only.
3. **Reply and forward.** `sendMessage` with `reply_to`, and `forwardMessages`.
4. **Multiple accounts.** The core is single-client by construction: one
   `TdClient`, one database directory. Multi-account means one core instance per
   account, each with its own `database_directory` — the JNI registry in `lib.rs`
   already keys cores by handle, so the shape is there.
5. **Marking messages read.** `viewMessages` on window change.
6. **A foreground service** so the poll loop survives backgrounding without
   Android freezing the process.
7. **`updateMessageContent`** handling — an edited message keeps its old text in
   the window until it is refetched.
