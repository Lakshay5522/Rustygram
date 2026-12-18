//! Thin, safe wrapper over TDLib's JSON interface (`tdjson`).
//!
//! TDLib is loaded with `dlopen` rather than linked at build time:
//!
//! * the build then does not need libtdjson.so present, only the runtime does;
//! * a missing or wrong-ABI library surfaces as a readable error event;
//! * Kotlin calls `System.loadLibrary("tdjson")` first, so the dlopen below
//!   normally resolves to the already-loaded soname.
//!
//! TDLib's client handle is not thread safe. One `TdClient` lives on exactly
//! one thread (the worker in `worker.rs`) and is never shared.

use crate::error::{CoreError, Result};
use libloading::{Library, Symbol};
use std::ffi::{c_char, c_double, c_void, CStr, CString};
use std::path::Path;

type CreateFn = unsafe extern "C" fn() -> *mut c_void;
type SendFn = unsafe extern "C" fn(*mut c_void, *const c_char);
type ReceiveFn = unsafe extern "C" fn(*mut c_void, c_double) -> *const c_char;
type ExecuteFn = unsafe extern "C" fn(*const c_char) -> *const c_char;
type DestroyFn = unsafe extern "C" fn(*mut c_void);

pub struct TdClient {
    /// Kept alive for as long as the function pointers below are callable.
    _lib: Library,
    client: *mut c_void,
    send: SendFn,
    receive: ReceiveFn,
    execute: ExecuteFn,
    destroy: DestroyFn,
}

impl TdClient {
    /// `fallback_path` is the absolute path of libtdjson.so inside the APK's
    /// native library dir; it is only used if the soname lookup fails.
    pub fn open(fallback_path: Option<&Path>) -> Result<Self> {
        let lib = unsafe { Library::new("libtdjson.so") }.or_else(|first_err| {
            match fallback_path {
                Some(p) => unsafe { Library::new(p) },
                None => Err(first_err),
            }
        }).map_err(|e| {
            CoreError::Td(format!(
                "cannot load libtdjson.so ({e}). Build or download it into \
                 app/src/main/jniLibs/<abi>/ — see scripts/fetch-tdlib.sh"
            ))
        })?;

        unsafe {
            let create: Symbol<CreateFn> = lib
                .get(b"td_json_client_create\0")
                .map_err(|e| CoreError::Td(format!("td_json_client_create: {e}")))?;
            let send: Symbol<SendFn> = lib
                .get(b"td_json_client_send\0")
                .map_err(|e| CoreError::Td(format!("td_json_client_send: {e}")))?;
            let receive: Symbol<ReceiveFn> = lib
                .get(b"td_json_client_receive\0")
                .map_err(|e| CoreError::Td(format!("td_json_client_receive: {e}")))?;
            let execute: Symbol<ExecuteFn> = lib
                .get(b"td_json_client_execute\0")
                .map_err(|e| CoreError::Td(format!("td_json_client_execute: {e}")))?;
            let destroy: Symbol<DestroyFn> = lib
                .get(b"td_json_client_destroy\0")
                .map_err(|e| CoreError::Td(format!("td_json_client_destroy: {e}")))?;

            // Copy the pointers out so the borrow on `lib` ends here.
            let (create, send, receive, execute, destroy) =
                (*create, *send, *receive, *execute, *destroy);

            let client = create();
            if client.is_null() {
                return Err(CoreError::Td(
                    "td_json_client_create returned null".to_string(),
                ));
            }

            Ok(TdClient {
                _lib: lib,
                client,
                send,
                receive,
                execute,
                destroy,
            })
        }
    }

    /// Queues one request. Never blocks on the network: TDLib answers through
    /// `receive` (or an `update*`), tagged with the request's `@extra`.
    pub fn send_json(&self, json: &str) -> Result<()> {
        let c = CString::new(json)
            .map_err(|_| CoreError::Td("request contains an interior NUL".to_string()))?;
        unsafe { (self.send)(self.client, c.as_ptr()) };
        Ok(())
    }

    /// Blocks for at most `timeout` seconds; `None` means "no update yet".
    pub fn receive(&self, timeout: f64) -> Option<String> {
        unsafe {
            let p = (self.receive)(self.client, timeout);
            if p.is_null() {
                None
            } else {
                // The pointer is valid only until the next call to receive,
                // so copy immediately.
                Some(CStr::from_ptr(p).to_string_lossy().into_owned())
            }
        }
    }

    /// Synchronous, offline-only call (used for a handful of cheap queries).
    pub fn execute(&self, json: &str) -> Result<Option<String>> {
        let c = CString::new(json)
            .map_err(|_| CoreError::Td("request contains an interior NUL".to_string()))?;
        unsafe {
            let p = (self.execute)(c.as_ptr());
            if p.is_null() {
                Ok(None)
            } else {
                Ok(Some(CStr::from_ptr(p).to_string_lossy().into_owned()))
            }
        }
    }
}

impl Drop for TdClient {
    fn drop(&mut self) {
        // Runs before the fields are dropped, so the library is still loaded.
        if !self.client.is_null() {
            unsafe { (self.destroy)(self.client) };
            self.client = std::ptr::null_mut();
        }
    }
}
