# Repository research and licensing

This document is the Phase 1 deliverable: which open-source Telegram clients are
worth studying, what each is actually licensed under, and what is safe to reuse.

**What was verified, and how.** The licence identifiers, star counts and
descriptions below were read from the GitHub REST API and from the raw `LICENSE`
files on 2026-12-18. Anything about *internal architecture* is engineering
guidance for where to look, not a code review — the repositories were not
cloned for this pass.

---

## 1. The repositories, and what they really are

| Repository | Licence (verified) | What it is |
|---|---|---|
| `DrKLO/Telegram` | GPL-2.0 (`LICENSE` is the GNU GPL v2 text) | The official Telegram for Android client. Own MTProto implementation in Java/Kotlin, not TDLib. |
| `TGX-Android/Telegram-X` | GPL-3.0 | Telegram's official *alternative* Android client. TDLib-based. The best architectural reference for this project. |
| `exteraSquad/exteraGram` | GPL-3.0 | Third-party client "based on Android sources" — i.e. a fork lineage of `DrKLO/Telegram`. |
| `AyuGram/AyuGram4A` | GPL-2.0 | Fork of exteraGram; its own description says it is "an exteraGram based client with ToS breaking features in mind". |
| `tdlib/td` | Boost Software License 1.0 | The C++ library that does the Telegram protocol. Permissive — the easiest dependency to ship. |

### Corrections to the brief that came with this project

These matter because two of them would have sent you to the wrong code:

1. **"Telegram X repository: `github.com/Khmelov/Telegram`"** — that is a
   zero-star fork of `TGX-Android/Telegram-X`. Study the upstream repository,
   not the fork. The fork may be arbitrarily behind or modified.
2. **`github.com/MDGramYou/MDGramYou` does not exist** (the API returns 404).
   If you want that project's ideas, find its current home before relying on it.
3. **exteraGram is GPL-3.0, not GPL-2.0.** Its GitHub licence field reports
   GPL-3.0 and it has a root `LICENSE` file.
4. **"Telegraph X is a Telegram client"** — the brief itself corrects this:
   Telegra.ph is a publishing tool, unrelated to a messaging client.

## 2. Licence obligations that actually bite

- **GPL-2.0 code (DrKLO, AyuGram4A) and GPL-3.0 code (Telegram X, exteraGram)
  are not freely mixable.** A GPL-3.0 project may only incorporate GPL-2.0 code
  if that code carries the "or later" permission. Read the `LICENSE` and any
  `NOTICE`/header wording yourself; this document is engineering guidance, not
  legal advice.
- **Copying any of it into this project makes this project GPL.** That is fine
  if you intend to publish under the GPL; it is fatal if you planned a
  closed-source app.
- **Reading for ideas is not copying.** Architecture, interaction patterns and
  algorithms you reimplement independently are a different thing from pasted
  source. The clean-room route is: read for understanding, write your own code,
  never copy files, and never copy artwork, icons, sounds or the Telegram name
  and logo.
- **TDLib's Boost licence asks for almost nothing** beyond keeping the notice.
  It is why using TDLib as the protocol layer keeps your licensing simple.
- **Your own `api_id` / `api_hash`** from `my.telegram.org`, and never committed.
  This project reads them from `local.properties`, which is gitignored, and the
  CI job injects them from secrets.

## 3. What to study in each, and why

### Telegram X (`TGX-Android/Telegram-X`) — read this first

It is the only mainstream Android client built on TDLib, so its structure maps
onto this project directly.

- How it wraps `td_json_client_*` and owns a single update loop.
- How it turns `updateNewChat` / `updateChatLastMessage` into a sorted chat list
  without re-sorting the whole list on every update.
- How it drives the authorisation state machine as data, not as a screen flow.
- How it keeps a message list stable while pages arrive out of order.

### DrKLO/Telegram — read for the platform craft

- `RecyclerView` item stability and prefetch behaviour on very long lists.
- How media placeholders are drawn before bytes arrive (the same trick this
  project uses with TDLib's minithumbnails).
- Notification grouping and the foreground-service strategy.

Do **not** copy its protocol layer: it implements MTProto itself, and this
project deliberately does not.

### exteraGram and AyuGram4A — read for product surface

- Theme engines and per-chat customisation, if you want that later.
- AyuGram's "ghost mode" style features are the reason its own description
  mentions ToS-breaking behaviour: features that hide read receipts or typing
  status can violate Telegram's terms and can get an account limited. Treat that
  whole category as a product decision with account risk, not a technical one.

## 4. What this project takes from each — and what it does not

| Taken | Source of the idea | Notes |
|---|---|---|
| TDLib as the only storage and protocol layer | Telegram X | Reimplemented here; no code copied. |
| Local-first page paint, then network refresh | Telegram X, DrKLO | `worker.rs` issues a `only_local` history request and a network one. |
| Minithumbnail placeholders while scrolling | DrKLO | Uses the base64 thumbnail TDLib already sends. |
| Bounded window + explicit trim flags | this project | `AppViewModel.MAX_WINDOW` and the `trimmedNewest`/`trimmedOldest` flags. |
| Compose UI, Material 3 | this project | Original; no assets, icons or branding from any client. |

Nothing in this repository is copied source from any of the projects above. If
you later do copy, the GPL obligations in section 2 apply to your whole app.
