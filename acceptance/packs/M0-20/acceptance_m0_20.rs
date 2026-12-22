//! Acceptance tests for M0-20: `vocuc healthcheck`, the health check of the API container.
//! Written by the chief engineer (ADR-048). PROTECTED: a module branch must not change it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Output};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

mod healthcheck {
    use super::*;

    /// Runs the check against a port, with no other setting.
    fn check(port: u16) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vocuc"))
            .arg("healthcheck")
            .env_clear()
            .env("VOCUC_BIND", format!("0.0.0.0:{port}"))
            .output()
            .expect("run vocuc healthcheck")
    }

    /// Answers one request; the request text is sent to the returned channel.
    fn server(answer: impl FnOnce(TcpStream) + Send + 'static) -> (u16, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sender, requests) = channel();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0; 1];
            while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                request.push(byte[0]);
            }
            let _ = sender.send(String::from_utf8_lossy(&request).into_owned());
            answer(stream);
        });
        (port, requests)
    }

    fn respond(status: &'static str, body: &'static str) -> (u16, Receiver<String>) {
        server(move |mut stream| {
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
        })
    }

    #[test]
    fn ready_is_zero() {
        let (port, requests) = respond("200 OK", "{\"status\":\"ok\"}");
        let out = check(port);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
        let request = requests.recv().unwrap();
        assert!(request.starts_with("GET /ready HTTP/1."), "{request}");
        assert!(
            request.to_ascii_lowercase().contains("\r\nhost:"),
            "{request}"
        );
    }

    #[test]
    fn slow_status_line_is_read_whole() {
        let (port, _requests) = server(|mut stream| {
            stream.set_nodelay(true).unwrap();
            for part in ["HT", "TP/1.1 2", "00 OK\r\ncontent-length: 0\r\n\r\n"] {
                let _ = stream.write_all(part.as_bytes());
                thread::sleep(Duration::from_millis(100)); // pack-lint: allow-sleep sends the answer in pieces
            }
        });
        assert_eq!(check(port).status.code(), Some(0));
    }

    #[test]
    fn not_ready_is_one() {
        for (status, body) in [
            ("503 Service Unavailable", "HTTP/1.1 200 OK"),
            ("500 Internal Server Error", ""),
            ("204 No Content", ""),
            ("404 Not Found", "200"),
        ] {
            let (port, _requests) = respond(status, body);
            let out = check(port);
            assert_eq!(out.status.code(), Some(1), "{status}: {out:?}");
            assert_eq!(
                String::from_utf8_lossy(&out.stderr).trim().lines().count(),
                1,
                "{status}"
            );
        }
    }

    #[test]
    fn nothing_listening_is_one() {
        let free = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let out = check(free);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr).trim().lines().count(),
            1
        );
    }

    #[test]
    fn hanging_server_is_one_within_the_limit() {
        // One server never answers; the other sends a byte at a time, for ever.
        let (silent, _keep) = server(|stream| {
            thread::sleep(Duration::from_secs(20)); // pack-lint: allow-sleep a server that never answers
            drop(stream);
        });
        let (trickle, _keep_too) = server(|mut stream| {
            while stream.write_all(b"H").is_ok() {
                thread::sleep(Duration::from_millis(200)); // pack-lint: allow-sleep sends for ever
            }
        });
        for port in [silent, trickle] {
            let started = Instant::now();
            let out = check(port);
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert!(started.elapsed() > Duration::from_secs(2), "waits a little");
            assert!(started.elapsed() < Duration::from_secs(5), "3 s in total");
        }
    }
}
