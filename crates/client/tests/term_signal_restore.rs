//! Real PTY subprocess tests verifying that `c2ly-client term` restores local `termios`
//! settings cleanly on SIGHUP, SIGTERM, SIGQUIT, and SIGINT.

#![cfg(unix)]

use base64::Engine;
use c2ly_protocol::transport::{mux, recv_json};
use c2ly_protocol::{ClientMsg, ServerMsg, PLANE_CONTROL};
use serde_json::json;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;

async fn start_mock_term_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let Ok(ws) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                let (tx, mut control, _device) = mux(ws);
                // 1. Hello -> Welcome
                let Ok(ClientMsg::Hello { .. }) = recv_json::<ClientMsg>(&mut control).await else {
                    return;
                };
                let _ = tx
                    .send_json(
                        PLANE_CONTROL,
                        &ServerMsg::Welcome {
                            proto: c2ly_protocol::PROTOCOL_VERSION,
                            server: "mock-r53".into(),
                            session_id: "s1".into(),
                            member: Some("alice".into()),
                            zip: false,
                            cert: None,
                            proof: None,
                            stops: false,
                        },
                    )
                    .await;
                // 2. Handle TermList and TermOpen -> emit term_opened + "READY"
                while let Ok(msg) = recv_json::<ClientMsg>(&mut control).await {
                    match msg {
                        ClientMsg::TermList => {
                            let _ = tx
                                .send_json(
                                    PLANE_CONTROL,
                                    &ServerMsg::ChatEvent {
                                        session: String::new(),
                                        kind: "term_list".into(),
                                        text: json!({ "terms": [] }).to_string(),
                                        turn: None,
                                    },
                                )
                                .await;
                        }
                        ClientMsg::TermOpen { id, .. } => {
                            let _ = tx
                                .send_json(
                                    PLANE_CONTROL,
                                    &ServerMsg::ChatEvent {
                                        session: String::new(),
                                        kind: "term_opened".into(),
                                        text: json!({ "id": id, "term": "t-r53", "session": "" }).to_string(),
                                        turn: None,
                                    },
                                )
                                .await;
                            let _ = tx
                                .send_json(
                                    PLANE_CONTROL,
                                    &ServerMsg::ChatEvent {
                                        session: String::new(),
                                        kind: "term_out".into(),
                                        text: json!({
                                            "term": "t-r53",
                                            "data": base64::engine::general_purpose::STANDARD.encode(b"READY\r\n"),
                                        })
                                        .to_string(),
                                        turn: None,
                                    },
                                )
                                .await;
                        }
                        _ => {}
                    }
                }
            });
        }
    });
    format!("ws://{addr}")
}

fn tcgetattr(fd: libc::c_int) -> libc::termios {
    // SAFETY: `termios` is POD and initialized by `tcgetattr`.
    let mut t = unsafe { std::mem::zeroed::<libc::termios>() };
    assert_eq!(
        unsafe { libc::tcgetattr(fd, &mut t) },
        0,
        "tcgetattr failed: {}",
        std::io::Error::last_os_error()
    );
    t
}

