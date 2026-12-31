//! Single-instance Unix domain socket IPC so re-launching AI Memory Cleaner
//! from the Zorin Start Menu raises the existing window instead of spawning duplicates.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcCommand {
    ShowFull,
    ShowMini,
    ToggleTrayNoop,
}

pub fn socket_path() -> PathBuf {
    let base = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
    let uid = unsafe { libc::getuid() };
    PathBuf::from(base).join(format!("ai-memory-cleaner-{uid}.sock"))
}

/// If an instance is already running, notify it and return true so the new process can exit.
pub fn try_activate_existing(cmd: &str) -> bool {
    let path = socket_path();
    if !path.exists() {
        return false;
    }
    match UnixStream::connect(&path) {
        Ok(mut stream) => {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
            let _ = stream.write_all(cmd.as_bytes());
            let _ = stream.flush();
            true
        }
        Err(_) => {
            // Stale socket left over from a killed instance
            let _ = fs::remove_file(&path);
            false
        }
    }
}

/// Bind single-instance listener socket and forward activation commands to the GTK loop.
pub fn start_listener(tx: Sender<IpcCommand>) -> Option<PathBuf> {
    let path = socket_path();
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path).ok()?;
    let sock_for_thread = path.clone();

    thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut stream) = conn else {
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
            let mut buf = [0u8; 64];
            if let Ok(n) = stream.read(&mut buf) {
                let msg = String::from_utf8_lossy(&buf[..n]).trim().to_string();
                let cmd = match msg.as_str() {
                    "mini" => IpcCommand::ShowMini,
                    "tray" => IpcCommand::ToggleTrayNoop,
                    _ => IpcCommand::ShowFull,
                };
                if tx.send(cmd).is_err() {
                    break;
                }
            }
        }
        let _ = fs::remove_file(&sock_for_thread);
    });

    Some(path)
}

pub fn cleanup_socket(path: Option<&PathBuf>) {
    if let Some(p) = path {
        let _ = fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn test_single_instance_socket_roundtrip() {
        let sock = std::env::temp_dir().join(format!("amc_ipc_test_{}.sock", std::process::id()));
        let _ = fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();
        let (tx, rx) = mpsc::channel();

        let sock_bg = sock.clone();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 32];
                if let Ok(n) = stream.read(&mut buf) {
                    let _ = tx.send(String::from_utf8_lossy(&buf[..n]).trim().to_string());
                }
            }
            let _ = fs::remove_file(&sock_bg);
        });

        let mut client = UnixStream::connect(&sock).unwrap();
        client.write_all(b"mini").unwrap();
        let got = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(got, "mini");
    }
}
