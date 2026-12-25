//! Ctrl+C while `koval` waits or downloads: say that the job goes on and how
//! to stop it, remove unfinished files, exit 130. Commands that do not call
//! [`watch`] are simply ended by the signal.

use crate::mode::Mode;
use crate::render::Renderer;
use koval_client::error::{ErrorCode, KovalError};
use koval_client::text;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Set by the signal handler.
static PENDING: AtomicBool = AtomicBool::new(false);

struct State {
    error: Option<KovalError>,
    /// Unfinished files and directories of this process.
    unfinished: Vec<PathBuf>,
}

static STATE: Mutex<State> = Mutex::new(State { error: None, unfinished: Vec::new() });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// While held, a Ctrl+C waits: it neither removes files nor ends the process.
pub struct Hold(#[allow(dead_code)] MutexGuard<'static, State>);

pub fn hold() -> Hold {
    Hold(state())
}

/// Stops the calling thread for good if Ctrl+C came: the thread that answers
/// it ends the process. Not to be called while holding [`hold`].
pub fn checkpoint() {
    while PENDING.load(Ordering::SeqCst) {
        std::thread::park();
    }
}

/// The message while a build or its log is waited for.
pub fn waiting(named: crate::Named) -> KovalError {
    let job = named.id;
    KovalError::new(ErrorCode::Interrupted, text!("interrupted; job {job} goes on on the server", job))
        .with_hint(text!("To cancel it: koval job cancel {job}. To follow it again: koval job log {job} --follow", job = named.typed()))
}

/// The message during a download.
pub fn downloading(named: crate::Named) -> KovalError {
    let job = named.id;
    KovalError::new(ErrorCode::Interrupted, text!("interrupted; the download of job {job} is not complete", job))
        .with_hint(text!("Download again with: koval job download {job}", job = named.typed()))
}

/// A path to remove if Ctrl+C comes before it is complete.
pub fn unfinished(path: PathBuf) {
    state().unfinished.push(path);
}

pub fn remove(path: &std::path::Path) {
    let _ = match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(_) => Ok(()),
    };
}

/// From now on Ctrl+C ends the process with `error`. Calling again only
/// changes the message.
pub fn watch(mode: Mode, error: KovalError) {
    state().error = Some(error);
    unix::install(mode);
}

fn end(mode: Mode) -> ! {
    let state = state();
    for p in &state.unfinished {
        remove(p);
    }
    if let Some(e) = &state.error {
        if !mode.json {
            eprintln!();
        }
        Renderer { mode }.emit_error(e);
    }
    std::process::exit(koval_client::ExitCode::Interrupted.code());
}

#[cfg(unix)]
mod unix {
    use super::{Mode, PENDING};
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::Once;

    /// Write end of the pipe the handler reports through.
    static PIPE: AtomicI32 = AtomicI32::new(-1);

    extern "C" fn on_sigint(_: libc::c_int) {
        PENDING.store(true, Ordering::SeqCst);
        let byte = 1u8;
        // SAFETY: write(2) is async-signal-safe; the descriptor stays open.
        unsafe { libc::write(PIPE.load(Ordering::SeqCst), std::ptr::addr_of!(byte).cast(), 1) };
    }

    pub fn install(mode: Mode) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let mut fds = [0 as libc::c_int; 2];
            // SAFETY: fds has room for the two descriptors.
            if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
                return;
            }
            PIPE.store(fds[1], Ordering::SeqCst);
            std::thread::spawn(move || {
                let mut byte = 0u8;
                loop {
                    // SAFETY: reads at most one byte into `byte`.
                    let n = unsafe { libc::read(fds[0], std::ptr::addr_of_mut!(byte).cast(), 1) };
                    if n == 1 {
                        super::end(mode);
                    }
                    if n == 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                        return;
                    }
                }
            });
            let handler = on_sigint as extern "C" fn(libc::c_int) as libc::sighandler_t;
            // SAFETY: the handler only calls write(2). A signal that the
            // parent ignores (a background job) stays ignored.
            unsafe {
                if libc::signal(libc::SIGINT, handler) == libc::SIG_IGN {
                    libc::signal(libc::SIGINT, libc::SIG_IGN);
                }
            }
        });
    }
}

#[cfg(not(unix))]
mod unix {
    pub fn install(_: super::Mode) {
        let _ = super::end;
    }
}
