//! Public entry point of the core: configuration, the command channel, and the
//! outbound event queue that the JNI layer drains.

use crate::error::{CoreError, Result};
use crate::worker::Worker;
use crossbeam_channel::{unbounded, Sender};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Hard cap on queued events. If the UI thread stops draining (paused app),
/// the oldest events are dropped rather than growing without bound — a
/// messaging client must not leak memory while backgrounded.
const MAX_QUEUED_EVENTS: usize = 4096;

#[derive(Clone, Debug)]
pub struct Config {
    pub database_dir: String,
    pub files_dir: String,
    /// Absolute path of libtdjson.so, used only if the soname lookup fails.
    pub tdjson_path: Option<String>,
    pub api_id: i32,
    pub api_hash: String,
    pub android_version: String,
}

impl Config {
    /// `databaseDir` / `filesDir` are optional here: the JNI layer overwrites
    /// them from the paths Kotlin passes separately, which is why they must not
    /// be required twice.
    pub fn from_json(v: &Value) -> Result<Self> {
        let opt = |k: &str| -> String {
            v.get(k)
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string()
        };
        Ok(Config {
            database_dir: opt("databaseDir"),
            files_dir: opt("filesDir"),
            tdjson_path: v
                .get("tdjsonPath")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string()),
            api_id: v.get("apiId").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
            api_hash: opt("apiHash"),
            android_version: {
                let s = opt("androidVersion");
                if s.is_empty() {
                    "Android".to_string()
                } else {
                    s
                }
            },
        })
    }
}

#[derive(Debug)]
pub enum Command {
    /// Verbatim TDLib request, used for the authentication state machine.
    Raw(String),
    OpenChat { chat_id: i64, limit: usize },
    CloseChat,
    LoadOlder { chat_id: i64, before: Option<i64>, limit: usize },
    LoadNewer { chat_id: i64, after: i64, limit: usize },
    LoadChats { limit: i32 },
    Search { chat_id: i64, query: String, limit: usize },
    Shutdown,
}

impl Command {
    pub fn from_json(v: &Value) -> Result<Self> {
        let cmd = v
            .get("cmd")
            .and_then(|x| x.as_str())
            .ok_or_else(|| CoreError::Config("command without 'cmd'".to_string()))?;

        let chat_id = || -> Result<i64> {
            v.get("chatId")
                .and_then(|x| x.as_i64())
                .ok_or_else(|| CoreError::Config("command without 'chatId'".to_string()))
        };
        let limit = || -> usize { v.get("limit").and_then(|x| x.as_u64()).unwrap_or(0) as usize };

        Ok(match cmd {
            "send" => Command::Raw(
                v.get("request")
                    .ok_or_else(|| CoreError::Config("send without 'request'".to_string()))?
                    .to_string(),
            ),
            "openChat" => Command::OpenChat {
                chat_id: chat_id()?,
                limit: limit(),
            },
            "closeChat" => Command::CloseChat,
            "loadOlder" => Command::LoadOlder {
                chat_id: chat_id()?,
                before: v.get("before").and_then(|x| x.as_i64()),
                limit: limit(),
            },
            "loadNewer" => Command::LoadNewer {
                chat_id: chat_id()?,
                after: v.get("after").and_then(|x| x.as_i64()).unwrap_or(0),
                limit: limit(),
            },
            "loadChats" => Command::LoadChats {
                limit: v.get("limit").and_then(|x| x.as_i64()).unwrap_or(50) as i32,
            },
            "search" => Command::Search {
                chat_id: chat_id()?,
                query: v
                    .get("query")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                limit: limit(),
            },
            "shutdown" => Command::Shutdown,
            other => {
                return Err(CoreError::Config(format!("unknown command '{other}'")));
            }
        })
    }
}

/// Outbound events, drained by the Kotlin polling loop.
pub struct EventQueue {
    inner: Mutex<VecDeque<String>>,
    cv: Condvar,
}

impl Default for EventQueue {
    fn default() -> Self {
        EventQueue {
            inner: Mutex::new(VecDeque::with_capacity(64)),
            cv: Condvar::new(),
        }
    }
}

impl EventQueue {
    pub fn push(&self, event: String) {
        let mut q = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= MAX_QUEUED_EVENTS {
            q.pop_front();
        }
        q.push_back(event);
        self.cv.notify_all();
    }

    fn drain_locked(q: &mut VecDeque<String>, max: usize) -> Vec<String> {
        let n = q.len().min(max);
        q.drain(..n).collect()
    }

    /// Blocks until at least one event exists or the timeout expires.
    pub fn wait_drain(&self, timeout_ms: u64, max: usize) -> Vec<String> {
        let mut q = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if q.is_empty() && timeout_ms > 0 {
            let (guard, _) = self
                .cv
                .wait_timeout(q, Duration::from_millis(timeout_ms))
                .unwrap_or_else(|e| e.into_inner());
            q = guard;
        }
        Self::drain_locked(&mut q, max)
    }

    pub fn drain(&self, max: usize) -> Vec<String> {
        let mut q = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Self::drain_locked(&mut q, max)
    }
}

pub struct Core {
    tx: Sender<Command>,
    events: Arc<EventQueue>,
    alive: AtomicBool,
    _worker: JoinHandle<()>,
}

impl Core {
    pub fn start(config: Config) -> Result<Self> {
        let (tx, rx) = unbounded::<Command>();
        let events = Arc::new(EventQueue::default());

        // Startup is reported back through a channel so `nativeInit` can return
        // an error to Kotlin instead of a handle that will never work.
        let (ready_tx, ready_rx) = crossbeam_channel::bounded::<std::result::Result<(), String>>(1);
        let worker_events = Arc::clone(&events);

        let handle = std::thread::Builder::new()
            .name("rustgram-core".to_string())
            .stack_size(1024 * 1024)
            .spawn(move || match Worker::new(config, Arc::clone(&worker_events)) {
                Ok(worker) => {
                    let _ = ready_tx.send(Ok(()));
                    worker.run(rx);
                }
                Err(e) => {
                    let msg = e.to_string();
                    worker_events.push(
                        serde_json::json!({"type": "fatal", "message": msg.clone()}).to_string(),
                    );
                    let _ = ready_tx.send(Err(msg));
                }
            })?;

        match ready_rx.recv_timeout(Duration::from_secs(20)) {
            Ok(Ok(())) => Ok(Core {
                tx,
                events,
                alive: AtomicBool::new(true),
                _worker: handle,
            }),
            Ok(Err(e)) => Err(CoreError::Other(e)),
            Err(_) => Err(CoreError::Other(
                "core did not start within 20s".to_string(),
            )),
        }
    }

    pub fn dispatch(&self, command: Command) -> Result<()> {
        self.tx
            .send(command)
            .map_err(|_| CoreError::Other("core thread is gone".to_string()))
    }

    pub fn dispatch_json(&self, v: &Value) -> Result<()> {
        self.dispatch(Command::from_json(v)?)
    }

    pub fn drain_events(&self, timeout_ms: u64, max: usize) -> Vec<String> {
        self.events.wait_drain(timeout_ms, max)
    }

    pub fn shutdown(&self) {
        if self.alive.swap(false, Ordering::SeqCst) {
            let _ = self.tx.send(Command::Shutdown);
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.shutdown();
    }
}
