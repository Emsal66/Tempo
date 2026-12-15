//! Suspend/resume notifications via `PowerRegisterSuspendResumeNotification`
//! (SHELL-06, RESEARCH "Power resume callback").
//!
//! The OS calls [`callback`] on a system thread. It only does a non-blocking
//! `UnboundedSender::send` (no locking, no logging, no allocation beyond the
//! channel node) and returns 0 (T-01-13-01). The scheduler also detects
//! resumes from wall-clock gaps, so a missed callback (some Modern Standby
//! machines) only delays catch-up until the next tick.

#![cfg(windows)]

use core::ffi::c_void;

use mornfold_core::platform::PowerEvent;
use tokio::sync::mpsc::UnboundedSender;
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE};
use windows::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY, PowerRegisterSuspendResumeNotification,
    PowerUnregisterSuspendResumeNotification,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
};

/// A live registration. Dropping it unregisters the callback first and only
/// then frees the boxed context and parameters, so the OS never sees a
/// dangling pointer.
pub struct PowerRegistration {
    handle: *mut c_void,
    // Both allocations (from `Box::into_raw`) must outlive the registration;
    // the OS reads them. Freed in `Drop` after unregistering.
    params: *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
    context: *mut UnboundedSender<PowerEvent>,
}

// SAFETY: the raw handle and the boxed allocations are only touched in `Drop`
// (after unregistering); the context is an `UnboundedSender`, which is
// `Send + Sync`, and the OS callback only reads it through a shared reference.
unsafe impl Send for PowerRegistration {}
// SAFETY: see `Send`; no `&self` method touches the raw pointers.
unsafe impl Sync for PowerRegistration {}

impl Drop for PowerRegistration {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: `handle` came from a successful registration and is
            // unregistered exactly once, here.
            let err = unsafe {
                PowerUnregisterSuspendResumeNotification(HPOWERNOTIFY(self.handle as isize))
            };
            if err != ERROR_SUCCESS {
                // Leak both allocations: the OS may still call back with them.
                log::warn!("güç bildirimi kaydı kaldırılamadı: {}", err.0);
                return;
            }
            self.handle = core::ptr::null_mut();
        }
        // SAFETY: both pointers come from `Box::into_raw` in `register` and
        // are freed exactly once, after the callback can no longer run.
        unsafe {
            drop(Box::from_raw(self.params));
            drop(Box::from_raw(self.context));
        }
    }
}

/// OS callback. Runs on a system thread: send only, never block.
unsafe extern "system" fn callback(
    context: *const c_void,
    kind: u32,
    _setting: *const c_void,
) -> u32 {
    if context.is_null() {
        return 0;
    }
    // SAFETY: `context` points at the boxed sender owned by the live
    // `PowerRegistration`, which unregisters before freeing it.
    let tx = unsafe { &*(context as *const UnboundedSender<PowerEvent>) };
    match kind {
        PBT_APMSUSPEND => {
            let _ = tx.send(PowerEvent::Suspend);
        }
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
            let _ = tx.send(PowerEvent::Resumed);
        }
        _ => {}
    }
    0
}

/// Subscribes to suspend/resume notifications; events go to `tx`.
pub fn register(tx: UnboundedSender<PowerEvent>) -> windows::core::Result<PowerRegistration> {
    let context = Box::into_raw(Box::new(tx));
    let params = Box::into_raw(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(callback),
        Context: context.cast(),
    }));
    // From here on `Drop` frees both allocations (and unregisters once the
    // handle is set), including on the error path below.
    let mut registration = PowerRegistration {
        handle: core::ptr::null_mut(),
        params,
        context,
    };
    let mut handle: *mut c_void = core::ptr::null_mut();
    // SAFETY: `params` and `context` stay allocated until the registration is
    // dropped, which unregisters before freeing them.
    let err = unsafe {
        PowerRegisterSuspendResumeNotification(
            DEVICE_NOTIFY_CALLBACK,
            HANDLE(params.cast()),
            &mut handle,
        )
    };
    err.ok()?;
    registration.handle = handle;
    Ok(registration)
}
