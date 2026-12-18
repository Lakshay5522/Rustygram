# Rustgram

An Android Telegram client with a Kotlin/Compose UI and a Rust core on top of
TDLib, built around one goal: opening and scrolling a channel with millions of
messages should feel the same as one with a hundred.

This is a working scaffold, not a finished client. Read
[What is and is not implemented](#what-is-and-is-not-implemented) before you
plan around it.

## What is here

```
app/                      Android app module (Kotlin + Compose)
  src/main/java/com/rustgram/app/
    core/CoreBridge.kt     JNI declarations, library load order
    core/CoreService.kt    poll loop, command senders
    core/UiModels.kt       UI state types + JSON parsing
    AppViewModel.kt        events -> state, window trimming
    ui/                    Login, ChatList, Chat, theme, thumbnails
rust/                     Rust core (cdylib), built by the NDK
  src/lib.rs              JNI exports, panic containment
  src/core.rs             command channel, event queue, config
  src/worker.rs           the thread that owns TDLib
  src/tdlib.rs            dlopen wrapper over td_json_client_*
  src/model.rs            TDLib JSON -> UI shapes
  src/cache.rs            byte-bounded message cache
scripts/                  build-rust, fetch-tdlib, build-release, bench/
docs/                     ARCHITECTURE, BENCHMARKS, RESEARCH (repo + licensing)
.github/workflows/        signed release CI
```

## Build it

### 0. Prerequisites

- JDK 17, Android SDK with **NDK 26.1.10909125**, `cmake` (only if you build
  TDLib yourself)
- Rust: `curl https://sh.rustup.rs -sSf | sh`
- A phone or emulator on API 26+

### 1. Your own Telegram API credentials

Get `api_id` and `api_hash` from <https://my.telegram.org> (API development
tools). Then create `local.properties` in the project root:

```properties
sdk.dir=/path/to/Android/Sdk
rustgram.apiId=1234567
rustgram.apiHash=0123456789abcdef0123456789abcdef
```

`local.properties` is gitignored. Never commit these, and never paste them into
a chat window. Without them the app starts and then reports a configuration
error instead of pretending to sign in.

### 2. Get TDLib (`libtdjson.so`)

There is no official prebuilt Android TDLib. Two options:

```bash
# you already have prebuilts laid out as <dir>/<abi>/libtdjson.so
TDJSON_DIR=/path/to/prebuilt scripts/fetch-tdlib.sh

# or build from source (slow: tens of minutes per ABI, several GB)
git clone --depth 1 https://github.com/tdlib/td ~/td
TD_SRC=~/td scripts/fetch-tdlib.sh
```

Either way the result lands in `app/src/main/jniLibs/<abi>/libtdjson.so`, which
is gitignored because it is a binary you built or vouched for.

### 3. Debug build

```bash
./gradlew :app:assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

The Gradle `preBuild` task runs `scripts/build-rust.sh` for you, and fails the
build if `libtdjson.so` is missing for any configured ABI — so a broken APK
cannot be produced silently.

The first Gradle build also needs a wrapper JAR, which is not committed. If
`./gradlew` complains, run `gradle wrapper --gradle-version 8.7` once, or open
the project in Android Studio and let it generate one.

### 4. Release build

```bash
cat > keystore.properties <<'EOF'
storeFile=release.jks
storePassword=...
keyAlias=...
keyPassword=...
EOF
scripts/build-release.sh
```

That builds the Rust core in release mode (LTO, one codegen unit, symbols
stripped), assembles a minified APK and prints its size and the `apksigner`
command to verify it. CI does the same from secrets — see
`.github/workflows/android-release.yml`.

## How the performance goal is met

Three separate guarantees, each explained in `docs/ARCHITECTURE.md`:

1. **Opening cost is independent of history size.** `getChatHistory` from the
   newest message with a small limit — no OFFSET, no row count.
2. **Nothing blocks the first frame.** The core starts on an IO thread after
   `setContent`; the chat window renders from an event, not a blocking call.
3. **The window is capped and the cap is explicit.** At most 600 messages are
   held; when a page is trimmed, a flag records which end went, so scrolling back
   refetches exactly that region instead of showing a hole.

Plus: a local-only history request paints instantly (and offline) before the
network request completes, minithumbnails are painted from bytes already in the
message object, and the worker thread blocks inside TDLib when idle rather than
polling on a timer.

## What is and is not implemented

Working end to end in the code:

- Telegram sign-in: phone number, code, two-step password (driven by TDLib's
  authorisation state machine, which the UI renders as data).
- Chat list from `loadChats` + `updateNewChat` / `updateChatLastMessage`, sorted
  by TDLib's own chat order.
- Opening a channel, jumping to the newest message, infinite scroll upward,
  refetching a trimmed region when scrolling back down.
- Local search inside the open chat (`searchChatMessages`).
- Minithumbnail previews while scrolling.

Stubbed, with the seam in place:

- Notifications, downloads and media viewer, reply/forward, multiple accounts,
  marking messages read, a foreground service, and edited-message updates.
  `docs/ARCHITECTURE.md` §7 lists them in the order worth doing.

Not verified, because this scaffold was written without a device, an NDK or a
network path to Telegram: **nothing here has been compiled or run.** Treat the
first build as the real review. The parts most likely to need a fix are the
Gradle/plugin versions (they move fast), the `jni` crate's exact signatures, and
TDLib's request field names, which change between TDLib releases.

## Benchmarks

`scripts/bench/measure.sh` plus `docs/BENCHMARKS.md`. The method matters more
than the tool: same device, same account, same channels, same adb-generated
scroll. No numbers are included here, because any number not measured on your
device would be fiction.

## Licensing

This project's own code is yours to license. Its dependencies are not:

- **TDLib** — Boost Software License 1.0 (permissive; keep the notice).
- **AndroidX / Compose / Kotlin** — Apache 2.0.

If you copy code from `DrKLO/Telegram` (GPL-2.0), `TGX-Android/Telegram-X`
(GPL-3.0), `exteraSquad/exteraGram` (GPL-3.0) or `AyuGram/AyuGram4A` (GPL-2.0),
your app becomes GPL. `docs/RESEARCH.md` covers this, including two links in the
original brief that point at the wrong repository.

Also: use your own API credentials, keep them out of git, and respect Telegram's
API rate limits. Features that hide read receipts or typing status from other
users can violate Telegram's terms of service and put an account at risk.