#[tokio::test]
async fn pty_subprocess_restores_termios_on_hup_term_quit_and_int() {
    let url = start_mock_term_server().await;
    let bin = env!("CARGO_BIN_EXE_c2ly-client");

    struct DirGuard(std::path::PathBuf);
    impl Drop for DirGuard {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }
    let dir_guard = DirGuard(std::env::temp_dir().join(format!("c2-r53-sig-{}", std::process::id())));
    let dir = &dir_guard.0;
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let key_base = dir.join("comp.key");
    let cfg_path = dir.join("companion.json");

    let signals: &[(&str, libc::c_int)] = &[
        ("SIGHUP", libc::SIGHUP),
        ("SIGTERM", libc::SIGTERM),
        ("SIGQUIT", libc::SIGQUIT),
        ("SIGINT", libc::SIGINT),
    ];

    for (name, sig) in signals {
        // Create a real PTY pair.
        let (mut m_raw, mut s_raw) = (0, 0);
        assert_eq!(
            unsafe {
                libc::openpty(
                    &mut m_raw,
                    &mut s_raw,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            },
            0,
            "openpty failed"
        );
        let master = unsafe { OwnedFd::from_raw_fd(m_raw) };
        let slave = unsafe { OwnedFd::from_raw_fd(s_raw) };

        // Ensure canonical + echo + isig start enabled so raw-mode transition is observable.
        let mut before = tcgetattr(slave.as_raw_fd());
        before.c_lflag |= libc::ICANON | libc::ECHO | libc::ISIG;
        assert_eq!(
            unsafe { libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &before) },
            0
        );
        let before = tcgetattr(slave.as_raw_fd());
        assert_ne!(before.c_lflag & libc::ICANON, 0);
        assert_ne!(before.c_lflag & libc::ECHO, 0);

        // Set master non-blocking for polling output.
        unsafe {
            let flags = libc::fcntl(master.as_raw_fd(), libc::F_GETFL);
            libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
        }

        let stdin_fd = slave.try_clone().unwrap();
        let stdout_fd = slave.try_clone().unwrap();
        let stderr_fd = slave.try_clone().unwrap();

        let mut child = Command::new(bin)
            .args(["term", "--url", &url])
            .env("C2LY_KEY_FILE", &key_base)
            .env("C2LY_COMPANION_CONFIG", &cfg_path)
            .stdin(Stdio::from(stdin_fd))
            .stdout(Stdio::from(stdout_fd))
            .stderr(Stdio::from(stderr_fd))
            .spawn()
            .expect("spawn c2ly-client term");

        // Wait until child prints "READY" AND enters raw mode (ICANON & ECHO cleared).
        // Event-driven 20ms poll finishes in ~100ms normally; the ceiling tolerates cold
        // 40MB debug-binary paging / macOS syspolicyd hashing under full workspace test load.
        let deadline = Instant::now() + Duration::from_secs(150);
        let mut output = Vec::new();
        let mut entered_raw = false;
        let mut buf = [0u8; 512];
        while Instant::now() < deadline {
            let n = unsafe {
                libc::read(
                    master.as_raw_fd(),
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                )
            };
            if n > 0 {
                output.extend_from_slice(&buf[..n as usize]);
            }
            let cur = tcgetattr(slave.as_raw_fd());
            if output.windows(5).any(|w| w == b"READY")
                && (cur.c_lflag & (libc::ICANON | libc::ECHO)) == 0
            {
                entered_raw = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        if !entered_raw {
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "{name}: child did not enter raw mode before signal; output={:?}",
                String::from_utf8_lossy(&output)
            );
        }

        // Deliver the termination signal to the child process.
        assert_eq!(
            unsafe { libc::kill(child.id() as libc::pid_t, *sig) },
            0,
            "kill({name}) failed"
        );

        // Wait for child to restore termios and exit cleanly.
        let exit_deadline = Instant::now() + Duration::from_secs(15);
        let mut exited = false;
        while Instant::now() < exit_deadline {
            // Drain master so child's post-restore eprintln never blocks on full PTY buffer.
            let _ = unsafe {
                libc::read(
                    master.as_raw_fd(),
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                )
            };
            if matches!(child.try_wait(), Ok(Some(_))) {
                exited = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        if !exited {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{name}: child did not exit within 15s");
        }
        let _ = child.wait();

        // Assert termios is 100% restored to original `before` flags!
        let after = tcgetattr(slave.as_raw_fd());
        assert_eq!(
            after.c_lflag, before.c_lflag,
            "{name}: c_lflag not restored (ICANON/ECHO/ISIG leaked!)"
        );
        assert_eq!(after.c_iflag, before.c_iflag, "{name}: c_iflag not restored");
        assert_eq!(after.c_oflag, before.c_oflag, "{name}: c_oflag not restored");
        assert_eq!(after.c_cflag, before.c_cflag, "{name}: c_cflag not restored");
    }
}
