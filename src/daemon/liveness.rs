//! Drop sessions that Antigravity CLI is no longer running.
//!
//! While an `agy` session is open, `agy` holds an exclusive `FLOCK` write lock on
//! `~/.gemini/antigravity-cli/presence/<conversationId>.lock`. Because the kernel
//! automatically releases `flock` when a process exits or crashes, a non-blocking
//! `File::try_lock()` probe gives crash-proof liveness with zero external crates.

use super::state::State;
use std::fs::{File, TryLockError};
use std::io;
use std::path::Path;

/// How often the daemon probes `presence/<id>.lock`.
pub const INTERVAL_MS: u64 = 15_000;
/// Grace period for sessions whose lock file has not appeared yet (or test fixtures).
pub const GRACE_MS: u64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockProbe {
    /// Lock file exists and is currently held by `agy`.
    Alive,
    /// Lock file exists and is unlocked (`agy` exited).
    Dead,
    /// Lock file does not exist or could not be probed.
    Missing,
}

/// Non-blocking probe of `~/.gemini/antigravity-cli/presence/<id>.lock`.
/// Uses `O_RDONLY` + `try_lock()` (Linux `flock(2)` works on read-only descriptors
/// and never modifies file mtime or creates stray files).
pub fn probe_lock(agy_home: &Path, id: &str) -> LockProbe {
    if id.is_empty() || id.contains(['/', '\\']) {
        return LockProbe::Missing;
    }
    let path = agy_home.join("presence").join(format!("{id}.lock"));
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return LockProbe::Missing,
        Err(_) => return LockProbe::Missing,
    };
    match file.try_lock() {
        Err(TryLockError::WouldBlock) => LockProbe::Alive,
        Ok(()) => {
            let _ = file.unlock();
            LockProbe::Dead
        }
        Err(_) => LockProbe::Missing,
    }
}

/// Reconciles tracked sessions against AGY's presence lock files.
/// - `Alive`: refreshes `alive_ms` so idle open sessions never time out via `STALE_SESSION_MS`.
/// - `Dead`: drops the session immediately.
/// - `Missing`: keeps the session for `GRACE_MS` after its last event.
pub fn reconcile(state: &mut State, agy_home: &Path, now_ms: u64) -> usize {
    let before = state.sessions.len();
    state
        .sessions
        .retain(|id, session| match probe_lock(agy_home, id) {
            LockProbe::Alive => {
                session.alive_ms = Some(now_ms);
                true
            }
            LockProbe::Dead => false,
            LockProbe::Missing => now_ms.saturating_sub(session.last_event_ms) < GRACE_MS,
        });
    before - state.sessions.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    fn add_session(st: &mut State, id: &str, now: u64) {
        st.apply(
            &json!({"hookEventName": "SessionStart", "conversationId": id, "cwd": "/p/proj"}),
            now,
        );
    }

    #[test]
    fn probes_locked_unlocked_and_missing_files() {
        let dir = std::env::temp_dir().join(format!("agy-rpc-liveness-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let presence = dir.join("presence");
        fs::create_dir_all(&presence).unwrap();

        // Unlocked file -> Dead
        let dead_path = presence.join("dead.lock");
        fs::write(&dead_path, "").unwrap();
        assert_eq!(probe_lock(&dir, "dead"), LockProbe::Dead);

        // Held exclusive flock -> Alive
        let live_path = presence.join("live.lock");
        let holder = File::create(&live_path).unwrap();
        holder.try_lock().unwrap();
        assert_eq!(probe_lock(&dir, "live"), LockProbe::Alive);

        // Missing file -> Missing
        assert_eq!(probe_lock(&dir, "missing"), LockProbe::Missing);

        // Reconcile drops dead, keeps live, keeps missing only during grace.
        let mut st = State::new(&dir);
        add_session(&mut st, "live", 1_000);
        add_session(&mut st, "dead", 1_000);
        add_session(&mut st, "missing", 1_000);

        let dropped = reconcile(&mut st, &dir, 1_000);
        assert_eq!(dropped, 1);
        assert!(st.sessions.contains_key("live"));
        assert!(!st.sessions.contains_key("dead"));
        assert!(st.sessions.contains_key("missing"));

        let dropped = reconcile(&mut st, &dir, 1_000 + GRACE_MS);
        assert_eq!(dropped, 1);
        assert!(st.sessions.contains_key("live"));
        assert!(!st.sessions.contains_key("missing"));

        // Release the lock -> live session is dropped on next reconcile.
        drop(holder);
        let dropped = reconcile(&mut st, &dir, 1_000 + GRACE_MS + 1_000);
        assert_eq!(dropped, 1);
        assert!(st.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn idle_but_alive_session_outlives_stale_backstop() {
        use crate::daemon::state::STALE_SESSION_MS;
        let dir = std::env::temp_dir().join(format!("agy-rpc-alive-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let presence = dir.join("presence");
        fs::create_dir_all(&presence).unwrap();
        let holder = File::create(presence.join("idle.lock")).unwrap();
        holder.try_lock().unwrap();

        let mut st = State::new(&dir);
        add_session(&mut st, "idle", 1_000);
        add_session(&mut st, "gone", 1_000);
        let mut now = 1_000;
        while now < 1_000 + 2 * STALE_SESSION_MS {
            now += INTERVAL_MS;
            reconcile(&mut st, &dir, now);
            st.tick(now);
        }
        assert!(st.sessions.contains_key("idle"));
        assert!(!st.sessions.contains_key("gone"));

        drop(holder);
        let _ = fs::remove_dir_all(&dir);
    }
}
