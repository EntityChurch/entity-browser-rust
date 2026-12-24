//! **A slow link, for a test**: every byte held a fixed time each way (`B-426`, 12-21 (g)). Shared by
//! `terminal_echo_latency` and the browser rig `a_browser_types_into_b` by `#[path]`.

use std::time::{Duration, Instant};

/// ⭐ **A link that holds every byte `one_way` before passing it on**, both directions, in order: what a
/// slow network does to a TCP stream, minus loss. Threads, so it shares nothing with the runtime it
/// measures. Listens on `bind` and answers the address it got, to dial in place of `upstream`.
pub fn slow_link(bind: &str, upstream: std::net::SocketAddr, one_way: Duration) -> std::net::SocketAddr {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    fn pipe(mut from: TcpStream, mut to: TcpStream, one_way: Duration) {
        let (tx, rx) = std::sync::mpsc::channel::<(Instant, Vec<u8>)>();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            while let Ok(n) = from.read(&mut buf) {
                if n == 0 || tx.send((Instant::now() + one_way, buf[..n].to_vec())).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            for (due, bytes) in rx {
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                if to.write_all(&bytes).is_err() {
                    break;
                }
            }
            let _ = to.shutdown(std::net::Shutdown::Write);
        });
    }
    let listener = TcpListener::bind(bind).expect("a port for the link");
    let at = listener.local_addr().expect("its address");
    std::thread::spawn(move || {
        for near in listener.incoming().flatten() {
            let Ok(far) = TcpStream::connect(upstream) else { continue };
            let _ = (near.set_nodelay(true), far.set_nodelay(true));
            pipe(near.try_clone().expect("clone"), far.try_clone().expect("clone"), one_way);
            pipe(far, near, one_way);
        }
    });
    at
}

