#[cfg(feature = "http1")]
use crate::server::protocol::http1::Http1Config;
#[cfg(feature = "http2")]
use crate::server::protocol::http2::{Http2Config, Http2FlowControl, Http2KeepAlive};

/// The whole struct, so a field added or changed without a decision here
/// fails rather than going unchecked.
#[cfg(feature = "http1")]
#[test]
fn http1_defaults_are_owned_by_kynos() {
    assert_eq!(
        Http1Config::default(),
        Http1Config {
            keep_alive: true,
            header_read_timeout: Some(std::time::Duration::from_secs(30)),
            max_headers: 100,
            max_buffer_size: 417_792,
        }
    );
}

/// The whole struct, for the reason the HTTP/1 case gives.
#[cfg(feature = "http2")]
#[test]
fn http2_defaults_are_owned_by_kynos() {
    assert_eq!(
        Http2Config::default(),
        Http2Config {
            max_concurrent_streams: 200,
            flow_control: Http2FlowControl::Fixed {
                initial_stream_window_size: 1024 * 1024,
                initial_connection_window_size: 1024 * 1024,
            },
            keep_alive: Some(Http2KeepAlive {
                interval: std::time::Duration::from_secs(30),
                timeout: std::time::Duration::from_secs(20),
            }),
            idle_timeout: Some(std::time::Duration::from_secs(30)),
            max_header_list_size: 16 * 1024,
            max_send_buffer_size: 400 * 1024,
            max_pending_accept_reset_streams: 20,
            max_local_error_reset_streams: 1024,
        }
    );
}

/// Every setter writes its own field and no other: each value differs from
/// its default, and the whole struct is compared.
#[cfg(feature = "http1")]
#[test]
fn http1_setters_write_their_own_fields() {
    use std::time::Duration;

    let http1 = Http1Config::default()
        .keep_alive(false)
        .header_read_timeout(Some(Duration::from_secs(5)))
        .max_headers(64)
        .max_buffer_size(65_536);
    assert_eq!(
        http1,
        Http1Config {
            keep_alive: false,
            header_read_timeout: Some(Duration::from_secs(5)),
            max_headers: 64,
            max_buffer_size: 65_536,
        }
    );
}

/// Every setter writes its own field and no other: each value differs from
/// its default, and the whole struct is compared.
#[cfg(feature = "http2")]
#[test]
fn http2_setters_write_their_own_fields() {
    use std::time::Duration;

    let keep_alive = Http2KeepAlive::new(Duration::from_secs(7), Duration::from_secs(3));
    let http2 = Http2Config::default()
        .max_concurrent_streams(64)
        .flow_control(Http2FlowControl::Adaptive)
        .keep_alive(Some(keep_alive))
        .idle_timeout(Some(Duration::from_secs(9)))
        .max_header_list_size(8 * 1024)
        .max_send_buffer_size(128 * 1024)
        .max_pending_accept_reset_streams(5)
        .max_local_error_reset_streams(256);
    assert_eq!(
        http2,
        Http2Config {
            max_concurrent_streams: 64,
            flow_control: Http2FlowControl::Adaptive,
            keep_alive: Some(keep_alive),
            idle_timeout: Some(Duration::from_secs(9)),
            max_header_list_size: 8 * 1024,
            max_send_buffer_size: 128 * 1024,
            max_pending_accept_reset_streams: 5,
            max_local_error_reset_streams: 256,
        }
    );
}

/// The whole retry schedule: the wait doubles from 10 ms to a one-second cap,
/// and a listener never gives up on a failure waiting can clear.
#[test]
fn a_failing_accept_backs_off_by_doubling_to_a_cap_and_never_gives_up() {
    use std::{io, time::Duration};

    use crate::server::accept::{AcceptBackoff, AcceptRetry};

    let error = io::Error::other("accept failed");
    let mut backoff = AcceptBackoff::default();
    let schedule = (0..10).map(|_| backoff.fail(&error)).collect::<Vec<_>>();

    assert_eq!(
        schedule,
        [10, 20, 40, 80, 160, 320, 640, 1000, 1000, 1000]
            .map(|millis| AcceptRetry::After(Duration::from_millis(millis)))
    );
}

/// Running out of file descriptors, for the process (EMFILE) or the system
/// (ENFILE), is not a listener failure: a client holding enough idle
/// connections open must not stop the server. Both numbers are the same on
/// every Unix.
#[cfg(unix)]
#[test]
fn running_out_of_file_descriptors_never_ends_the_listener() {
    use std::{io, time::Duration};

    use crate::server::accept::{AcceptBackoff, AcceptRetry};

    for (name, errno) in [("EMFILE", 24), ("ENFILE", 23)] {
        let error = io::Error::from_raw_os_error(errno);
        let mut backoff = AcceptBackoff::default();
        let last = (0..100).map(|_| backoff.fail(&error)).last();

        assert_eq!(
            last,
            Some(AcceptRetry::After(Duration::from_secs(1))),
            "{name}"
        );
    }
}

/// A listener that is no longer listening cannot be waited back into
/// service, so the first such failure ends it.
#[test]
fn a_listener_that_is_not_listening_ends_at_once() {
    use std::io;

    use crate::server::accept::{AcceptBackoff, AcceptRetry};

    let error = io::Error::from(io::ErrorKind::InvalidInput);

    assert_eq!(AcceptBackoff::default().fail(&error), AcceptRetry::Never);
}

/// A failure that belonged to one queued connection retries at once and does
/// not advance the schedule.
#[test]
fn a_failure_of_one_queued_connection_retries_at_once() {
    use std::{io, time::Duration};

    use crate::server::accept::{AcceptBackoff, AcceptRetry};

    let mut backoff = AcceptBackoff::default();
    for kind in [
        io::ErrorKind::Interrupted,
        io::ErrorKind::ConnectionAborted,
        io::ErrorKind::ConnectionReset,
    ] {
        assert_eq!(
            backoff.fail(&io::Error::from(kind)),
            AcceptRetry::Now,
            "{kind:?}"
        );
    }

    assert_eq!(
        backoff.fail(&io::Error::other("accept failed")),
        AcceptRetry::After(Duration::from_millis(10))
    );
}

/// Linux's accept(2) reports a network error of the dequeued connection and
/// says to retry it like EAGAIN, so it retries at once.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn a_network_error_of_one_queued_connection_retries_at_once() {
    use std::{io, time::Duration};

    use crate::server::accept::{AcceptBackoff, AcceptRetry};

    let mut backoff = AcceptBackoff::default();
    for kind in [
        io::ErrorKind::NetworkDown,
        io::ErrorKind::NetworkUnreachable,
        io::ErrorKind::HostUnreachable,
    ] {
        assert_eq!(
            backoff.fail(&io::Error::from(kind)),
            AcceptRetry::Now,
            "{kind:?}"
        );
    }

    assert_eq!(
        backoff.fail(&io::Error::other("accept failed")),
        AcceptRetry::After(Duration::from_millis(10))
    );
}

/// Elsewhere a network error from accept is the listener's: Windows reports
/// `WSAENETDOWN` when the network subsystem has failed. Retrying it at once
/// would spin the accept loop, so it waits like any other failure.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
#[test]
fn a_network_error_of_the_listener_waits() {
    use std::{io, time::Duration};

    use crate::server::accept::{AcceptBackoff, AcceptRetry};

    let mut backoff = AcceptBackoff::default();
    for (kind, millis) in [
        (io::ErrorKind::NetworkDown, 10),
        (io::ErrorKind::NetworkUnreachable, 20),
        (io::ErrorKind::HostUnreachable, 40),
    ] {
        assert_eq!(
            backoff.fail(&io::Error::from(kind)),
            AcceptRetry::After(Duration::from_millis(millis)),
            "{kind:?}"
        );
    }
}

/// A successful accept starts the schedule over, so the next failure waits
/// 10 ms again.
#[test]
fn a_successful_accept_restarts_the_backoff() {
    use std::{io, time::Duration};

    use crate::server::accept::{AcceptBackoff, AcceptRetry};

    let error = io::Error::other("accept failed");
    let mut backoff = AcceptBackoff::default();
    backoff.fail(&error);
    backoff.fail(&error);
    backoff.succeed();

    assert_eq!(
        backoff.fail(&error),
        AcceptRetry::After(Duration::from_millis(10))
    );
}

#[test]
fn tcp_keepalive_defaults_are_owned_by_kynos() {
    use std::time::Duration;

    use crate::server::tcp::TcpKeepAlive;

    let keepalive = TcpKeepAlive::default();
    assert_eq!(keepalive.idle, Duration::from_secs(60));
    assert_eq!(keepalive.interval, Duration::from_secs(15));
    assert_eq!(
        keepalive.user_timeout,
        Some(keepalive.idle + 9 * keepalive.interval),
        "a peer lost mid-response is released within the idle bound"
    );
    assert_eq!(
        crate::server::Server::new(test_service()).tcp_keepalive,
        Some(keepalive),
        "a server keeps accepted sockets alive unless told not to"
    );
}

/// A keepalive the kernel would refuse is refused before a socket is bound.
///
/// Both ends matter for the same reason. Half a second reaches the socket
/// option as zero, and an hour past Linux's 32767-second ceiling is over it;
/// either way Linux rejects the time only after enabling `SO_KEEPALIVE`, which
/// leaves the socket probing at the system's two-hour default instead.
#[test]
fn a_tcp_keepalive_the_kernel_would_refuse_is_refused() {
    use std::time::Duration;

    use crate::server::{
        error::ServerError,
        tcp::{TcpKeepAlive, validate_tcp_keepalive},
    };

    for keepalive in [
        TcpKeepAlive::default().idle(Duration::ZERO),
        TcpKeepAlive::default().interval(Duration::ZERO),
        TcpKeepAlive::default().idle(Duration::from_millis(500)),
        TcpKeepAlive::default().interval(Duration::from_millis(999)),
        TcpKeepAlive::default().idle(Duration::from_secs(32_768)),
        TcpKeepAlive::default().interval(Duration::from_secs(32_768)),
    ] {
        assert!(
            matches!(
                validate_tcp_keepalive(Some(keepalive)),
                Err(ServerError::InvalidConfiguration(
                    "TCP keepalive durations must be between 1 and 32767 seconds"
                ))
            ),
            "{keepalive:?} must be refused"
        );
    }
    validate_tcp_keepalive(None).expect("no keepalive is a configuration");
    for bound in [1, 32_767] {
        validate_tcp_keepalive(Some(
            TcpKeepAlive::default()
                .idle(Duration::from_secs(bound))
                .interval(Duration::from_secs(bound)),
        ))
        .expect("both bounds are accepted");
    }
}

/// A user timeout the kernel would refuse or read as its default is refused.
///
/// Under a millisecond reaches `TCP_USER_TIMEOUT` as zero, which the kernel
/// reads as "use the system default", and past `i32::MAX` milliseconds the
/// kernel reads it as negative and refuses it; either way the socket would be
/// served without the bound it was configured with.
#[test]
fn a_tcp_user_timeout_the_kernel_would_not_honor_is_refused() {
    use std::time::Duration;

    use crate::server::{
        error::ServerError,
        tcp::{TcpKeepAlive, validate_tcp_keepalive},
    };

    for timeout in [
        Duration::ZERO,
        Duration::from_micros(999),
        Duration::from_millis(2_147_483_648),
    ] {
        assert!(
            matches!(
                validate_tcp_keepalive(Some(TcpKeepAlive::default().user_timeout(Some(timeout)))),
                Err(ServerError::InvalidConfiguration(
                    "TCP user_timeout must be between 1 and 2147483647 milliseconds"
                ))
            ),
            "{timeout:?} must be refused"
        );
    }
    for timeout in [
        None,
        Some(Duration::from_millis(1)),
        Some(Duration::from_millis(2_147_483_647)),
    ] {
        validate_tcp_keepalive(Some(TcpKeepAlive::default().user_timeout(timeout)))
            .expect("both bounds, and no user timeout, are accepted");
    }
}

/// `prepare` refuses what the validator refuses, rather than binding with it.
#[tokio::test]
async fn prepare_refuses_a_tcp_keepalive_the_kernel_would_refuse() {
    use std::time::Duration;

    use crate::server::tcp::TcpKeepAlive;

    let error = crate::server::Server::new(test_service())
        .tcp_keepalive(Some(TcpKeepAlive::default().idle(Duration::ZERO)))
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect_err("a refused keepalive prevents preparation");
    assert!(matches!(
        error,
        crate::Error::Server(crate::server::error::ServerError::InvalidConfiguration(
            "TCP keepalive durations must be between 1 and 32767 seconds"
        ))
    ));
}

/// Accepts one loopback connection and applies `options` to it, as the accept
/// loop does, returning the server's side for inspection.
async fn accepted_with(
    options: &crate::server::tcp::SocketOptions,
) -> (tokio::net::TcpStream, tokio::net::TcpStream) {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("loopback listener binds");
    let local_addr = listener.local_addr().expect("listener has an address");
    let client = tokio::net::TcpStream::connect(local_addr)
        .await
        .expect("client connects");
    let (accepted, peer_addr) = listener.accept().await.expect("server accepts");
    options.apply(&accepted, local_addr, peer_addr);
    (accepted, client)
}

/// What the accept loop sets is what the kernel holds for the socket.
///
/// Read back through the socket rather than through Kynos's own value, because
/// the value is not the claim: a keepalive computed and never set would satisfy
/// an assertion on it. Linux only, because reading the idle time and interval
/// back is not portable, and CI's runner is Linux.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_accepted_socket_carries_the_configured_keepalive() {
    use std::time::Duration;

    use crate::server::tcp::{SocketOptions, TcpKeepAlive};

    let keepalive = TcpKeepAlive::default()
        .idle(Duration::from_secs(42))
        .interval(Duration::from_secs(7))
        .user_timeout(Some(Duration::from_millis(12_345)));
    let (accepted, _client) = accepted_with(&SocketOptions::new(Some(keepalive))).await;
    let socket = socket2::SockRef::from(&accepted);

    assert!(socket.keepalive().expect("SO_KEEPALIVE reads"));
    assert_eq!(
        socket.tcp_keepalive_time().expect("TCP_KEEPIDLE reads"),
        Duration::from_secs(42)
    );
    assert_eq!(
        socket
            .tcp_keepalive_interval()
            .expect("TCP_KEEPINTVL reads"),
        Duration::from_secs(7)
    );
    assert_eq!(
        socket.tcp_user_timeout().expect("TCP_USER_TIMEOUT reads"),
        Some(Duration::from_millis(12_345))
    );
    assert!(accepted.nodelay().expect("TCP_NODELAY reads"));
}

/// A keepalive without a user timeout leaves the kernel's default, which reads
/// back as none set.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn no_user_timeout_leaves_the_kernel_default() {
    use crate::server::tcp::{SocketOptions, TcpKeepAlive};

    for keepalive in [Some(TcpKeepAlive::default().user_timeout(None)), None] {
        let (accepted, _client) = accepted_with(&SocketOptions::new(keepalive)).await;
        assert_eq!(
            socket2::SockRef::from(&accepted)
                .tcp_user_timeout()
                .expect("TCP_USER_TIMEOUT reads"),
            None,
            "keepalive {keepalive:?}"
        );
    }
}

/// The kernel's timer for the server's end of a loopback connection, read from
/// `/proc/net/tcp`: `2` is the keepalive timer, and it runs only on a socket
/// with `SO_KEEPALIVE` set and nothing awaiting acknowledgement.
#[cfg(all(target_os = "linux", feature = "http1"))]
fn server_side_timer(server: std::net::SocketAddr, client: std::net::SocketAddr) -> Option<u8> {
    fn hex((ip, port): (std::net::Ipv4Addr, u16)) -> String {
        // The kernel prints the network-order address as a native word, so the
        // octets are read back in this host's byte order.
        format!("{:08X}:{port:04X}", u32::from_ne_bytes(ip.octets()))
    }
    let v4 = |address: std::net::SocketAddr| match address {
        std::net::SocketAddr::V4(address) => (*address.ip(), address.port()),
        std::net::SocketAddr::V6(_) => unreachable!("the test binds IPv4 loopback"),
    };
    let (local, remote) = (hex(v4(server)), hex(v4(client)));

    std::fs::read_to_string("/proc/net/tcp")
        .expect("/proc/net/tcp reads")
        .lines()
        .skip(1)
        .find_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            (fields[1] == local && fields[2] == remote)
                .then(|| fields[5].split(':').next()?.parse().ok())
                .flatten()
        })
}

/// What `Server::tcp_keepalive` configures reaches the socket the accept loop
/// accepted, through `prepare` and the loop rather than beside them.
///
/// The test above proves `SocketOptions::apply` sets what it is given; this one
/// is what fails if the loop stops calling it or `prepare` stops handing it the
/// configured value. The socket the server holds is not reachable from a test,
/// so the kernel is asked instead: its keepalive timer runs on the server's end
/// of the connection exactly when `SO_KEEPALIVE` is set there. Linux only, for
/// `/proc/net/tcp`.
#[cfg(all(target_os = "linux", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_accept_loop_sets_the_configured_keepalive_on_what_it_accepts() {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use crate::server::tcp::TcpKeepAlive;

    for (keepalive, expected) in [(Some(TcpKeepAlive::default()), 2), (None, 0)] {
        let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
        let bound = crate::server::Server::new(test_service())
            .tcp_keepalive(keepalive)
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
                let _ = shutdown_receiver.await;
            }))
            .prepare()
            .await
            .expect("loopback listener binds");
        let address = bound.local_addrs()[0];
        let server = tokio::spawn(bound.serve());

        // One exchange, so the server has certainly accepted and configured the
        // socket before the kernel is asked about it.
        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .expect("request writes");
        let mut response = [0_u8; 64];
        let read = stream.read(&mut response).await.expect("response reads");
        assert!(response[..read].starts_with(b"HTTP/1.1 200"));

        let client = stream.local_addr().expect("client has an address");
        // The response's retransmission timer holds the slot until the client's
        // acknowledgement lands, so wait for the socket to settle.
        let timer = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match server_side_timer(address, client) {
                    Some(timer) if timer != 1 => return timer,
                    _ => tokio::time::sleep(Duration::from_millis(10)).await,
                }
            }
        })
        .await
        .expect("the server's socket settles");
        assert_eq!(timer, expected, "keepalive {keepalive:?}");

        drop(stream);
        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }
}

#[tokio::test]
async fn no_keepalive_leaves_an_accepted_socket_without_one() {
    use crate::server::tcp::SocketOptions;

    let (accepted, _client) = accepted_with(&SocketOptions::new(None)).await;

    assert!(
        !socket2::SockRef::from(&accepted)
            .keepalive()
            .expect("SO_KEEPALIVE reads")
    );
    assert!(accepted.nodelay().expect("TCP_NODELAY reads"));
}

/// `accept.rs` clones the whole `TransportConfig` per accepted socket, so this
/// is a per-connection cost rather than a per-server one. Measured at 40 bytes
/// and rounded up to the next multiple of 64, since `docs/nfr.md#thresholds`
/// asks for a recorded measurement rather than a chosen number.
#[cfg(feature = "http1")]
#[test]
fn an_http1_config_is_cheap_to_copy_per_connection() {
    let http1 = size_of::<Http1Config>();

    assert!(
        http1 <= 64,
        "Http1Config grew to {http1} bytes from a measured 40; \
         it is copied once per accepted socket"
    );
}

/// The same, for the HTTP/2 half. Measured at 96 bytes, rounded up to 128.
///
/// `Http2FlowControl` and `Http2KeepAlive` get no ceiling of their own because
/// neither is ever held per connection on its own. This bound does not
/// substitute for one: 96 against 128 leaves 32 bytes of slack, so either could
/// grow by its own `Duration` before it fires.
#[cfg(feature = "http2")]
#[test]
fn an_http2_config_is_cheap_to_copy_per_connection() {
    let http2 = size_of::<Http2Config>();

    assert!(
        http2 <= 128,
        "Http2Config grew to {http2} bytes from a measured 96; \
         it is copied once per accepted socket"
    );
}

/// `TransportConfig` is the struct `accept.rs` actually clones per socket, which
/// is what makes the two ceilings above per-connection costs at all.
///
/// Measured at 200 bytes with every feature on, which is where it is widest --
/// it gains its TLS runtime there -- and rounded up to 256, so the ceiling holds
/// at every smaller feature set by construction. Ungated for that reason.
///
/// 256 is well under the smallest read/write buffer the configuration
/// configures, so describing a connection never costs more than serving one.
/// That relation is prose rather than an assertion: nothing can falsify it while
/// this ceiling holds, and `MIN_HTTP1_BUFFER_SIZE` is pinned by a `const`
/// assertion in `protocol.rs`. `docs/architecture.md` records it in
/// "Why hyper stays".
#[test]
fn a_transport_config_is_cheap_to_clone_per_connection() {
    let config = size_of::<super::TransportConfig>();

    assert!(
        config <= 256,
        "TransportConfig grew to {config} bytes from a measured 200; \
         it is cloned once per accepted socket"
    );
}

/// What `Server::new` starts from, read off the server it builds rather than
/// off the constants it was meant to read: the drain deadline its setter
/// documents, leaving a margin under a 30-second termination window, and the
/// connection cap `max_connections` documents, and the backlog
/// `listen_backlog` leaves to the kernel's ceiling.
#[test]
fn a_new_server_starts_from_its_documented_limits() {
    let server = crate::server::Server::new(test_service());

    assert_eq!(server.shutdown_timeout, std::time::Duration::from_secs(25));
    assert_eq!(server.max_connections.get(), 10_000);
    assert_eq!(server.listen_backlog.get(), u32::MAX);
    #[cfg(any(target_os = "linux", target_os = "android"))]
    assert_eq!(server.accept_shards.get(), 1);
}

#[tokio::test]
async fn prepare_requires_a_listener() {
    let service = test_service();
    let error = crate::server::Server::new(service)
        .prepare()
        .await
        .expect_err("a listener is required");
    assert!(matches!(
        error,
        crate::Error::Server(crate::server::error::ServerError::NoListeners)
    ));
}

#[tokio::test]
async fn prepare_exposes_operating_system_selected_ports() {
    let bound = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect("loopback listener binds");
    assert_eq!(bound.local_addrs().len(), 1);
    assert_ne!(bound.local_addrs()[0].port(), 0);
}

#[tokio::test]
async fn prepare_accepts_a_standard_library_listener() {
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("standard listener binds");
    let expected = listener.local_addr().expect("listener has an address");
    let bound = crate::server::Server::new(test_service())
        .listener(listener)
        .prepare()
        .await
        .expect("standard listener converts to Tokio ownership");
    assert_eq!(bound.local_addrs(), [expected]);
}

/// Anything that converts into the standard library's listener is taken, and a
/// blocking one is made nonblocking before the runtime polls it: a blocking
/// accept would stall the worker thread it ran on.
///
/// The flag belongs to the open file description, so a duplicate reads it.
#[cfg(unix)]
#[tokio::test]
async fn prepare_makes_a_converted_blocking_listener_nonblocking() {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None)
        .expect("socket opens");
    socket
        .bind(&std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0)).into())
        .expect("socket binds");
    socket.listen(16).expect("socket listens");
    let duplicate = socket.try_clone().expect("socket duplicates");
    assert!(!duplicate.nonblocking().expect("O_NONBLOCK reads"));
    let expected = socket
        .local_addr()
        .expect("socket has an address")
        .as_socket()
        .expect("an IPv4 socket has an IP address");

    let bound = crate::server::Server::new(test_service())
        .listener(socket)
        .prepare()
        .await
        .expect("a socket2 listener converts");
    assert_eq!(bound.local_addrs(), [expected]);
    assert!(duplicate.nonblocking().expect("O_NONBLOCK reads"));
}

/// An unsharded address is bound as before sharding existed: one socket, and
/// no `SO_REUSEPORT` for another socket to join it through.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[tokio::test]
async fn an_unsharded_address_is_one_socket_without_reuse_port() {
    let bound = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect("loopback listener binds");

    let [(listener, _)] = bound.listeners.as_slice() else {
        panic!("one socket: {:?}", bound.listeners);
    };
    assert!(
        !socket2::SockRef::from(listener)
            .reuse_port()
            .expect("SO_REUSEPORT reads")
    );
}

/// Each shard is a socket of its own with `SO_REUSEPORT`, on the one port the
/// first shard settled, and the address is listed once.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[tokio::test]
async fn accept_shards_bind_one_reuse_port_socket_each_on_one_port() {
    let bound = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .accept_shards(std::num::NonZeroUsize::new(3).expect("three is non-zero"))
        .prepare()
        .await
        .expect("loopback shards bind");

    let [address] = bound.local_addrs() else {
        panic!("one address: {:?}", bound.local_addrs());
    };
    assert_ne!(address.port(), 0);
    assert_eq!(bound.listeners.len(), 3);
    for (listener, local_addr) in &bound.listeners {
        assert_eq!(
            listener.local_addr().expect("a shard has an address"),
            *address
        );
        assert_eq!(local_addr, address);
        assert!(
            socket2::SockRef::from(listener)
                .reuse_port()
                .expect("SO_REUSEPORT reads")
        );
    }
}

/// A port a socket without `SO_REUSEPORT` holds cannot be shared, and the
/// failure names the address: sharding never joins a socket it did not bind.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[tokio::test]
async fn accept_shards_refuse_a_port_held_without_reuse_port() {
    let held = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("a plain listener binds");
    let address = held.local_addr().expect("listener has an address");

    let error = crate::server::Server::new(test_service())
        .bind(address)
        .accept_shards(std::num::NonZeroUsize::new(2).expect("two is non-zero"))
        .prepare()
        .await
        .expect_err("the port is held");
    assert!(
        matches!(
            &error,
            crate::Error::Server(crate::server::error::ServerError::Bind { address: failed, source })
                if *failed == address && source.kind() == std::io::ErrorKind::AddrInUse
        ),
        "{error:?}"
    );
}

/// A listener bound elsewhere cannot be sharded once bound, so more than one
/// shard alongside one is refused rather than silently serving it unsharded.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[tokio::test]
async fn accept_shards_refuse_a_listener_bound_elsewhere() {
    let refused = |error: crate::Error| {
        matches!(
            error,
            crate::Error::Server(crate::server::error::ServerError::InvalidConfiguration(
                "accept_shards shards only the addresses the server binds, so no listener bound elsewhere may be added"
            ))
        )
    };
    let shards = std::num::NonZeroUsize::new(2).expect("two is non-zero");

    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("standard listener binds");
    let error = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .listener(listener)
        .accept_shards(shards)
        .prepare()
        .await
        .expect_err("a TCP listener bound elsewhere is refused");
    assert!(refused(error));

    let directory = SocketDirectory::new("shards");
    let listener = std::os::unix::net::UnixListener::bind(directory.0.join("shards.sock"))
        .expect("the socket binds");
    let error = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .unix_listener(listener)
        .accept_shards(shards)
        .prepare()
        .await
        .expect_err("a Unix listener is refused");
    assert!(refused(error));
}

/// Connects to `address`, which nothing accepts from, until an attempt goes
/// unanswered, and returns how many completed first.
///
/// Linux completes one connection past the listen backlog and then drops each
/// further SYN while the queue stays full, so the count reads the backlog the
/// socket was given back off the kernel. A SYN is retransmitted only after a
/// second, so half a second unanswered is the drop.
#[cfg(target_os = "linux")]
async fn connections_queued_before_overflow(address: std::net::SocketAddr) -> usize {
    tokio::task::spawn_blocking(move || {
        let mut queued = Vec::new();
        while let Ok(stream) =
            std::net::TcpStream::connect_timeout(&address, std::time::Duration::from_millis(500))
        {
            queued.push(stream);
            assert!(queued.len() <= 64, "the queue never overflowed");
        }
        queued.len()
    })
    .await
    .expect("the connecting task joins")
}

/// The backlog `listen_backlog` sets is the one the kernel queues to, rather
/// than the fixed 128 `tokio::net::TcpListener::bind` would give.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn listen_backlog_sets_the_queue_of_a_bound_address() {
    let bound = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .listen_backlog(std::num::NonZeroU32::new(2).expect("two is non-zero"))
        .prepare()
        .await
        .expect("loopback listener binds");

    assert_eq!(
        connections_queued_before_overflow(bound.local_addrs()[0]).await,
        3
    );
}

/// Every accept shard is given the backlog too. One shard, since the kernel
/// spreads connections across several by hash, and which of them a connection
/// joins is not the test's to choose.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn listen_backlog_sets_the_queue_of_each_accept_shard() {
    let (address, shards) = crate::server::address::bind_shards(
        (std::net::Ipv4Addr::LOCALHOST, 0).into(),
        std::num::NonZeroUsize::MIN,
        std::num::NonZeroU32::new(2).expect("two is non-zero"),
    )
    .expect("a loopback shard binds");

    assert_eq!(connections_queued_before_overflow(address).await, 3);
    drop(shards);
}

/// The backlog `TcpSocket::listen` is handed never passes `i32::MAX`: tokio
/// before 1.54 casts it to the `int` `listen(2)` takes, so the default
/// `u32::MAX` would reach the kernel as -1 under the workspace's tokio floor.
#[test]
fn the_backlog_handed_to_listen_is_clamped_to_i32_max() {
    use crate::server::address::kernel_backlog;
    use std::num::NonZeroU32;

    let ceiling = i32::MAX.unsigned_abs();
    assert_eq!(kernel_backlog(NonZeroU32::MAX), ceiling);
    assert_eq!(
        kernel_backlog(NonZeroU32::new(ceiling + 1).expect("non-zero")),
        ceiling
    );
    assert_eq!(
        kernel_backlog(NonZeroU32::new(ceiling).expect("non-zero")),
        ceiling
    );
    assert_eq!(kernel_backlog(NonZeroU32::MIN), 1);
}

/// Every shard accepts and serves under one graceful shutdown. Which shard the
/// kernel hands a connection is its hash's choice, so each request may land on
/// any of them; a shard with no accept task would leave its share unanswered.
#[cfg(all(any(target_os = "linux", target_os = "android"), feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accept_shards_serve_and_shut_down_together() {
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .accept_shards(std::num::NonZeroUsize::new(4).expect("four is non-zero"))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback shards bind");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let responses = tokio::task::spawn_blocking(move || {
        (0..16).map(|_| request_http1(address)).collect::<Vec<_>>()
    })
    .await
    .expect("blocking client joins");

    for response in responses {
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    }
    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A directory of this test process's own for a Unix socket file, removed with
/// whatever is left in it when dropped.
///
/// Short, since a socket path must fit in `sun_path`.
#[cfg(unix)]
struct SocketDirectory(std::path::PathBuf);

#[cfg(unix)]
impl SocketDirectory {
    fn new(test: &str) -> Self {
        let path = std::env::temp_dir().join(format!("kynos-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a scratch directory");
        Self(path)
    }
}

#[cfg(unix)]
impl Drop for SocketDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A service answering with the peer and local address of the connection it
/// was reached over, as the standard library's Unix address reads them.
#[cfg(all(unix, feature = "http1"))]
fn unix_addresses_service() -> crate::router::service::Service<()> {
    use crate::extract::connection::{Connection, TransportAddress};

    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Test", "1"),
    );
    crate::router::service::Service::new(document, |request: crate::http::Request| {
        let connection = request
            .extensions()
            .get::<Connection>()
            .expect("a served request carries its connection")
            .clone();
        async move {
            let show = |address: &TransportAddress| match address {
                TransportAddress::Unix(address) => format!("{:?}", address.as_std().as_pathname()),
                TransportAddress::Ip(address) => format!("ip {address}"),
            };
            let body = format!("{} {}", show(connection.peer()), show(connection.local()));
            crate::http::Response::new(crate::http::body::Body::from_bytes(bytes::Bytes::from(
                body,
            )))
        }
    })
}

/// A pre-bound Unix domain socket listener is served as a TCP one is: its
/// connections reach the handler as the Unix peer and local address they
/// are, it is not listed among the TCP addresses, and graceful shutdown
/// stops it. The socket file is its caller's, so it is left in place.
#[cfg(all(unix, feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_unix_listener_serves_unix_peers_and_leaves_its_socket_file() {
    use std::{
        io::{Read as _, Write as _},
        os::unix::fs::FileTypeExt as _,
    };

    let directory = SocketDirectory::new("serve");
    let path = directory.0.join("api.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).expect("the socket binds");

    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(unix_addresses_service())
        .unix_listener(listener)
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("a Unix listener alone is something to listen on");
    assert!(bound.local_addrs().is_empty(), "{:?}", bound.local_addrs());
    let server = tokio::spawn(bound.serve());

    let client_path = path.clone();
    let response = tokio::task::spawn_blocking(move || {
        let mut stream =
            std::os::unix::net::UnixStream::connect(client_path).expect("server accepts");
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .expect("request writes");
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .expect("response reads");
        response
    })
    .await
    .expect("blocking client joins");

    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(
        response.ends_with(&format!("None Some({path:?})")),
        "an unnamed peer, accepted on the bound path: {response}"
    );

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
    assert!(
        std::fs::symlink_metadata(&path)
            .expect("the socket file outlives the server")
            .file_type()
            .is_socket(),
        "the file at the path is still the socket"
    );
}

/// A Unix listener records the credentials the kernel reports for each peer:
/// the client here is this test process, so they are its own.
#[cfg(all(unix, feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_unix_listener_records_its_peers_credentials() {
    use std::io::{Read as _, Write as _};

    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Test", "1"),
    );
    let service: crate::router::service::Service<()> =
        crate::router::service::Service::new(document, |request: crate::http::Request| {
            let credentials = request
                .extensions()
                .get::<crate::extract::connection::Connection>()
                .expect("a served request carries its connection")
                .peer_credentials();
            async move {
                let body = format!("{credentials:?}");
                crate::http::Response::new(crate::http::body::Body::from_bytes(bytes::Bytes::from(
                    body,
                )))
            }
        });

    let directory = SocketDirectory::new("credentials");
    let path = directory.0.join("api.sock");
    let listener = std::os::unix::net::UnixListener::bind(&path).expect("the socket binds");
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(
        crate::server::Server::new(service)
            .unix_listener(listener)
            .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
                let _ = shutdown_receiver.await;
            }))
            .serve(),
    );

    let response = tokio::task::spawn_blocking(move || {
        let mut stream = std::os::unix::net::UnixStream::connect(path).expect("server accepts");
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .expect("request writes");
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .expect("response reads");
        response
    })
    .await
    .expect("blocking client joins");

    let uid = rustix::process::geteuid().as_raw();
    let gid = rustix::process::getegid().as_raw();
    let credentials = crate::extract::connection::PeerCredentials::new(uid, gid);
    // Where the kernel reports a peer's process ID, this process is the peer:
    // every target whose tokio read returns one (FreeBSD from 13).
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "redox",
        target_os = "openbsd",
        target_os = "haiku",
        target_os = "cygwin",
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "solaris",
        target_os = "illumos",
    ))]
    let credentials = credentials.with_pid(std::process::id());
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(
        response.ends_with(&format!("{:?}", Some(credentials))),
        "{response}"
    );

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A process ID is kept only where it names a process: Linux reports zero for
/// a peer in a PID namespace the server cannot see into.
#[cfg(unix)]
#[test]
fn kernel_credentials_keep_only_a_process_id_that_names_a_process() {
    use super::accept::kernel_credentials;
    use crate::extract::connection::PeerCredentials;

    assert_eq!(
        kernel_credentials(1000, 100, Some(4242)),
        PeerCredentials::new(1000, 100).with_pid(4242)
    );
    for pid in [None, Some(0), Some(-1)] {
        let credentials = kernel_credentials(1000, 100, pid);
        assert_eq!(credentials, PeerCredentials::new(1000, 100), "{pid:?}");
        assert_eq!(credentials.pid(), None, "{pid:?}");
    }
}

/// Kynos serves no TLS over a Unix socket, and says so before binding anything
/// rather than serving the listener in plaintext.
#[cfg(all(unix, feature = "tls"))]
#[tokio::test]
async fn prepare_refuses_tls_alongside_a_unix_listener() {
    let identity = server_identity();
    let directory = SocketDirectory::new("tls");
    let listener = std::os::unix::net::UnixListener::bind(directory.0.join("tls.sock"))
        .expect("the socket binds");
    let error = crate::server::Server::new(test_service())
        .unix_listener(listener)
        .tls(
            crate::server::tls::TlsConfig::from_pem(
                identity.certificate.as_bytes(),
                identity.key.as_bytes(),
            )
            .expect("TLS identity parses"),
        )
        .prepare()
        .await
        .expect_err("TLS over a Unix socket is refused");
    assert!(
        matches!(
            error,
            crate::Error::Server(crate::server::error::ServerError::InvalidConfiguration(
                "TLS is not served over a Unix socket listener"
            ))
        ),
        "{error:?}"
    );
}

/// A listener that stops accepting is named as its transport writes it: an IP
/// one as its socket address, a Unix one as its path, an abstract one as `@`
/// and its escaped name, and an unnamed one as such.
#[test]
fn a_failed_listener_is_named_as_its_transport_writes_it() {
    use crate::{extract::connection::TransportAddress, server::error::ServerError};

    let named = |address: TransportAddress| {
        ServerError::Accept {
            address,
            source: std::io::Error::from(std::io::ErrorKind::InvalidInput),
        }
        .to_string()
    };

    assert_eq!(
        named(std::net::SocketAddr::from(([127, 0, 0, 1], 8080)).into()),
        "listener `127.0.0.1:8080` can no longer accept connections"
    );
    #[cfg(unix)]
    {
        let path =
            std::os::unix::net::SocketAddr::from_pathname("/run/api.sock").expect("a path fits");
        assert_eq!(
            named(path.into()),
            "listener `/run/api.sock` can no longer accept connections"
        );
        let (unnamed, _other) = std::os::unix::net::UnixStream::pair().expect("a socket pair");
        assert_eq!(
            named(unnamed.local_addr().expect("a pair has addresses").into()),
            "listener `(unnamed)` can no longer accept connections"
        );
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        #[cfg(target_os = "android")]
        use std::os::android::net::SocketAddrExt as _;
        #[cfg(target_os = "linux")]
        use std::os::linux::net::SocketAddrExt as _;

        let abstract_name =
            std::os::unix::net::SocketAddr::from_abstract_name(b"kynos\n").expect("a name fits");
        assert_eq!(
            named(abstract_name.into()),
            "listener `@kynos\\n` can no longer accept connections"
        );
    }
}

/// `io_error` is the variant's own `io::Error`, the one `source` reaches by
/// downcast, for exactly the five variants holding one; every other variant
/// answers `None`.
#[test]
fn io_error_is_the_source_of_exactly_the_variants_holding_one() {
    use std::error::Error as _;

    use crate::server::error::ServerError;

    let failure = || std::io::Error::from_raw_os_error(98);
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], 8080));
    let carrying = [
        ServerError::Resolve {
            address: "localhost:8080".into(),
            source: failure(),
        },
        ServerError::Bind {
            address,
            source: failure(),
        },
        ServerError::Listener(failure()),
        ServerError::Accept {
            address: address.into(),
            source: failure(),
        },
        ServerError::Signal(failure()),
    ];
    for error in &carrying {
        let carried = error.io_error().expect("this variant holds an I/O error");
        let source = error
            .source()
            .and_then(|source| source.downcast_ref::<std::io::Error>())
            .expect("its source is that I/O error");
        assert!(std::ptr::eq(carried, source), "{error:?}");
        assert_eq!(carried.raw_os_error(), Some(98), "{error:?}");
    }

    let bare = [
        ServerError::NoListeners,
        ServerError::InvalidConfiguration("invalid"),
        ServerError::AcceptLoop { panicked: true },
        #[cfg(feature = "tls")]
        ServerError::MutualTlsConflict,
        #[cfg(feature = "tls")]
        ServerError::Tls(crate::server::tls::error::TlsError::TicketCipher),
    ];
    for error in &bare {
        assert!(error.io_error().is_none(), "{error:?}");
    }
}

/// A listener tokio already owns is handed over through its own `into_std`.
#[tokio::test]
async fn prepare_accepts_a_tokio_listener_through_into_std() {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("tokio listener binds");
    let expected = listener.local_addr().expect("listener has an address");
    let bound = crate::server::Server::new(test_service())
        .listener(listener.into_std().expect("tokio releases the listener"))
        .prepare()
        .await
        .expect("the released listener is registered again");
    assert_eq!(bound.local_addrs(), [expected]);
}

/// A failed bind names the address that failed, and lets go of every listener
/// prepared before it: a supplied one and one bound from an earlier address
/// can both be bound again at once.
///
/// The earlier address is a port reserved and freed just before, since only
/// a known port can be checked for release.
#[tokio::test]
async fn binding_is_atomic_when_a_later_address_is_unavailable() {
    let local = || std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0));
    let supplied = local().expect("a supplied listener binds");
    let supplied_address = supplied.local_addr().expect("listener has an address");
    let earlier_address = local()
        .and_then(|reserved| reserved.local_addr())
        .expect("a port is reserved and freed");
    let occupied = local().expect("port is reserved");
    let occupied_address = occupied.local_addr().expect("listener has an address");

    let error = crate::server::Server::new(test_service())
        .listener(supplied)
        .bind(earlier_address)
        .bind(occupied_address)
        .prepare()
        .await
        .expect_err("the occupied address prevents preparation");

    assert!(
        matches!(
            &error,
            crate::Error::Server(crate::server::error::ServerError::Bind { address, .. })
                if *address == occupied_address
        ),
        "{error:?}"
    );
    for released in [supplied_address, earlier_address] {
        drop(
            std::net::TcpListener::bind(released)
                .unwrap_or_else(|error| panic!("{released} is still held: {error}")),
        );
    }
}

/// A configured name is resolved when the server is prepared, and every
/// address it resolves to gets a listener of its own, in the resolver's
/// order. `localhost` is the one name every host resolves without asking a
/// network, often to both loopback addresses.
///
/// A host may list `::1` for `localhost` while its IPv6 loopback is disabled.
/// Binding is atomic, so there the expected answer is the refusal of the
/// first address the host cannot bind, which a probe bind finds beforehand.
#[tokio::test]
async fn a_name_is_bound_once_per_address_it_resolves_to() {
    let resolved = tokio::net::lookup_host("localhost:0")
        .await
        .expect("localhost resolves")
        .map(|address| address.ip())
        .collect::<Vec<_>>();
    let unbindable = resolved
        .iter()
        .map(|ip| std::net::SocketAddr::new(*ip, 0))
        .find(|address| std::net::TcpListener::bind(address).is_err());

    for configured in [
        crate::server::address::BindAddress::from("localhost:0"),
        crate::server::address::BindAddress::from(("localhost", 0)),
    ] {
        let prepared = crate::server::Server::new(test_service())
            .bind(configured.clone())
            .prepare()
            .await;
        if let Some(unbindable) = unbindable {
            let error = prepared.expect_err("an address the host cannot bind is refused");
            assert!(
                matches!(
                    &error,
                    crate::Error::Server(crate::server::error::ServerError::Bind { address, .. })
                        if *address == unbindable
                ),
                "{configured}: {error:?}"
            );
            continue;
        }
        let bound = prepared.unwrap_or_else(|error| panic!("{configured} binds: {error:?}"));
        let addresses = bound.local_addrs();

        assert_eq!(
            addresses
                .iter()
                .map(std::net::SocketAddr::ip)
                .collect::<Vec<_>>(),
            resolved,
            "{configured}"
        );
        assert!(
            addresses.iter().all(|address| address.port() != 0),
            "{configured}: {addresses:?}"
        );
    }
}

/// An address is shown as it was given, in each form it is given in, which is
/// what a failure to bind or resolve names it by.
#[test]
fn an_address_is_shown_as_it_was_given() {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use crate::server::address::BindAddress;

    for (address, shown) in [
        (BindAddress::from((Ipv4Addr::LOCALHOST, 80)), "127.0.0.1:80"),
        (BindAddress::from((Ipv6Addr::LOCALHOST, 80)), "[::1]:80"),
        (BindAddress::from("localhost:80"), "localhost:80"),
        (BindAddress::from(("localhost", 80)), "localhost:80"),
    ] {
        assert_eq!(address.to_string(), shown);
    }
}

/// A name that does not resolve is refused as itself, before anything binds,
/// in either form a name takes: one string, or a host and a port. Both are
/// refused before any resolver is asked, so the outcome does not depend on
/// the host's DNS: the first has no port to parse, and the second holds a NUL
/// byte, which no C resolver call can be handed.
#[tokio::test]
async fn a_name_that_does_not_resolve_is_refused_as_itself() {
    for configured in [
        crate::server::address::BindAddress::from("localhost"),
        crate::server::address::BindAddress::from(("kynos\0invalid", 80)),
    ] {
        let error = crate::server::Server::new(test_service())
            .bind(configured.clone())
            .prepare()
            .await
            .expect_err("an unresolvable name prevents preparation");

        assert!(
            matches!(
                &error,
                crate::Error::Server(crate::server::error::ServerError::Resolve { address, .. })
                    if *address == configured
            ),
            "{configured}: {error:?}"
        );
    }
}

#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http1_serves_and_shuts_down_over_a_real_socket() {
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let response = tokio::task::spawn_blocking(move || request_http1(address))
        .await
        .expect("blocking client joins");

    assert!(response.starts_with("HTTP/1.1 200 OK"));
    assert!(response.ends_with("ok"));
    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// One configured server serves two connections from one built service while
/// the caller holds a reference of its own: each connection shares the
/// service while it runs and releases it when it ends, so the last reference
/// drops where the caller drops it, never inside a connection's final poll.
#[cfg(feature = "http1")]
#[tokio::test]
async fn one_server_serves_two_connections_from_a_service_the_caller_shares() {
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let server = crate::server::Server::new(test_service());
    let held = Arc::clone(&server.service);

    let mut clients = Vec::new();
    let mut connections = Vec::new();
    for _ in 0..2 {
        let (client, io) = tokio::io::duplex(4096);
        clients.push(client);
        connections.push(tokio::spawn(
            server
                .serve_io(io, documentation_peer())
                .expect("the default configuration is accepted"),
        ));
    }
    assert_eq!(
        Arc::strong_count(&held),
        4,
        "the server, the caller and each running connection hold the service"
    );

    for client in &mut clients {
        client
            .write_all(b"GET / HTTP/1.1\r\nhost: example\r\nconnection: close\r\n\r\n")
            .await
            .expect("the request is written");
    }
    for client in &mut clients {
        let mut response = String::new();
        client
            .read_to_string(&mut response)
            .await
            .expect("the response is read");
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(response.ends_with("ok"), "{response}");
    }
    for connection in connections {
        connection
            .await
            .expect("the connection task joins")
            .expect("the connection ends cleanly");
    }

    assert_eq!(
        Arc::strong_count(&held),
        2,
        "a finished connection releases its reference"
    );
    drop(server);
    assert_eq!(
        Arc::strong_count(&held),
        1,
        "the caller's reference outlives the server and every connection"
    );
}

#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_closes_listeners_while_an_http1_request_drains() {
    use http_body_util::{BodyExt as _, Empty};
    use hyper_util::rt::TokioIo;

    let (service, started, release) = blocking_service();
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .expect("HTTP/1 handshake completes");
    let connection = tokio::spawn(connection);
    let request = tokio::spawn(async move {
        let request = hyper::Request::builder()
            .uri("/")
            .header(hyper::header::HOST, "localhost")
            .body(Empty::<bytes::Bytes>::new())
            .expect("request builds");
        sender
            .send_request(request)
            .await
            .expect("request succeeds")
            .into_body()
            .collect()
            .await
            .expect("response body reads")
            .to_bytes()
    });

    tokio::time::timeout(std::time::Duration::from_secs(1), started.notified())
        .await
        .expect("the request reaches the handler");
    let _ = shutdown_sender.send(());

    // Windows answers a reset by retrying the SYN, so a connect to a closed
    // port is refused only after about two seconds where Linux and macOS
    // refuse it at once. Each attempt is bounded past that, or none would ever
    // observe the refusal there.
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match tokio::time::timeout(
                std::time::Duration::from_secs(5),
                tokio::net::TcpStream::connect(address),
            )
            .await
            {
                Ok(Err(_)) => break,
                Ok(Ok(stream)) => drop(stream),
                Err(_) => {}
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the listener closes while the request drains");
    assert!(
        !server.is_finished(),
        "the active request must keep draining"
    );

    release.notify_one();
    assert_eq!(
        request.await.expect("request task joins"),
        bytes::Bytes::from_static(b"ok")
    );
    connection
        .await
        .expect("client connection task joins")
        .expect("client connection closes cleanly");
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A handler waiting on [`Draining`](super::lifecycle::Draining) is woken when
/// the drain begins, having read it as not begun before, and the response it
/// then sends lets the drain finish long before its timeout.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_handler_waiting_on_draining_is_woken_by_the_drain() {
    use crate::{extract::FromRequestParts as _, server::lifecycle::Draining};

    let started = std::sync::Arc::new(tokio::sync::Notify::new());
    let service: crate::router::service::Service<()> = {
        let started = std::sync::Arc::clone(&started);
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        crate::router::service::Service::new(document, move |request: crate::http::Request| {
            let started = std::sync::Arc::clone(&started);
            async move {
                let (mut parts, _) = request.into_parts();
                let Ok(mut draining) = Draining::from_request_parts(&mut parts, &()).await;
                let before = draining.is_draining();
                started.notify_one();
                draining.wait().await;
                let body = format!("{before} {}", draining.is_draining());
                crate::http::Response::new(crate::http::body::Body::from_bytes(bytes::Bytes::from(
                    body,
                )))
            }
        })
    };
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .shutdown_timeout(std::time::Duration::from_secs(600))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let response = tokio::task::spawn_blocking(move || request_http1(address));
    tokio::time::timeout(std::time::Duration::from_secs(5), started.notified())
        .await
        .expect("the request reaches the handler");
    let _ = shutdown_sender.send(());

    let response = tokio::time::timeout(std::time::Duration::from_secs(10), response)
        .await
        .expect("the drain wakes the handler")
        .expect("blocking client joins");
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(response.ends_with("false true"), "{response}");
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("the drain completes rather than waiting out its timeout")
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// `Draining` is a latch: one made after the drain began — a request accepted
/// mid-drain on a kept-alive connection — reads it as begun and resolves at
/// once, one made before it is woken by it, and neither is spent by a wait.
#[tokio::test(start_paused = true)]
async fn draining_is_a_latch_a_late_reader_still_sees() {
    use super::lifecycle::Draining;

    let (sender, receiver) = tokio::sync::watch::channel(super::Lifecycle::Running);
    let mut early = Draining::of(receiver.clone());
    assert!(!early.is_draining());
    let waiting = tokio::spawn(async move {
        early.wait().await;
        early
    });
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished(), "nothing has begun to drain");

    sender.send_replace(super::Lifecycle::Draining);
    let mut late = Draining::of(receiver);
    assert!(late.is_draining());
    let hour = std::time::Duration::from_secs(3600);
    for _ in 0..2 {
        tokio::time::timeout(hour, late.wait())
            .await
            .expect("a wait after the drain began resolves at once");
    }
    let mut early = tokio::time::timeout(hour, waiting)
        .await
        .expect("the drain wakes a waiter made before it")
        .expect("the waiter joins");
    assert!(early.is_draining());
    tokio::time::timeout(hour, early.wait())
        .await
        .expect("a resolved wait resolves again");
}

/// A request no server listener accepted — in process, or through
/// `serve_io` or an embedding's own loop with a `Connection` it built — reads
/// a `Draining` that has not begun and never resolves.
#[tokio::test(start_paused = true)]
async fn draining_outside_a_server_lifecycle_never_resolves() {
    use crate::{extract::FromRequestParts as _, server::lifecycle::Draining};

    for connection in [None, Some(documentation_peer())] {
        let mut request = crate::http::Request::new(crate::http::body::Body::empty());
        if let Some(connection) = connection {
            request.extensions_mut().insert(connection);
        }
        let (mut parts, _) = request.into_parts();
        let Ok(mut draining) = Draining::from_request_parts(&mut parts, &()).await;
        assert!(!draining.is_draining());
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(3600), draining.wait())
                .await
                .is_err(),
            "nothing outside a server's lifecycle drains"
        );
    }
}

/// `Deregistering` is not ready and not yet draining: `Readiness` flips at
/// it, and the `Draining` latch, the accept loops' and connections' stop, and
/// a waiter on it all ignore it until `Draining`.
#[tokio::test(start_paused = true)]
async fn deregistering_is_not_ready_and_not_draining() {
    use super::lifecycle::{Draining, Readiness, wait_until_stopping};

    let (sender, receiver) = tokio::sync::watch::channel(super::Lifecycle::Running);
    let readiness = Readiness::of(receiver.clone());
    let draining = Draining::of(receiver.clone());
    let mut stopping = receiver.clone();
    let stopping = tokio::spawn(async move { wait_until_stopping(&mut stopping).await });
    assert!(readiness.is_ready());

    sender.send_replace(super::Lifecycle::Deregistering);
    tokio::task::yield_now().await;
    assert!(!readiness.is_ready(), "the first signal leaves rotation");
    assert!(!draining.is_draining(), "nothing drains through the delay");
    assert!(
        !stopping.is_finished(),
        "accepting goes on through the delay"
    );

    sender.send_replace(super::Lifecycle::Draining);
    let state = tokio::time::timeout(std::time::Duration::from_secs(3600), stopping)
        .await
        .expect("the drain stops accepting")
        .expect("the waiter joins");
    assert_eq!(state, super::Lifecycle::Draining);
    assert!(!readiness.is_ready());
    assert!(draining.is_draining());
}

/// A request no server listener accepted reads a `Readiness` that is ready,
/// as its `Draining` never begins.
#[tokio::test]
async fn readiness_outside_a_server_lifecycle_is_ready() {
    use crate::{extract::FromRequestParts as _, server::lifecycle::Readiness};

    for connection in [None, Some(documentation_peer())] {
        let mut request = crate::http::Request::new(crate::http::body::Body::empty());
        if let Some(connection) = connection {
            request.extensions_mut().insert(connection);
        }
        let (mut parts, _) = request.into_parts();
        let Ok(readiness) = Readiness::from_request_parts(&mut parts, &()).await;
        assert!(readiness.is_ready());
    }
}

/// A service answering every request with its `Readiness` and `Draining`, as
/// `"{ready} {draining}"`.
#[cfg(feature = "http1")]
fn lifecycle_service() -> crate::router::service::Service<()> {
    use crate::{
        extract::FromRequestParts as _,
        server::lifecycle::{Draining, Readiness},
    };

    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Test", "1"),
    );
    crate::router::service::Service::new(document, |request: crate::http::Request| async move {
        let (mut parts, _) = request.into_parts();
        let Ok(readiness) = Readiness::from_request_parts(&mut parts, &()).await;
        let Ok(draining) = Draining::from_request_parts(&mut parts, &()).await;
        let body = format!("{} {}", readiness.is_ready(), draining.is_draining());
        crate::http::Response::new(crate::http::body::Body::from_bytes(bytes::Bytes::from(
            body,
        )))
    })
}

/// Through the deregistration delay a connection opened after the shutdown
/// signal is still accepted and served, its handler reading not-ready and not
/// draining.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_deregistration_delay_accepts_and_serves_while_not_ready() {
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(lifecycle_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .deregistration_delay(std::time::Duration::from_secs(3600))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let before = tokio::task::spawn_blocking(move || request_http1(address))
        .await
        .expect("blocking client joins");
    assert!(before.ends_with("true false"), "{before}");

    let _ = shutdown_sender.send(());
    // A fresh connection per request, so each is one the listener accepted
    // after the signal reached it.
    let during = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let response = tokio::task::spawn_blocking(move || request_http1(address))
                .await
                .expect("blocking client joins");
            if !response.ends_with("true false") {
                return response;
            }
        }
    })
    .await
    .expect("the signal reaches the server");
    assert!(during.starts_with("HTTP/1.1 200 OK"), "{during}");
    assert!(during.ends_with("false false"), "{during}");
    assert!(!server.is_finished(), "the delay holds the drain back");
    server.abort();
}

/// Once the deregistration delay passes the server drains as it would have at
/// the signal, and exits cleanly no sooner than the delay.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_deregistration_delay_ends_in_the_drain() {
    let delay = std::time::Duration::from_millis(200);
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(lifecycle_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .deregistration_delay(delay)
        .prepare()
        .await
        .expect("loopback listener binds");
    let server = tokio::spawn(bound.serve());

    let signalled = std::time::Instant::now();
    let _ = shutdown_sender.send(());
    tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("the drain follows the delay")
        .expect("server task joins")
        .expect("server exits cleanly");
    assert!(
        signalled.elapsed() >= delay,
        "the drain waited out the delay"
    );
}

/// A built-in trigger's second signal forces shutdown during the delay, as it
/// does during the drain.
#[tokio::test]
async fn a_second_signal_forces_shutdown_during_the_deregistration_delay() {
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let (force_sender, force_receiver) = tokio::sync::oneshot::channel();
    let shutdown = crate::server::shutdown::Shutdown::new(Box::pin(async move {
        let _ = shutdown_receiver.await;
        Ok(Box::pin(async move {
            let _ = force_receiver.await;
        }) as crate::server::shutdown::ForceFuture)
    }));
    let bound = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(shutdown)
        .deregistration_delay(std::time::Duration::from_secs(3600))
        .prepare()
        .await
        .expect("loopback listener binds");
    let server = tokio::spawn(bound.serve());

    let _ = shutdown_sender.send(());
    tokio::task::yield_now().await;
    assert!(!server.is_finished(), "the delay holds the drain back");
    let _ = force_sender.send(());

    let stopped = tokio::time::timeout(std::time::Duration::from_secs(10), server)
        .await
        .expect("forced shutdown is prompt")
        .expect("server task joins")
        .expect("a forced drain is the stop that was asked for");
    assert_eq!(stopped, crate::server::lifecycle::Stopped::Forced);
}

#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connection_limit_applies_before_accepting_another_socket() {
    use std::{
        num::NonZeroUsize,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    let calls = Arc::new(AtomicUsize::new(0));
    let release = Arc::new(tokio::sync::Notify::new());
    let service: crate::router::service::Service<()> = {
        let calls = Arc::clone(&calls);
        let release = Arc::clone(&release);
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        crate::router::service::Service::new(document, move |_| {
            let calls = Arc::clone(&calls);
            let release = Arc::clone(&release);
            async move {
                let call = calls.fetch_add(1, Ordering::SeqCst);
                if call == 0 {
                    release.notified().await;
                }
                crate::http::Response::new(crate::http::body::Body::from_bytes(
                    bytes::Bytes::from_static(b"ok"),
                ))
            }
        })
    };
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .max_connections(NonZeroUsize::new(1).expect("one is non-zero"))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let first = tokio::task::spawn_blocking(move || request_http1(address));
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while calls.load(Ordering::SeqCst) != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the first request starts");
    let second = tokio::task::spawn_blocking(move || request_http1(address));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), async {
            while calls.load(Ordering::SeqCst) != 2 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .is_err(),
        "the second connection must remain in the listener backlog"
    );

    release.notify_one();
    first.await.expect("first client joins");
    second.await.expect("second client joins");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn zero_shutdown_timeout_reports_an_incomplete_drain() {
    use std::sync::Arc;

    let started = Arc::new(tokio::sync::Notify::new());
    let service: crate::router::service::Service<()> = {
        let started = Arc::clone(&started);
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        crate::router::service::Service::new(document, move |_| {
            let started = Arc::clone(&started);
            async move {
                started.notify_one();
                std::future::pending().await
            }
        })
    };
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .shutdown_timeout(std::time::Duration::ZERO)
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());
    let client = tokio::task::spawn_blocking(move || request_http1(address));

    tokio::time::timeout(std::time::Duration::from_secs(1), started.notified())
        .await
        .expect("the request reaches the handler");
    let _ = shutdown_sender.send(());
    let stopped = tokio::time::timeout(std::time::Duration::from_secs(1), server)
        .await
        .expect("forced shutdown is prompt")
        .expect("server task joins")
        .expect("an incomplete drain is the stop that was asked for");
    assert_eq!(stopped, crate::server::lifecycle::Stopped::TimedOut);
    client.await.expect("client task joins");
}

#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn repeated_shutdown_trigger_forces_an_incomplete_drain() {
    let (service, started, _release) = blocking_service();
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let (force_sender, force_receiver) = tokio::sync::oneshot::channel();
    let shutdown = crate::server::shutdown::Shutdown::new(Box::pin(async move {
        let _ = shutdown_receiver.await;
        Ok(Box::pin(async move {
            let _ = force_receiver.await;
        }) as crate::server::shutdown::ForceFuture)
    }));
    let bound = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .shutdown_timeout(std::time::Duration::from_secs(25))
        .graceful_shutdown(shutdown)
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());
    let client = tokio::task::spawn_blocking(move || request_http1(address));

    tokio::time::timeout(std::time::Duration::from_secs(1), started.notified())
        .await
        .expect("the request reaches the handler");
    let _ = shutdown_sender.send(());
    tokio::task::yield_now().await;
    assert!(!server.is_finished(), "the request starts draining");
    let _ = force_sender.send(());

    let stopped = tokio::time::timeout(std::time::Duration::from_secs(1), server)
        .await
        .expect("forced shutdown is prompt")
        .expect("server task joins")
        .expect("a forced drain is the stop that was asked for");
    assert_eq!(stopped, crate::server::lifecycle::Stopped::Forced);
    client.await.expect("client task joins");
}

/// A zero drain deadline reports `TimedOut` even when nothing was in flight,
/// as `shutdown_timeout` and `Stopped::TimedOut` both say.
#[tokio::test]
async fn zero_shutdown_timeout_reports_a_timeout_with_nothing_in_flight() {
    let (warnings, _subscriber) = Warnings::capture();
    let stopped = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .shutdown_timeout(std::time::Duration::ZERO)
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async {}))
        .serve()
        .await
        .expect("a zero drain deadline is the stop that was asked for");

    assert_eq!(stopped, crate::server::lifecycle::Stopped::TimedOut);
    let log = warnings.read();
    assert!(
        log.contains("WARN") && log.contains("outcome=TimedOut") && log.contains("drained_for="),
        "a cut-short drain warns even with nothing in flight: {log}"
    );
}

/// A drain every connection finished is the expected stop, so it warns of
/// nothing about shutdown. `prepare`'s open-file warning is the host's, not
/// the drain's, so the log may still hold it.
#[tokio::test(flavor = "current_thread")]
async fn a_completed_drain_warns_of_nothing() {
    let (warnings, _subscriber) = Warnings::capture();
    let stopped = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async {}))
        .serve()
        .await
        .expect("an idle server drains cleanly");

    assert_eq!(stopped, crate::server::lifecycle::Stopped::Drained);
    let log = warnings.read();
    assert!(
        !log.contains("shutdown stopped draining") && !log.contains("outcome="),
        "a completed drain does not warn of shutdown: {log}"
    );
}

/// A serving task the runtime cancelled never drained, so the handle reports
/// it `Forced` and warns as a cut-short drain does.
#[test]
fn a_cancelled_serving_task_is_forced_and_warned_of() {
    let (warnings, _subscriber) = Warnings::capture();
    let serving_runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime builds");
    let running = serving_runtime.block_on(async {
        crate::server::Server::new(test_service())
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .prepare()
            .await
            .expect("a loopback listener binds")
            .spawn()
    });
    // Shutting the runtime down cancels every task it holds, the server's too.
    drop(serving_runtime);

    let stopped = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime builds")
        .block_on(running.shutdown())
        .expect("a cancelled task is a stop, not a failure");

    assert_eq!(stopped, crate::server::lifecycle::Stopped::Forced);
    let log = warnings.read();
    assert!(
        log.contains("WARN") && log.contains("outcome=Forced"),
        "the warning names the outcome: {log}"
    );
}

/// A trigger that fails, as an operating-system signal that cannot be
/// registered does, ends serving with `ServerError::Signal` carrying that
/// failure, rather than serving on without a way to stop.
#[tokio::test]
async fn a_failing_shutdown_trigger_ends_serving_with_its_error() {
    use std::io;

    let shutdown = crate::server::shutdown::Shutdown::new(Box::pin(async {
        Err(io::Error::other("no signal for you"))
    }));
    let error = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        crate::server::Server::new(test_service())
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .graceful_shutdown(shutdown)
            .serve(),
    )
    .await
    .expect("a failed trigger ends serving")
    .expect_err("the failed trigger is reported");

    let crate::Error::Server(crate::server::error::ServerError::Signal(source)) = &error else {
        panic!("not a signal failure: {error:?}");
    };
    assert_eq!(source.to_string(), "no signal for you");
}

/// Clones of one trigger are one trigger: its begin reaches two servers and a
/// task awaiting `begun`, and its force ends both drains and resolves the
/// task's `forced`.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_trigger_begins_and_forces_every_clone() {
    let (begin_sender, begin_receiver) = tokio::sync::oneshot::channel();
    let (force_sender, force_receiver) = tokio::sync::oneshot::channel();
    let shutdown = crate::server::shutdown::Shutdown::new(Box::pin(async move {
        let _ = begin_receiver.await;
        Ok(Box::pin(async move {
            let _ = force_receiver.await;
        }) as crate::server::shutdown::ForceFuture)
    }));
    let task = shutdown.clone();

    let mut servers = Vec::new();
    let mut clients = Vec::new();
    for _ in 0..2 {
        let (service, started, release) = blocking_service();
        let bound = crate::server::Server::new(service)
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .shutdown_timeout(std::time::Duration::from_secs(25))
            .graceful_shutdown(shutdown.clone())
            .prepare()
            .await
            .expect("loopback listener binds");
        let address = bound.local_addrs()[0];
        servers.push(tokio::spawn(bound.serve()));
        clients.push((
            tokio::task::spawn_blocking(move || request_http1(address)),
            release,
        ));
        tokio::time::timeout(std::time::Duration::from_secs(5), started.notified())
            .await
            .expect("the request reaches the handler");
    }
    drop(shutdown);

    let _ = begin_sender.send(());
    tokio::time::timeout(std::time::Duration::from_secs(5), task.begun())
        .await
        .expect("the task sees the begin")
        .expect("the trigger began");
    tokio::task::yield_now().await;
    assert!(
        servers.iter().all(|server| !server.is_finished()),
        "both servers drain their request"
    );

    let _ = force_sender.send(());
    tokio::time::timeout(std::time::Duration::from_secs(5), task.forced())
        .await
        .expect("the task sees the force")
        .expect("the trigger forced");
    for server in servers {
        let stopped = tokio::time::timeout(std::time::Duration::from_secs(5), server)
            .await
            .expect("the force ends the drain promptly")
            .expect("server task joins")
            .expect("a forced drain is the stop that was asked for");
        assert_eq!(stopped, crate::server::lifecycle::Stopped::Forced);
    }
    for (client, _release) in clients {
        client.await.expect("client task joins");
    }
}

/// A clone whose wait was polled and then left pending, as a worker's pinned
/// `begun` in a `select!` loop busy running a job, holds up no other clone:
/// a server given one still begins on the trigger, and another clone still
/// sees the begin and the force.
#[tokio::test]
async fn a_parked_clone_holds_up_no_other_clone() {
    use std::{future::Future, task::Poll};

    /// Polls `wait` once, answering whether it is still pending.
    async fn pending_once(wait: std::pin::Pin<&mut impl Future>) -> bool {
        let mut wait = Some(wait);
        std::future::poll_fn(|cx| {
            let wait = wait.take().expect("polled once");
            Poll::Ready(wait.poll(cx).is_pending())
        })
        .await
    }

    let (begin_sender, begin_receiver) = tokio::sync::oneshot::channel();
    let (force_sender, force_receiver) = tokio::sync::oneshot::channel();
    let shutdown = crate::server::shutdown::Shutdown::new(Box::pin(async move {
        let _ = begin_receiver.await;
        Ok(Box::pin(async move {
            let _ = force_receiver.await;
        }) as crate::server::shutdown::ForceFuture)
    }));
    let parked = shutdown.clone();
    let parked_begun = std::pin::pin!(parked.begun());
    assert!(
        pending_once(parked_begun).await,
        "the trigger has not fired"
    );

    let server = tokio::spawn(
        crate::server::Server::new(test_service())
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .graceful_shutdown(shutdown.clone())
            .serve(),
    );
    tokio::task::yield_now().await;
    let _ = begin_sender.send(());
    tokio::time::timeout(std::time::Duration::from_secs(5), shutdown.begun())
        .await
        .expect("the begin passes the parked clone")
        .expect("the trigger began");
    tokio::time::timeout(std::time::Duration::from_secs(5), server)
        .await
        .expect("the server begins past the parked clone")
        .expect("server task joins")
        .expect("an idle server drains cleanly");

    let parked_forced = std::pin::pin!(parked.forced());
    assert!(
        pending_once(parked_forced).await,
        "the trigger has not forced"
    );
    let _ = force_sender.send(());
    tokio::time::timeout(std::time::Duration::from_secs(5), shutdown.forced())
        .await
        .expect("the force passes the parked clone")
        .expect("the trigger forced");
}

/// A wait dropped before the trigger fires, as a per-request `select!` on
/// `begun`, leaves no waker behind, so abandoned waits do not accumulate.
#[tokio::test]
async fn an_abandoned_wait_leaves_no_waker() {
    let shutdown = crate::server::shutdown::Shutdown::on(std::future::pending());
    for _ in 0..3 {
        let task = shutdown.clone();
        tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = task.begun() => panic!("the trigger never fires"),
                () = std::future::ready(()) => {}
            }
        })
        .await
        .expect("waiting task joins");
    }
    let held = shutdown.clone();
    let mut held_begun = Box::pin(held.begun());
    tokio::select! {
        biased;
        _ = &mut held_begun => panic!("the trigger never fires"),
        () = std::future::ready(()) => {}
    }
    assert_eq!(shutdown.waiting(), 1, "only the pending wait is registered");
    drop(held_begun);
    assert_eq!(shutdown.waiting(), 0, "a dropped wait deregisters");
}

/// A wait moved to another task is woken there: the waker it is registered
/// under is the one it was last polled with.
#[test]
fn a_wait_is_woken_by_the_waker_it_was_last_polled_with() {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        task::{Context, Wake, Waker},
    };

    #[derive(Default)]
    struct Woken(AtomicUsize);

    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    let (fire, fired) = tokio::sync::oneshot::channel::<()>();
    let shutdown = crate::server::shutdown::Shutdown::on(async move {
        let _ = fired.await;
    });
    let mut wait = std::pin::pin!(shutdown.begun());
    let [first, second] = [(); 2].map(|()| Arc::new(Woken::default()));
    for woken in [&first, &second] {
        let waker = Waker::from(Arc::clone(woken));
        let polled = wait.as_mut().poll(&mut Context::from_waker(&waker));
        assert!(polled.is_pending());
    }

    fire.send(()).expect("the trigger waits");
    assert_eq!(first.0.load(Ordering::Relaxed), 0);
    assert_eq!(second.0.load(Ordering::Relaxed), 1);
}

/// A clone awaited with no server drives the trigger itself, a waiter dropped
/// mid-wait hands the trigger to the next, and a begun trigger answers a
/// clone made later at once.
#[tokio::test]
async fn a_clone_drives_its_trigger_without_a_server() {
    let (begin_sender, begin_receiver) = tokio::sync::oneshot::channel::<()>();
    let shutdown = crate::server::shutdown::Shutdown::on(async move {
        let _ = begin_receiver.await;
    });
    let first = shutdown.clone();
    drop(shutdown);
    tokio::select! {
        biased;
        _ = first.begun() => panic!("the trigger has not fired"),
        () = std::future::ready(()) => {}
    }

    let second = first.clone();
    let waiter = tokio::spawn(async move { second.begun().await });
    let _ = begin_sender.send(());
    tokio::time::timeout(std::time::Duration::from_secs(5), waiter)
        .await
        .expect("the trigger reaches the waiter")
        .expect("waiter joins")
        .expect("the trigger began");

    let later = first.clone();
    tokio::select! {
        biased;
        begun = later.begun() => begun.expect("the trigger began"),
        () = std::future::ready(()) => panic!("a begun trigger answers at once"),
    }
    tokio::select! {
        biased;
        _ = later.forced() => panic!("`Shutdown::on` never forces"),
        () = std::future::ready(()) => {}
    }
}

/// A trigger that fails reports its failure to every clone, and to a server
/// given one, rather than leaving the others waiting.
#[tokio::test]
async fn every_clone_reports_a_failing_trigger() {
    use std::io;

    let shutdown = crate::server::shutdown::Shutdown::new(Box::pin(async {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "no signal for you",
        ))
    }));
    let begun = shutdown
        .begun()
        .await
        .expect_err("the failure reaches `begun`");
    let forced = shutdown
        .clone()
        .forced()
        .await
        .expect_err("the failure reaches `forced`");
    for error in [&begun, &forced] {
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.to_string(), "no signal for you");
    }

    let error = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        crate::server::Server::new(test_service())
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .graceful_shutdown(shutdown)
            .serve(),
    )
    .await
    .expect("a failed trigger ends serving")
    .expect_err("the failed trigger is reported");
    let crate::Error::Server(crate::server::error::ServerError::Signal(source)) = &error else {
        panic!("not a signal failure: {error:?}");
    };
    assert_eq!(source.to_string(), "no signal for you");
}

/// A trigger whose future panics wakes every parked clone, so each panics on
/// its next poll rather than staying parked with nothing left to wake it.
#[test]
fn a_panicking_trigger_wakes_every_parked_clone() {
    use std::{
        panic::{AssertUnwindSafe, catch_unwind},
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        task::{Context, Poll, Wake, Waker},
    };

    struct Wakes(AtomicUsize);
    impl Wake for Wakes {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let mut polls = 0;
    let shutdown = crate::server::shutdown::Shutdown::on(std::future::poll_fn(move |_| {
        polls += 1;
        assert!(polls < 2, "the trigger panics");
        Poll::Pending
    }));
    let parked = shutdown.clone();
    let wakes = Arc::new(Wakes(AtomicUsize::new(0)));
    let parked_waker = Waker::from(Arc::clone(&wakes));
    let mut parked_begun = Box::pin(parked.begun());
    assert!(
        parked_begun
            .as_mut()
            .poll(&mut Context::from_waker(&parked_waker))
            .is_pending(),
        "the trigger has not fired"
    );
    assert_eq!(
        wakes.0.load(Ordering::SeqCst),
        0,
        "nothing has woken it yet"
    );

    let mut begun = Box::pin(shutdown.begun());
    catch_unwind(AssertUnwindSafe(|| {
        begun.as_mut().poll(&mut Context::from_waker(Waker::noop()))
    }))
    .expect_err("the trigger's panic reaches the clone polling it");
    assert_ne!(
        wakes.0.load(Ordering::SeqCst),
        0,
        "the panic wakes the parked clone"
    );
    catch_unwind(AssertUnwindSafe(|| {
        parked_begun
            .as_mut()
            .poll(&mut Context::from_waker(&parked_waker))
    }))
    .expect_err("the woken clone panics on its next poll");
}

/// `Shutdown::signals` over real signals with no server: one `SIGTERM`
/// begins it for every clone, and a second forces it for every clone.
///
/// The signals go to this process alone, which nextest gives this test to
/// itself. The first poll of a clone installs the listeners, so it precedes
/// the first signal.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_termination_signal_reaches_every_clone() {
    use rustix::process::{Signal, getpid, kill_process};

    let shutdown = crate::server::shutdown::Shutdown::signals();
    let other = shutdown.clone();
    tokio::select! {
        biased;
        _ = shutdown.begun() => panic!("no signal has been sent"),
        () = std::future::ready(()) => {}
    }

    kill_process(getpid(), Signal::TERM).expect("the first signal is sent");
    for clone in [&shutdown, &other] {
        tokio::time::timeout(std::time::Duration::from_secs(5), clone.begun())
            .await
            .expect("the first signal begins shutdown")
            .expect("the listeners installed");
    }
    tokio::select! {
        biased;
        _ = other.forced() => panic!("one signal does not force"),
        () = std::future::ready(()) => {}
    }

    kill_process(getpid(), Signal::TERM).expect("the second signal is sent");
    for clone in [&shutdown, &other] {
        tokio::time::timeout(std::time::Duration::from_secs(5), clone.forced())
            .await
            .expect("the second signal forces shutdown")
            .expect("the listeners installed");
    }
}

/// `Shutdown::signals` over real signals: the first `SIGTERM` stops the
/// listener while a request drains, and a second forces the drain to end.
///
/// The signals go to this process alone, which nextest gives this test to
/// itself. A current-thread runtime makes the order certain: `serve` registers
/// its listeners on the poll that spawns the accept loops, so no request can
/// reach the handler, and no signal be sent, before they exist.
#[cfg(all(unix, feature = "http1"))]
#[tokio::test(flavor = "current_thread")]
async fn a_second_termination_signal_forces_the_drain() {
    use rustix::process::{Signal, getpid, kill_process};

    let (service, started, _release) = blocking_service();
    let bound = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .shutdown_timeout(std::time::Duration::from_secs(25))
        .graceful_shutdown(crate::server::shutdown::Shutdown::signals())
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());
    let client = tokio::task::spawn_blocking(move || request_http1(address));

    tokio::time::timeout(std::time::Duration::from_secs(5), started.notified())
        .await
        .expect("the request reaches the handler");
    kill_process(getpid(), Signal::TERM).expect("the first signal is sent");

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while tokio::net::TcpStream::connect(address).await.is_ok() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the first signal stops the listener");
    assert!(!server.is_finished(), "the request is still draining");

    kill_process(getpid(), Signal::TERM).expect("the second signal is sent");
    let stopped = tokio::time::timeout(std::time::Duration::from_secs(5), server)
        .await
        .expect("the second signal ends the drain promptly")
        .expect("server task joins")
        .expect("a forced drain is the stop that was asked for");
    assert_eq!(stopped, crate::server::lifecycle::Stopped::Forced);
    client.await.expect("client task joins");
}

/// Connects to `address` until it is refused, as a closed listener is.
///
/// Windows answers a reset by retrying the SYN, so a connect to a closed port
/// is refused only after about two seconds where Linux and macOS refuse it at
/// once. Each attempt is bounded past that.
async fn until_refused(address: std::net::SocketAddr) {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match tokio::time::timeout(
                std::time::Duration::from_secs(5),
                tokio::net::TcpStream::connect(address),
            )
            .await
            {
                Ok(Err(_)) => break,
                Ok(Ok(stream)) => drop(stream),
                Err(_) => {}
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the listener closes");
}

/// `Running::shutdown` drains the request in flight before it resolves, to
/// the clean result `serve` returns, and the handle names the address it
/// serves on.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spawned_server_drains_its_request_when_its_handle_shuts_it_down() {
    let (service, started, release) = blocking_service();
    let running = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect("loopback listener binds")
        .spawn();
    let address = running.local_addr().expect("a TCP listener is bound");
    assert_eq!(running.local_addrs(), [address]);
    let client = tokio::task::spawn_blocking(move || request_http1(address));

    tokio::time::timeout(std::time::Duration::from_secs(5), started.notified())
        .await
        .expect("the request reaches the handler");
    let stopping = tokio::spawn(running.shutdown());
    until_refused(address).await;
    assert!(!stopping.is_finished(), "the request is still draining");

    release.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(5), stopping)
        .await
        .expect("the drain completes")
        .expect("the shutdown task joins")
        .expect("a complete drain is clean");
    let response = client.await.expect("client task joins");
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(response.ends_with("ok"), "{response}");
}

/// The drain `Running::shutdown` begins is bounded by the server's
/// `shutdown_timeout`, and the timeout is what it reports.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spawned_server_reports_its_shutdown_timeout() {
    let timeout = std::time::Duration::from_millis(50);
    let (service, started, _release) = blocking_service();
    let running = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .shutdown_timeout(timeout)
        .prepare()
        .await
        .expect("loopback listener binds")
        .spawn();
    let address = running.local_addr().expect("a TCP listener is bound");
    let client = tokio::task::spawn_blocking(move || request_http1(address));

    tokio::time::timeout(std::time::Duration::from_secs(5), started.notified())
        .await
        .expect("the request reaches the handler");
    let stopped = tokio::time::timeout(std::time::Duration::from_secs(5), running.shutdown())
        .await
        .expect("the drain deadline ends the shutdown")
        .expect("an incomplete drain is the stop that was asked for");
    assert_eq!(stopped, crate::server::lifecycle::Stopped::TimedOut);
    client.await.expect("client task joins");
}

/// The handle lends the service it serves, so its description is reachable
/// once the server is spawned.
#[tokio::test]
async fn a_spawned_server_lends_the_service_it_serves() {
    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Spawned", "7"),
    );
    let service = crate::router::service::Service::<()>::new(document, |_| async {
        crate::http::Response::new(crate::http::body::Body::empty())
    });
    let running = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect("loopback listener binds")
        .spawn();

    let info = &running.service().openapi().info;
    assert_eq!(
        (info.title.as_str(), info.version.as_str()),
        ("Spawned", "7")
    );
    running
        .shutdown()
        .await
        .expect("an idle server drains cleanly");
}

/// Dropping the handle begins shutdown without anyone waiting for it.
#[tokio::test]
async fn dropping_a_spawned_servers_handle_shuts_it_down() {
    let running = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect("loopback listener binds")
        .spawn();
    let address = running.local_addr().expect("a TCP listener is bound");
    drop(running);
    until_refused(address).await;
}

/// A configured trigger stops a spawned server while its handle is still
/// held, and the handle then reports that shutdown's result.
#[tokio::test]
async fn a_configured_trigger_still_stops_a_spawned_server() {
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let running = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds")
        .spawn();
    let address = running.local_addr().expect("a TCP listener is bound");

    let _ = shutdown_sender.send(());
    until_refused(address).await;
    running
        .shutdown()
        .await
        .expect("the configured shutdown drained cleanly");
}

/// Once the handle has begun shutdown, a configured trigger keeps its own
/// meaning: its first signal asks for the shutdown already under way, and the
/// force it then yields forces the drain, as a second built-in signal does.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_configured_force_still_forces_a_drain_the_handle_began() {
    let (service, started, _release) = blocking_service();
    let (begin_sender, begin_receiver) = tokio::sync::oneshot::channel();
    let (force_sender, force_receiver) = tokio::sync::oneshot::channel();
    let (observed_sender, observed_receiver) = tokio::sync::oneshot::channel();
    let shutdown = crate::server::shutdown::Shutdown::new(Box::pin(async move {
        let _ = begin_receiver.await;
        let _ = observed_sender.send(());
        Ok(Box::pin(async move {
            let _ = force_receiver.await;
        }) as crate::server::shutdown::ForceFuture)
    }));
    let running = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .shutdown_timeout(std::time::Duration::from_secs(25))
        .graceful_shutdown(shutdown)
        .prepare()
        .await
        .expect("loopback listener binds")
        .spawn();
    let address = running.local_addr().expect("a TCP listener is bound");
    let client = tokio::task::spawn_blocking(move || request_http1(address));

    tokio::time::timeout(std::time::Duration::from_secs(5), started.notified())
        .await
        .expect("the request reaches the handler");
    let mut stopping = tokio::spawn(running.shutdown());
    until_refused(address).await;
    let _ = begin_sender.send(());
    tokio::time::timeout(std::time::Duration::from_secs(5), observed_receiver)
        .await
        .expect("the serving task observes the first signal")
        .expect("the trigger reports its first signal");
    // The serving task reacts to the first signal on the poll that observed
    // it, so a drain it forced would end well inside this window.
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(500), &mut stopping)
            .await
            .is_err(),
        "a first signal does not force"
    );

    let _ = force_sender.send(());
    let stopped = tokio::time::timeout(std::time::Duration::from_secs(5), stopping)
        .await
        .expect("the force ends the drain promptly")
        .expect("the shutdown task joins")
        .expect("a forced drain is the stop that was asked for");
    assert_eq!(stopped, crate::server::lifecycle::Stopped::Forced);
    client.await.expect("client task joins");
}

/// A configured trigger that fails ends a spawned server with its error,
/// which the handle reports rather than discards.
#[tokio::test]
async fn a_spawned_server_reports_a_failing_shutdown_trigger() {
    let shutdown = crate::server::shutdown::Shutdown::new(Box::pin(async {
        Err(std::io::Error::other("no signal for you"))
    }));
    let running = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(shutdown)
        .prepare()
        .await
        .expect("loopback listener binds")
        .spawn();

    let error = tokio::time::timeout(std::time::Duration::from_secs(5), running.shutdown())
        .await
        .expect("the failed trigger ends serving")
        .expect_err("the failed trigger is reported");
    let crate::Error::Server(crate::server::error::ServerError::Signal(source)) = &error else {
        panic!("not a signal failure: {error:?}");
    };
    assert_eq!(source.to_string(), "no signal for you");
}

/// A panic while serving reaches whoever shuts the server down, rather than
/// reading as a stop that was asked for.
#[tokio::test]
async fn a_spawned_servers_panic_reaches_whoever_shuts_it_down() {
    let running = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async {
            panic!("the trigger failed")
        }))
        .prepare()
        .await
        .expect("loopback listener binds")
        .spawn();

    let error = tokio::spawn(running.shutdown())
        .await
        .expect_err("the panic is resumed");
    let payload = error.into_panic();
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"the trigger failed"));
}

/// A server listening on Unix domain sockets alone has no TCP address for
/// its handle to name.
#[cfg(unix)]
#[tokio::test]
async fn a_spawned_unix_only_server_has_no_local_addr() {
    let directory = SocketDirectory::new("spawn");
    let listener = std::os::unix::net::UnixListener::bind(directory.0.join("api.sock"))
        .expect("the socket binds");
    let running = crate::server::Server::new(test_service())
        .unix_listener(listener)
        .prepare()
        .await
        .expect("a Unix listener alone is something to listen on")
        .spawn();

    assert_eq!(running.local_addr(), None);
    assert_eq!(running.local_addrs(), []);
    running
        .shutdown()
        .await
        .expect("an idle server drains cleanly");
}

/// Every warning logged on this thread while its guard lives, kept for the
/// case to read.
#[derive(Clone, Default)]
struct Warnings(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl Warnings {
    /// Installs a thread-local subscriber writing every warning here. A
    /// current-thread runtime, or a future polled on the test's own task,
    /// logs on this thread; a task spawned onto a worker does not.
    fn capture() -> (Self, tracing::subscriber::DefaultGuard) {
        let warnings = Self::default();
        let writer = warnings.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::WARN)
            .with_writer(move || writer.clone())
            .finish();
        (warnings, tracing::subscriber::set_default(subscriber))
    }

    fn read(&self) -> String {
        let log = self.0.lock().expect("log unpoisoned").clone();
        String::from_utf8(log).expect("the log is UTF-8")
    }
}

impl std::io::Write for Warnings {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .expect("log unpoisoned")
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The open-file limit `prepare` fits to the connection cap. The cases that
/// set a limit do so in-process, which is sound only because nextest runs
/// every test in its own process.
#[cfg(all(
    unix,
    not(any(
        target_os = "espidf",
        target_os = "fuchsia",
        target_os = "horizon",
        target_os = "redox",
        target_os = "vita"
    ))
))]
mod descriptor_limit {
    use std::num::NonZeroUsize;

    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

    use super::Warnings;
    use crate::server::descriptors::{RESERVED_DESCRIPTORS, raised, required};

    const fn limit(current: Option<u64>, maximum: Option<u64>) -> Rlimit {
        Rlimit { current, maximum }
    }

    /// Prepares a loopback server capped at `max_connections`, under a
    /// subscriber capturing every warning, and returns what it logged.
    async fn prepare(max_connections: usize) -> String {
        // Thread-local, and the current-thread runtime prepares on this thread.
        let (warnings, _subscriber) = Warnings::capture();
        let service = crate::Router::<()>::new()
            .build(())
            .expect("an empty router builds");
        let _bound = crate::server::Server::new(service)
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .max_connections(NonZeroUsize::new(max_connections).expect("a non-zero cap"))
            .prepare()
            .await
            .expect("a loopback listener binds");
        warnings.read()
    }

    #[test]
    fn the_cap_needs_a_descriptor_per_connection_and_listener_and_the_reserve() {
        assert_eq!(required(10_000, 2), 10_002 + RESERVED_DESCRIPTORS);
        assert_eq!(required(usize::MAX, usize::MAX), u64::MAX);
    }

    /// Raised to exactly what the cap needs, never past it or the hard limit,
    /// and never lowered.
    #[test]
    fn a_short_soft_limit_is_raised_toward_the_hard_limit() {
        let cases = [
            (limit(Some(1024), Some(524_288)), Some(10_128)),
            (limit(Some(1024), None), Some(10_128)),
            (limit(Some(1024), Some(4096)), Some(4096)),
            (limit(Some(4096), Some(4096)), None),
            (limit(Some(10_128), Some(524_288)), None),
            (limit(Some(65_536), Some(524_288)), None),
            (limit(None, None), None),
        ];
        for (current, expected) in cases {
            assert_eq!(raised(current, 10_128), expected, "{current:?}");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn prepare_raises_a_short_soft_limit_to_what_the_cap_needs() {
        const SOFT: u64 = 256;
        const CAP: usize = 300;
        let maximum = getrlimit(Resource::Nofile).maximum;
        let needed = required(CAP, 1);
        assert!(
            maximum.is_none_or(|maximum| maximum >= needed),
            "the hard limit {maximum:?} admits {needed}"
        );
        setrlimit(Resource::Nofile, limit(Some(SOFT), maximum))
            .expect("lowering the soft limit needs no privilege");

        let log = prepare(CAP).await;

        assert_eq!(getrlimit(Resource::Nofile), limit(Some(needed), maximum));
        assert!(log.is_empty(), "a limit that fits warns of nothing: {log}");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_hard_limit_short_of_the_cap_is_reached_and_warned_of() {
        const HARD: u64 = 384;
        const CAP: usize = 300;
        setrlimit(Resource::Nofile, limit(Some(256), Some(HARD)))
            .expect("lowering the hard limit needs no privilege");

        let log = prepare(CAP).await;

        assert_eq!(
            getrlimit(Resource::Nofile),
            limit(Some(HARD), Some(HARD)),
            "the soft limit rises as far as the hard limit"
        );
        let needed = required(CAP, 1);
        assert!(
            log.contains("WARN")
                && log.contains(&format!("soft_limit={HARD}"))
                && log.contains(&format!("required={needed}"))
                && log.contains(&format!("max_connections={CAP}")),
            "the warning names the limit and what the cap needs: {log}"
        );
    }
}

/// Makes every later `accept` on `listener` fail the way that ends its loop:
/// on Linux, shutting a listening socket down for reading leaves it refusing
/// `accept` with `EINVAL`, an error the backoff gives up on at once.
/// `listener` is a duplicate of the one the server holds, so it reaches the
/// same socket.
#[cfg(all(target_os = "linux", feature = "http1"))]
fn break_listener(listener: &std::net::TcpListener) {
    socket2::SockRef::from(listener)
        .shutdown(std::net::Shutdown::Read)
        .expect("a listening socket shuts down");
}

/// A server whose listener `break_listener` can reach, serving `service`.
#[cfg(all(target_os = "linux", feature = "http1"))]
async fn breakable_server(
    service: crate::router::service::Service<()>,
    shutdown_timeout: std::time::Duration,
) -> (
    std::net::SocketAddr,
    std::net::TcpListener,
    tokio::task::JoinHandle<crate::Result<crate::server::lifecycle::Stopped>>,
) {
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("loopback listener binds");
    let handle = listener.try_clone().expect("listener duplicates");
    let bound = crate::server::Server::new(service)
        .listener(listener)
        .shutdown_timeout(shutdown_timeout)
        .prepare()
        .await
        .expect("standard listener converts to Tokio ownership");
    let address = bound.local_addrs()[0];
    (address, handle, tokio::spawn(bound.serve()))
}

#[cfg(all(target_os = "linux", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listener_that_stops_accepting_drains_what_it_accepted() {
    let (service, started, release) = blocking_service();
    let (address, listener, server) =
        breakable_server(service, std::time::Duration::from_secs(25)).await;
    let client = tokio::task::spawn_blocking(move || request_http1(address));

    tokio::time::timeout(std::time::Duration::from_secs(1), started.notified())
        .await
        .expect("the request reaches the handler");
    break_listener(&listener);
    // The backoff gives up on the first `EINVAL`; this outlasts it with
    // margin, so the listener has certainly failed before the request is let go.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(
        !server.is_finished(),
        "the accepted request must keep draining"
    );

    release.notify_one();
    let response = client.await.expect("client task joins");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.ends_with("ok"), "{response}");
    let error = tokio::time::timeout(std::time::Duration::from_secs(1), server)
        .await
        .expect("the server exits once its connections drain")
        .expect("server task joins")
        .expect_err("the failed listener is reported");
    assert!(
        matches!(
            error,
            crate::Error::Server(crate::server::error::ServerError::Accept {
                address: crate::extract::connection::TransportAddress::Ip(failed),
                ..
            }) if failed == address
        ),
        "{error:?}"
    );
}

/// The deregistration delay is a signal's: a server that can accept nothing
/// has no reason to hold its load balancer's traffic, so the drain of what it
/// accepted, and its timeout, begin at once.
#[cfg(all(target_os = "linux", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listener_that_stops_accepting_waits_out_no_deregistration_delay() {
    let (service, started, _release) = blocking_service();
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .expect("loopback listener binds");
    let address = listener.local_addr().expect("a bound listener");
    let handle = listener.try_clone().expect("listener duplicates");
    let server = tokio::spawn(
        crate::server::Server::new(service)
            .listener(listener)
            .deregistration_delay(std::time::Duration::from_secs(3600))
            .shutdown_timeout(std::time::Duration::from_millis(200))
            .serve(),
    );
    let client = tokio::task::spawn_blocking(move || request_http1(address));
    tokio::time::timeout(std::time::Duration::from_secs(5), started.notified())
        .await
        .expect("the request reaches the handler");

    break_listener(&handle);
    tokio::time::timeout(std::time::Duration::from_secs(5), server)
        .await
        .expect("a failed listener drains at once")
        .expect("server task joins")
        .expect_err("the failed listener is reported");
    client.await.expect("client task joins");
}

#[cfg(all(target_os = "linux", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listener_that_stops_accepting_drains_under_the_shutdown_timeout() {
    let (service, started, _release) = blocking_service();
    let (address, listener, server) =
        breakable_server(service, std::time::Duration::from_millis(200)).await;
    let client = tokio::task::spawn_blocking(move || request_http1(address));

    tokio::time::timeout(std::time::Duration::from_secs(1), started.notified())
        .await
        .expect("the request reaches the handler");
    break_listener(&listener);

    let error = tokio::time::timeout(std::time::Duration::from_secs(2), server)
        .await
        .expect("a request that never finishes is cut at the shutdown timeout")
        .expect("server task joins")
        .expect_err("the failed listener is reported");
    assert!(
        matches!(
            error,
            crate::Error::Server(crate::server::error::ServerError::Accept {
                address: crate::extract::connection::TransportAddress::Ip(failed),
                ..
            }) if failed == address
        ),
        "{error:?}"
    );
    client.await.expect("client task joins");
}

#[cfg(feature = "http2")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http2_prior_knowledge_serves_over_a_real_socket() {
    use http_body_util::{BodyExt as _, Empty};
    use hyper_util::rt::{TokioExecutor, TokioIo};

    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .expect("HTTP/2 handshake completes");
    let connection = tokio::spawn(connection);
    let request = hyper::Request::builder()
        .uri("http://localhost/")
        .body(Empty::<bytes::Bytes>::new())
        .expect("request builds");
    let response = sender
        .send_request(request)
        .await
        .expect("request succeeds");
    let body = response
        .into_body()
        .collect()
        .await
        .expect("response body reads")
        .to_bytes();
    assert_eq!(body, bytes::Bytes::from_static(b"ok"));

    drop(sender);
    connection
        .await
        .expect("client connection task joins")
        .expect("client connection closes cleanly");
    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// An HTTP/2 peer that stops answering is pinged, then disconnected.
///
/// The client is raw bytes rather than hyper's, because hyper's client
/// acknowledges every PING itself: the case under test is a peer that has
/// vanished, which a conforming client cannot play. It opens the connection
/// with no stream, acknowledges the server's SETTINGS so nothing else is owed,
/// and then reads until the server closes.
#[cfg(feature = "http2")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http2_peer_that_never_acknowledges_a_ping_is_disconnected() {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    const SETTINGS: u8 = 0x4;
    const PING: u8 = 0x6;
    const ACK: u8 = 0x1;

    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(test_service())
        .http2(Http2Config::default().keep_alive(Some(Http2KeepAlive::new(
            Duration::from_millis(100),
            Duration::from_millis(100),
        ))))
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    stream
        .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0")
        .await
        .expect("preface and empty SETTINGS send");

    let frames = tokio::time::timeout(Duration::from_secs(10), async {
        let mut seen = Vec::new();
        loop {
            let mut header = [0_u8; 9];
            if stream.read_exact(&mut header).await.is_err() {
                return seen;
            }
            let length =
                usize::from(header[0]) << 16 | usize::from(header[1]) << 8 | usize::from(header[2]);
            let mut payload = vec![0_u8; length];
            if stream.read_exact(&mut payload).await.is_err() {
                return seen;
            }
            let (kind, flags) = (header[3], header[4]);
            if kind == SETTINGS && flags & ACK == 0 {
                stream
                    .write_all(&[0, 0, 0, SETTINGS, ACK, 0, 0, 0, 0])
                    .await
                    .expect("SETTINGS acknowledgement sends");
            }
            seen.push((kind, flags));
        }
    })
    .await
    .expect("the server closes a connection whose PING goes unanswered");

    assert!(
        frames.contains(&(PING, 0)),
        "the server pinged the silent peer before closing: {frames:?}"
    );

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// The header-read or HTTP/2 idle timeout the silent-connection cases configure.
///
/// Short, so a case that passes is quick, and far below
/// [`SILENT_CONNECTION_BOUND`], so one that fails is not a slow pass.
#[cfg(any(feature = "http1", feature = "http2"))]
const HEAD_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(200);

/// How long a silent-connection case waits for the server to close it.
#[cfg(any(feature = "http1", feature = "http2"))]
const SILENT_CONNECTION_BOUND: std::time::Duration = std::time::Duration::from_secs(5);

/// The first-head deadline is the header-read timeout counted from accept, and
/// there is none when the timeout is disabled or would overflow the clock.
#[cfg(feature = "http1")]
#[test]
fn the_first_head_deadline_counts_the_header_read_timeout_from_accept() {
    use std::time::Duration;
    use tokio::time::Instant;

    let accepted = Instant::now();
    let deadline = |timeout| {
        Http1Config::default()
            .header_read_timeout(timeout)
            .first_head_deadline(accepted)
    };

    assert_eq!(deadline(Some(HEAD_TIMEOUT)), Some(accepted + HEAD_TIMEOUT));
    assert_eq!(deadline(None), None);
    assert_eq!(deadline(Some(Duration::MAX)), None);
}

/// HTTP/2's share of the first-head deadline is its idle timeout counted from
/// accept, with the same two cases of none.
#[cfg(feature = "http2")]
#[test]
fn the_http2_first_head_deadline_counts_the_idle_timeout_from_accept() {
    use std::time::Duration;
    use tokio::time::Instant;

    let accepted = Instant::now();
    let deadline = |timeout| {
        Http2Config::default()
            .idle_timeout(timeout)
            .first_head_deadline(accepted)
    };

    assert_eq!(deadline(Some(HEAD_TIMEOUT)), Some(accepted + HEAD_TIMEOUT));
    assert_eq!(deadline(None), None);
    assert_eq!(deadline(Some(Duration::MAX)), None);
}

/// With both protocols compiled, a connection's first-head deadline is the
/// earlier of the header-read and idle deadlines, either alone when the other
/// is disabled, and none when both are.
#[cfg(all(feature = "http1", feature = "http2"))]
#[test]
fn the_first_head_deadline_is_the_earlier_of_both_protocols() {
    use std::num::NonZeroUsize;
    use tokio::time::Instant;

    let accepted = Instant::now();
    let later = HEAD_TIMEOUT * 2;
    let deadline = |header_read, idle| {
        let config = super::TransportConfig {
            http1: Http1Config::default().header_read_timeout(header_read),
            http2: Http2Config::default().idle_timeout(idle),
            #[cfg(feature = "tls")]
            tls: None,
            shutdown_timeout: std::time::Duration::from_secs(25),
            max_connections: NonZeroUsize::MIN,
            request_body_idle_timeout: None,
        };
        crate::server::connection::first_head_deadline(&config, accepted)
    };

    let first = Some(accepted + HEAD_TIMEOUT);
    assert_eq!(deadline(Some(HEAD_TIMEOUT), Some(later)), first);
    assert_eq!(deadline(Some(later), Some(HEAD_TIMEOUT)), first);
    assert_eq!(deadline(None, Some(HEAD_TIMEOUT)), first);
    assert_eq!(deadline(Some(HEAD_TIMEOUT), None), first);
    assert_eq!(deadline(None, None), None);
}

/// Every silent connection gets its whole first-head window on the clock the
/// server sleeps on, however far a paused clock has auto-advanced past real
/// time before it was accepted.
#[cfg(feature = "http1")]
#[tokio::test(start_paused = true)]
async fn each_silent_connection_on_a_paused_clock_is_held_for_the_whole_first_head_window() {
    use std::time::Duration;

    let window = Duration::from_secs(30);
    let server = crate::server::Server::new(test_service())
        .http1(Http1Config::default().header_read_timeout(Some(window)));

    for connection in 1..=3 {
        let (_client, io) = tokio::io::duplex(4096);
        let accepted = tokio::time::Instant::now();
        let _ = server
            .serve_io(io, documentation_peer())
            .expect("the configuration is accepted")
            .await;
        let held = accepted.elapsed();
        assert!(
            held >= window && held < window + Duration::from_secs(1),
            "connection {connection} was closed after {held:?}, not at its {window:?} window"
        );
    }
}

/// The idle timeout the `Streams::idle` cases wait out, on a paused clock.
#[cfg(feature = "http2")]
const IDLE: std::time::Duration = std::time::Duration::from_secs(10);

/// Streams that have opened and closed one stream, and the instant the idle
/// wait over them started, which is when that stream closed.
#[cfg(feature = "http2")]
fn quiet_streams() -> (
    std::sync::Arc<crate::server::protocol::http2::Streams>,
    tokio::task::JoinHandle<tokio::time::Instant>,
    tokio::time::Instant,
) {
    let streams = std::sync::Arc::new(crate::server::protocol::http2::Streams::default());
    drop(streams.open());
    let started = tokio::time::Instant::now();
    let waiting = std::sync::Arc::clone(&streams);
    let idle = tokio::spawn(async move {
        waiting.idle(Some(IDLE)).await;
        tokio::time::Instant::now()
    });
    (streams, idle, started)
}

/// A stream that opens and finishes inside the idle wait restarts the idle
/// period from its close, so the connection idles a whole timeout after its
/// last stream and no longer.
#[cfg(feature = "http2")]
#[tokio::test(start_paused = true)]
async fn a_stream_finished_during_the_idle_wait_restarts_it_from_its_close() {
    let (streams, idle, started) = quiet_streams();

    tokio::time::sleep(IDLE * 2 / 5).await;
    drop(streams.open());
    let closed = tokio::time::Instant::now();

    let idled = idle.await.expect("the idle wait does not panic");
    assert_eq!(idled - started, closed - started + IDLE);
}

/// A stream that opens inside the idle wait and is still in flight when the
/// wait's timer ends holds the connection until a whole timeout after it
/// closes.
#[cfg(feature = "http2")]
#[tokio::test(start_paused = true)]
async fn a_stream_opened_during_the_idle_wait_holds_it_until_the_stream_closes() {
    let (streams, idle, started) = quiet_streams();

    tokio::time::sleep(IDLE * 2 / 5).await;
    let in_flight = streams.open();
    tokio::time::sleep(IDLE * 3).await;
    assert!(
        !idle.is_finished(),
        "a connection with a stream in flight is not idle"
    );
    drop(in_flight);
    let closed = tokio::time::Instant::now();

    let idled = idle.await.expect("the idle wait does not panic");
    assert_eq!(idled - started, closed - started + IDLE);
}

/// A counted response body reports its inner body's end and size, so hyper
/// still ends an empty HTTP/2 response on its HEADERS frame.
#[cfg(feature = "http2")]
#[test]
fn a_counted_body_reports_its_inner_end_and_size() {
    use hyper::body::Body as _;

    use crate::{http::body::Body, server::connection::Counted};

    let counted = |body| Counted {
        body,
        _in_flight: None,
    };

    let empty = counted(Body::empty());
    assert!(empty.is_end_stream(), "an empty body is over");
    assert_eq!(empty.size_hint().exact(), Some(0));

    let full = counted(Body::from("abc"));
    assert!(
        !full.is_end_stream(),
        "a body with a frame left is not over"
    );
    assert_eq!(full.size_hint().exact(), Some(3));
}

/// A plaintext server whose header-read timeout is [`HEAD_TIMEOUT`].
#[cfg(feature = "http1")]
async fn head_timed_server() -> (
    std::net::SocketAddr,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
) {
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(test_service())
        .http1(Http1Config::default().header_read_timeout(Some(HEAD_TIMEOUT)))
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    (address, shutdown_sender, tokio::spawn(bound.serve()))
}

/// Reads `stream` until the server closes it, failing past
/// [`SILENT_CONNECTION_BOUND`].
///
/// The read's own result is discarded: a closed connection reports zero bytes
/// and a reset one an error, and both are the server letting go of it.
#[cfg(any(feature = "http1", feature = "http2"))]
async fn assert_server_closes(stream: &mut (impl tokio::io::AsyncRead + Unpin), case: &str) {
    use tokio::io::AsyncReadExt as _;

    let mut discarded = Vec::new();
    let closed =
        tokio::time::timeout(SILENT_CONNECTION_BOUND, stream.read_to_end(&mut discarded)).await;
    assert!(
        closed.is_ok(),
        "{case}: the server still holds the connection {SILENT_CONNECTION_BOUND:?} after \
         accepting it, past a {HEAD_TIMEOUT:?} timeout"
    );
}

/// A connection that never sends a byte is closed at the header-read timeout.
///
/// With both protocols compiled and no ALPN, hyper-util reads the first bytes
/// to choose a codec, and hyper's own header-read timer only starts once that
/// codec runs -- so the wait before it, which is the whole of this
/// connection's life, had no timer, and it held a `max_connections` permit for
/// as long as the client kept the socket open.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_that_never_speaks_is_closed_at_the_header_read_timeout() {
    let (address, shutdown_sender, server) = head_timed_server().await;

    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    assert_server_closes(&mut stream, "a silent connection").await;

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A connection that stops inside the HTTP/2 preface is closed the same way.
///
/// `PRI` is a prefix of the preface, so the protocol sniff can decide nothing
/// from it and waits for the rest, which never comes.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_that_stops_inside_the_http2_preface_is_closed() {
    use tokio::io::AsyncWriteExt as _;

    let (address, shutdown_sender, server) = head_timed_server().await;

    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    stream.write_all(b"PRI").await.expect("the prefix writes");
    assert_server_closes(&mut stream, "a connection stopped inside the preface").await;

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// An HTTP/2 connection that finishes its preface and opens no stream is
/// closed at the header-read timeout.
///
/// hyper's client answers every PING itself, which is the peer the issue
/// describes: keep-alive cannot tell it from a live one, and HTTP/2 has no
/// header-read timer of its own, so the first request head is what it is held
/// to.
#[cfg(all(feature = "http1", feature = "http2"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http2_connection_that_opens_no_stream_is_closed() {
    use hyper_util::rt::{TokioExecutor, TokioIo};

    let (address, shutdown_sender, server) = head_timed_server().await;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let (sender, connection) = hyper::client::conn::http2::handshake::<
        _,
        _,
        http_body_util::Empty<bytes::Bytes>,
    >(TokioExecutor::new(), TokioIo::new(stream))
    .await
    .expect("HTTP/2 handshake completes");
    // The connection future ends once the server closes the socket, whatever
    // it reports doing so.
    let closed = tokio::time::timeout(SILENT_CONNECTION_BOUND, connection).await;
    assert!(
        closed.is_ok(),
        "an HTTP/2 connection with no stream is still held {SILENT_CONNECTION_BOUND:?} after \
         accepting it, past a {HEAD_TIMEOUT:?} header-read timeout"
    );
    drop(sender);

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// With the header-read timeout disabled, an HTTP/2 connection that finishes
/// its preface and opens no stream is closed at the HTTP/2 idle timeout: no
/// stream is in flight from accept, so the idle timeout bounds the first head
/// as well.
#[cfg(all(feature = "http1", feature = "http2"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http2_connection_that_opens_no_stream_is_closed_at_the_idle_timeout() {
    use hyper_util::rt::{TokioExecutor, TokioIo};

    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(test_service())
        .http1(Http1Config::default().header_read_timeout(None))
        .http2(Http2Config::default().idle_timeout(Some(HEAD_TIMEOUT)))
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let (sender, connection) = hyper::client::conn::http2::handshake::<
        _,
        _,
        http_body_util::Empty<bytes::Bytes>,
    >(TokioExecutor::new(), TokioIo::new(stream))
    .await
    .expect("HTTP/2 handshake completes");
    let closed = tokio::time::timeout(SILENT_CONNECTION_BOUND, connection).await;
    assert!(
        closed.is_ok(),
        "an HTTP/2 connection with no stream is still held {SILENT_CONNECTION_BOUND:?} after \
         accepting it, past a {HEAD_TIMEOUT:?} idle timeout and no header-read timeout"
    );
    drop(sender);

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// The bound is on the first request head only: a connection that produced one
/// in time is not closed when the timeout passes.
///
/// HTTP/2 rather than HTTP/1, since an idle HTTP/1 connection is held to the
/// header-read timeout between requests by hyper itself; an HTTP/2 one is held
/// only to its idle timeout, 30 s by default, so a second request long after
/// the first still finds the connection open only if the bound stopped at the
/// first head.
#[cfg(all(feature = "http1", feature = "http2"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_that_sent_a_request_outlives_the_header_read_timeout() {
    use http_body_util::Empty;
    use hyper_util::rt::{TokioExecutor, TokioIo};

    let (address, shutdown_sender, server) = head_timed_server().await;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .expect("HTTP/2 handshake completes");
    let connection = tokio::spawn(connection);
    let request = || {
        hyper::Request::builder()
            .uri("http://localhost/")
            .body(Empty::<bytes::Bytes>::new())
            .expect("request builds")
    };

    sender
        .send_request(request())
        .await
        .expect("the first request succeeds");
    tokio::time::sleep(HEAD_TIMEOUT * 3).await;
    sender
        .send_request(request())
        .await
        .expect("the connection survives its header-read timeout once a request arrived");

    drop(sender);
    connection.abort();
    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A plaintext server whose HTTP/2 idle timeout is [`HEAD_TIMEOUT`], serving
/// `service`.
#[cfg(feature = "http2")]
async fn idle_timed_server(
    service: crate::router::service::Service<()>,
    http2: Http2Config,
) -> (
    std::net::SocketAddr,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
) {
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(service)
        .http2(http2.idle_timeout(Some(HEAD_TIMEOUT)))
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    (address, shutdown_sender, tokio::spawn(bound.serve()))
}

/// An HTTP/2 connection that answers every PING and opens no stream after its
/// first is sent a GOAWAY and closed at the idle timeout.
///
/// Raw bytes rather than hyper's client, so the frames the server sent can be
/// read: the GOAWAY is what tells a conforming client not to open another
/// stream on a connection about to close. The one request is a HEADERS frame
/// of three static-table indices -- `GET`, `http` and `/` -- ending its stream.
/// Keep-alive pings every 50 ms and the client acknowledges each, which is the
/// peer keep-alive cannot tell from a live one.
#[cfg(feature = "http2")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_http2_connection_that_answers_pings_is_sent_a_goaway_and_closed() {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    const HEADERS: u8 = 0x1;
    const SETTINGS: u8 = 0x4;
    const PING: u8 = 0x6;
    const GOAWAY: u8 = 0x7;
    const ACK: u8 = 0x1;

    let keep_alive = Http2KeepAlive::new(Duration::from_millis(50), Duration::from_secs(1));
    let (address, shutdown_sender, server) = idle_timed_server(
        test_service(),
        Http2Config::default().keep_alive(Some(keep_alive)),
    )
    .await;

    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    stream
        .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0")
        .await
        .expect("preface and empty SETTINGS send");
    stream
        .write_all(&[0, 0, 3, HEADERS, 0x5, 0, 0, 0, 1, 0x82, 0x86, 0x84])
        .await
        .expect("one request sends");

    let frames = tokio::time::timeout(SILENT_CONNECTION_BOUND, async {
        let mut seen = Vec::new();
        loop {
            let mut header = [0_u8; 9];
            if stream.read_exact(&mut header).await.is_err() {
                return seen;
            }
            let length =
                usize::from(header[0]) << 16 | usize::from(header[1]) << 8 | usize::from(header[2]);
            let mut payload = vec![0_u8; length];
            if stream.read_exact(&mut payload).await.is_err() {
                return seen;
            }
            let (kind, flags) = (header[3], header[4]);
            if kind == SETTINGS && flags & ACK == 0 {
                stream
                    .write_all(&[0, 0, 0, SETTINGS, ACK, 0, 0, 0, 0])
                    .await
                    .expect("SETTINGS acknowledgement sends");
            }
            if kind == PING && flags & ACK == 0 {
                let mut ack = vec![0, 0, 8, PING, ACK, 0, 0, 0, 0];
                ack.extend_from_slice(&payload);
                // The server may already have closed; the read below says so.
                let _ = stream.write_all(&ack).await;
            }
            seen.push(kind);
        }
    })
    .await
    .expect("the server closes a connection that holds no stream past its idle timeout");

    let answered = frames
        .iter()
        .position(|kind| *kind == HEADERS)
        .expect("the request was answered before the connection idled");
    let goaway = frames
        .iter()
        .rposition(|kind| *kind == GOAWAY)
        .expect("the server sent a GOAWAY before closing");
    assert!(answered < goaway, "{frames:?}");

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A stream is in flight until its response body ends, not only while its
/// handler runs: a body that outlasts the idle timeout keeps the connection
/// open for the next request.
#[cfg(feature = "http2")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_response_body_that_outlasts_the_idle_timeout_holds_the_connection() {
    use http_body_util::{BodyExt as _, Empty};
    use hyper_util::rt::{TokioExecutor, TokioIo};

    let (service, release) = held_body_service();
    let (address, shutdown_sender, server) =
        idle_timed_server(service, Http2Config::default()).await;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .expect("HTTP/2 handshake completes");
    let connection = tokio::spawn(connection);
    let request = || {
        hyper::Request::builder()
            .uri("http://localhost/")
            .body(Empty::<bytes::Bytes>::new())
            .expect("request builds")
    };

    let held = sender
        .send_request(request())
        .await
        .expect("the held response's head arrives");
    tokio::time::sleep(HEAD_TIMEOUT * 3).await;
    let _ = release.send(());
    let body = held
        .into_body()
        .collect()
        .await
        .expect("the held body finishes")
        .to_bytes();
    assert_eq!(body, bytes::Bytes::from_static(b"ok"));
    sender
        .send_request(request())
        .await
        .expect("the connection was not idle while the body was in flight");

    drop(sender);
    connection.abort();
    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A build without HTTP/1 has no header-read timeout, so the HTTP/2 idle
/// timeout bounds a connection's wait for its first request head instead.
#[cfg(all(feature = "http2", not(feature = "http1")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http2_only_connection_that_never_speaks_is_closed_at_the_idle_timeout() {
    let (address, shutdown_sender, server) =
        idle_timed_server(test_service(), Http2Config::default()).await;

    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    assert_server_closes(&mut stream, "a silent HTTP/2-only connection").await;

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A stream the server is serving when shutdown starts is answered before the
/// connection closes.
///
/// The client must have taken the response in hand before the GOAWAY reaches
/// it, which hyper's does late: its dispatch task hands the request to `h2`,
/// and only on its next run spawns the future that awaits the response. That
/// run first checks whether the connection can open another stream, and gives
/// up on any GOAWAY already received, failing a request the server is still
/// serving with `GoAway(NO_ERROR, Remote)`. The task reads its next request
/// only after that run, so an answered probe on the same connection shows the
/// response is awaited before shutdown is triggered.
#[cfg(feature = "http2")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_drains_an_active_http2_stream() {
    use http_body_util::{BodyExt as _, Empty};
    use hyper_util::rt::{TokioExecutor, TokioIo};

    const PROBE: &str = "/probe";

    let started = std::sync::Arc::new(tokio::sync::Notify::new());
    let release = std::sync::Arc::new(tokio::sync::Notify::new());
    // `blocking_service`, except that the probe is answered at once.
    let service: crate::router::service::Service<()> = {
        let started = std::sync::Arc::clone(&started);
        let release = std::sync::Arc::clone(&release);
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        crate::router::service::Service::new(document, move |request: crate::http::Request| {
            let held = (request.uri().path() != PROBE).then(|| {
                (
                    std::sync::Arc::clone(&started),
                    std::sync::Arc::clone(&release),
                )
            });
            async move {
                if let Some((started, release)) = held {
                    started.notify_one();
                    release.notified().await;
                }
                crate::http::Response::new(crate::http::body::Body::from_bytes(
                    bytes::Bytes::from_static(b"ok"),
                ))
            }
        })
    };
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .expect("HTTP/2 handshake completes");
    let connection = tokio::spawn(connection);
    let request = |path: &str| {
        hyper::Request::builder()
            .uri(format!("http://localhost{path}"))
            .body(Empty::<bytes::Bytes>::new())
            .expect("request builds")
    };
    let mut probe = sender.clone();
    let drained = tokio::spawn(async move {
        sender
            .send_request(request("/"))
            .await
            .expect("request succeeds")
            .into_body()
            .collect()
            .await
            .expect("response body reads")
            .to_bytes()
    });

    tokio::time::timeout(std::time::Duration::from_secs(1), started.notified())
        .await
        .expect("the stream reaches the handler");
    probe
        .send_request(request(PROBE))
        .await
        .expect("the probe is answered before shutdown");
    drop(probe);
    let _ = shutdown_sender.send(());
    tokio::task::yield_now().await;
    assert!(
        !server.is_finished(),
        "the active stream must keep draining"
    );

    release.notify_one();
    assert_eq!(
        drained.await.expect("request task joins"),
        bytes::Bytes::from_static(b"ok")
    );
    connection
        .await
        .expect("client connection task joins")
        .expect("client connection closes cleanly");
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

#[cfg(feature = "tls")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_cancels_an_incomplete_tls_handshake() {
    use std::{num::NonZeroUsize, sync::Arc};

    let identity = server_identity();

    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("loopback listener binds");
    let address = listener.local_addr().expect("listener has an address");
    let client = tokio::spawn(tokio::net::TcpStream::connect(address));
    let (stream, peer_addr) = listener.accept().await.expect("server accepts");
    let _client = client
        .await
        .expect("client task joins")
        .expect("client connects");
    let config = super::TransportConfig {
        #[cfg(feature = "http1")]
        http1: super::Http1Config::default(),
        #[cfg(feature = "http2")]
        http2: super::Http2Config::default(),
        tls: Some(
            crate::server::tls::TlsConfig::from_pem(
                identity.certificate.as_bytes(),
                identity.key.as_bytes(),
            )
            .expect("TLS identity parses")
            .build()
            .expect("TLS config builds"),
        ),
        shutdown_timeout: std::time::Duration::from_secs(25),
        max_connections: NonZeroUsize::new(1).expect("one is non-zero"),
        request_body_idle_timeout: None,
    };
    let (stop_sender, stop_receiver) = tokio::sync::watch::channel(super::Lifecycle::Running);
    let mut connection = tokio::spawn(crate::server::connection::serve_connection(
        stream,
        crate::extract::connection::TransportAddress::from(peer_addr).into(),
        address.into(),
        Arc::new(test_service()),
        config,
        stop_receiver,
    ));

    tokio::task::yield_now().await;
    stop_sender.send_replace(super::Lifecycle::Draining);
    if tokio::time::timeout(std::time::Duration::from_secs(1), &mut connection)
        .await
        .is_err()
    {
        connection.abort();
        let _ = connection.await;
        panic!("the incomplete TLS handshake blocked shutdown");
    }
}

/// A completed TLS handshake that then says nothing does not hold the drain.
///
/// The case above covers a handshake that never finished. This is the one that
/// finished and fell silent: a pooled client's speculative pre-connect, or a
/// scanner that opens a socket and stops. It is a connection with nothing in
/// flight, so a drain must not wait for it.
///
/// It is the pin's failure mode, which is why it sits under the `http2` gate
/// and not under `tls` alone. hyper's HTTP/2 server cannot finish a graceful
/// shutdown before the client preface arrives -- `graceful_shutdown` in
/// `State::Handshaking` only sets `close_pending` (`hyper` 1.11.0
/// `src/proto/h2/server.rs`) -- so a connection pinned to `h2` the moment its
/// handshake ended stays `Pending`, the accept loop's drain never finishes,
/// `serve` waits out its whole shutdown timeout and returns
/// `Stopped::TimedOut`. Deriving the protocol from the first bytes had no such
/// window: the driver owned the wait and cancelled its own read.
///
/// The client stream is held open across the assertion on purpose. Dropping it
/// would close the socket, complete the connection through EOF, and pass
/// whatever the server does with a client that stays.
#[cfg(all(feature = "tls", feature = "http2"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_drains_a_tls_connection_that_never_speaks() {
    use tokio_rustls::rustls::pki_types::ServerName;

    let (address, authority, shutdown_sender, server) = tls_server(test_service()).await;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let client = alpn_connector(authority.as_bytes(), &[b"h2"])
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            stream,
        )
        .await
        .expect("the h2 handshake succeeds");

    let _ = shutdown_sender.send(());
    // Well inside `DEFAULT_SHUTDOWN_TIMEOUT`, so waiting the timeout out reads
    // as this failing rather than as a slow drain.
    tokio::time::timeout(std::time::Duration::from_secs(5), server)
        .await
        .expect("the drain completes rather than waiting out the shutdown timeout")
        .expect("server task joins")
        .expect("server exits cleanly");

    drop(client);
}

#[cfg(feature = "tls")]
#[test]
fn mutual_tls_is_merged_into_every_security_alternative() {
    use kynos_openapi::{
        Document, Info, Method, Operation, PathItem, PathTemplate, SecurityRequirement, SpecVersion,
    };

    let mut document = Document::new(SpecVersion::V3_1, Info::new("Test", "1"));
    let mut operation = Operation::new("get_test");
    operation.security = Some(vec![SecurityRequirement::scheme("Bearer")]);
    let mut item = PathItem::new();
    item.set_operation(Method::Get, operation);
    document.paths.insert(
        &PathTemplate::parse("/test").expect("valid test path"),
        item,
    );

    crate::server::tls::document::apply_mutual_tls(&mut document)
        .expect("first contribution works");
    crate::server::tls::document::apply_mutual_tls(&mut document)
        .expect("contribution is idempotent");

    assert_eq!(document.security.len(), 1);
    assert!(
        document.security[0]
            .0
            .contains_key(crate::server::tls::document::MUTUAL_TLS_NAME)
    );
    let path = document
        .paths
        .get(&PathTemplate::parse("/test").expect("valid test path"))
        .expect("path exists");
    let requirements = path
        .get
        .as_ref()
        .and_then(|operation| operation.security.as_ref())
        .expect("operation overrides security");
    assert_eq!(requirements.len(), 1);
    assert!(requirements[0].0.contains_key("Bearer"));
    assert!(
        requirements[0]
            .0
            .contains_key(crate::server::tls::document::MUTUAL_TLS_NAME)
    );
}

#[cfg(feature = "tls")]
#[test]
fn mutual_tls_rejects_an_existing_incompatible_component() {
    use kynos_openapi::{ComponentName, Document, Info, SecurityScheme, SpecVersion};

    let mut document = Document::new(SpecVersion::V3_1, Info::new("Test", "1"));
    document.components.insert_security_scheme(
        &ComponentName::new(crate::server::tls::document::MUTUAL_TLS_NAME)
            .expect("built-in name is valid"),
        SecurityScheme::basic(),
    );

    assert!(matches!(
        crate::server::tls::document::apply_mutual_tls(&mut document),
        Err(crate::server::error::ServerError::MutualTlsConflict)
    ));
    assert_eq!(
        document.security,
        [] as [kynos_openapi::SecurityRequirement; 0]
    );
}

/// Mutual TLS adds itself to the document `prepare` hands the bound server,
/// which it cannot do to a service a `serve_io` connection still shares, so
/// `prepare` refuses before binding rather than serve two documents under one
/// description.
#[cfg(feature = "tls")]
#[tokio::test]
async fn mutual_tls_refuses_a_service_a_connection_still_shares() {
    let issued = authority();
    let client_authentication =
        crate::server::tls::ClientCertificateConfig::from_pem_roots(issued.certificate.as_bytes())
            .expect("CA parses");
    let tls = crate::server::tls::TlsConfig::from_pem(
        issued.server.certificate.as_bytes(),
        issued.server.key.as_bytes(),
    )
    .expect("server identity parses")
    .require_client_certificate(client_authentication);

    let server = crate::server::Server::new(test_service());
    let (_client, io) = tokio::io::duplex(64);
    let connection = server
        .serve_io(io, documentation_peer())
        .expect("the default configuration is accepted");
    let error = server
        .tls(tls)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect_err("a shared service cannot gain mutual TLS");

    assert!(matches!(
        error,
        crate::Error::Server(crate::server::error::ServerError::InvalidConfiguration(
            "mutual TLS adds itself to the document, so no serve_io connection may still share the service"
        ))
    ));
    drop(connection);
}

/// A clone of the service shares its mounted reference, which mutual TLS
/// would render again behind the clone's own document, so `prepare` refuses
/// before binding; without a reference the clone keeps its own document.
#[cfg(all(feature = "tls", feature = "docs"))]
#[tokio::test]
async fn mutual_tls_refuses_a_service_a_clone_shares_a_reference_with() {
    let issued = authority();
    let tls = || {
        let client_authentication = crate::server::tls::ClientCertificateConfig::from_pem_roots(
            issued.certificate.as_bytes(),
        )
        .expect("CA parses");
        crate::server::tls::TlsConfig::from_pem(
            issued.server.certificate.as_bytes(),
            issued.server.key.as_bytes(),
        )
        .expect("server identity parses")
        .require_client_certificate(client_authentication)
    };
    let referenced = crate::Router::<()>::new()
        .docs(crate::router::docs::Docs::scalar())
        .build(())
        .expect("a describable router");
    let clone = referenced.clone();

    let error = crate::server::Server::new(referenced)
        .tls(tls())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect_err("a clone still serves the reference");
    assert!(matches!(error, crate::Error::DescriptionShared), "{error}");
    drop(clone);

    let unreferenced = crate::Router::<()>::new()
        .build(())
        .expect("a describable router");
    let clone = unreferenced.clone();
    let bound = crate::server::Server::new(unreferenced)
        .tls(tls())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .prepare()
        .await
        .expect("no reference to share");
    let declares_mutual_tls = |document: &kynos_openapi::Document| {
        document
            .to_json()
            .expect("a serializable document")
            .contains(crate::server::tls::document::MUTUAL_TLS_NAME)
    };
    assert!(declares_mutual_tls(bound.openapi()));
    assert!(!declares_mutual_tls(clone.openapi()));
}

/// A mounted reference serves the description the bound server reports,
/// mutual TLS included.
///
/// `prepare` adds the scheme after `Router::build` rendered the reference, so
/// this is the one edit a reference can only carry if the served bytes follow
/// the document. Here rather than in `tests/docs.rs` because the bound server
/// hands its service to nothing public short of a mutual-TLS handshake.
#[cfg(all(feature = "tls", feature = "docs"))]
#[tokio::test]
async fn a_mounted_reference_serves_the_mutual_tls_the_bound_server_reports() {
    use http_body_util::BodyExt as _;

    let issued = authority();
    let client_authentication =
        crate::server::tls::ClientCertificateConfig::from_pem_roots(issued.certificate.as_bytes())
            .expect("CA parses");
    let tls = crate::server::tls::TlsConfig::from_pem(
        issued.server.certificate.as_bytes(),
        issued.server.key.as_bytes(),
    )
    .expect("server identity parses")
    .require_client_certificate(client_authentication);
    let service = crate::Router::<()>::new()
        .docs(crate::router::docs::Docs::scalar())
        .build(())
        .expect("a describable router");

    let bound = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .tls(tls)
        .prepare()
        .await
        .expect("TLS listener prepares");
    let expected = bound.openapi().to_json().expect("a serializable document");
    assert!(
        expected.contains(crate::server::tls::document::MUTUAL_TLS_NAME),
        "the premise of this case is that the bound document declares mutual TLS"
    );

    let request = hyper::Request::get("/openapi.json")
        .body(crate::http::body::Body::empty())
        .expect("request builds");
    let reply = bound.service.call(request).await;
    let served = reply
        .into_body()
        .collect()
        .await
        .expect("a buffered description")
        .to_bytes();

    assert_eq!(String::from_utf8_lossy(&served), expected);
}

#[cfg(all(feature = "tls", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Long because it is one scenario end to end: a CA, a server identity, a client
// identity, a real socket and a verified round trip. Splitting it would put the
// setup out of sight of the assertion that depends on it.
#[expect(clippy::too_many_lines)]
async fn mutual_tls_serves_a_verified_client_over_a_real_socket() {
    use http_body_util::{BodyExt as _, Empty};
    use hyper_util::rt::TokioIo;
    use tokio_rustls::rustls::pki_types::{
        CertificateDer, PrivateKeyDer, ServerName, pem::PemObject as _,
    };

    let issued = authority();
    let ca = issued.certificate.as_bytes();

    let client_authentication =
        crate::server::tls::ClientCertificateConfig::from_pem_roots(ca).expect("CA parses");
    let tls = crate::server::tls::TlsConfig::from_pem(
        issued.server.certificate.as_bytes(),
        issued.server.key.as_bytes(),
    )
    .expect("server identity parses")
    .require_client_certificate(client_authentication);
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .tls(tls)
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("TLS listener prepares");
    assert!(
        bound.openapi().security[0]
            .0
            .contains_key(crate::server::tls::document::MUTUAL_TLS_NAME)
    );
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let anonymous_connector = tokio_rustls::TlsConnector::from(std::sync::Arc::new(
        client_config_builder()
            .with_root_certificates(trust_anchors(ca))
            .with_no_client_auth(),
    ));
    let anonymous_stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts anonymous socket");
    if let Ok(stream) = anonymous_connector
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            anonymous_stream,
        )
        .await
    {
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .expect("client-side handshake can precede the server alert");
        let connection = tokio::spawn(connection);
        let request = hyper::Request::builder()
            .uri("/")
            .header(hyper::header::HOST, "localhost")
            .body(Empty::<bytes::Bytes>::new())
            .expect("request builds");
        assert!(
            sender.send_request(request).await.is_err(),
            "a client without a certificate must not exchange HTTP"
        );
        connection.abort();
    }

    let client_certificates = CertificateDer::pem_slice_iter(issued.client.certificate.as_bytes())
        .collect::<std::result::Result<Vec<_>, _>>()
        .expect("client chain parses");
    let client_key =
        PrivateKeyDer::from_pem_slice(issued.client.key.as_bytes()).expect("client key parses");
    let mut client_config = client_config_builder()
        .with_root_certificates(trust_anchors(ca))
        .with_client_auth_cert(client_certificates, client_key)
        .expect("client identity is valid");
    client_config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let connector = tokio_rustls::TlsConnector::from(std::sync::Arc::new(client_config));
    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let stream = connector
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            stream,
        )
        .await
        .expect("mutual TLS handshake succeeds");
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .expect("HTTP/1 handshake completes");
    let connection = tokio::spawn(connection);
    let request = hyper::Request::builder()
        .uri("/")
        .header(hyper::header::HOST, "localhost")
        .body(Empty::<bytes::Bytes>::new())
        .expect("request builds");
    let body = sender
        .send_request(request)
        .await
        .expect("request succeeds")
        .into_body()
        .collect()
        .await
        .expect("response body reads")
        .to_bytes();
    assert_eq!(body, bytes::Bytes::from_static(b"ok"));

    drop(sender);
    connection.abort();
    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A connection that settled on `http/1.1` is served over HTTP/1.
///
/// `serve_http` pins hyper's `auto` driver to the identifier the handshake
/// agreed rather than letting it read a protocol back off the first bytes of
/// the stream, and pinning the wrong half of a two-protocol offer would refuse
/// every client that chose the other -- so each half is served here, under its
/// own protocol's gate rather than under both, since a build carrying one
/// protocol pins that one and is where a mistake in its arm would ship alone.
///
/// The handler reports the ALPN identifier the connection carries alongside the
/// version the request arrived with, so a connection served as the *other*
/// protocol fails the comparison instead of passing it as "served at all".
///
/// Neither half distinguishes a pinned driver from a sniffing one: both answer
/// a client that speaks what it negotiated, and in a build carrying one
/// protocol the sniff can only reach the same answer the pin does.
/// `a_client_contradicting_its_negotiated_protocol_is_refused` is what the pin
/// can fail, and it needs both protocols compiled to say so.
#[cfg(all(feature = "tls", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_serves_a_connection_that_settled_on_http1() {
    use http_body_util::{BodyExt as _, Empty};
    use hyper_util::rt::TokioIo;
    use tokio_rustls::rustls::pki_types::ServerName;

    let (address, authority, shutdown_sender, server) =
        tls_server(negotiated_protocol_service()).await;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let stream = alpn_connector(authority.as_bytes(), &[b"http/1.1"])
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            stream,
        )
        .await
        .expect("the HTTP/1.1 handshake succeeds");
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .expect("HTTP/1 handshake completes");
    let connection = tokio::spawn(connection);
    let request = hyper::Request::builder()
        .uri("/")
        .header(hyper::header::HOST, "localhost")
        .body(Empty::<bytes::Bytes>::new())
        .expect("request builds");
    let response = sender
        .send_request(request)
        .await
        .expect("the request succeeds");
    assert_eq!(response.version(), hyper::Version::HTTP_11);
    let body = response
        .into_body()
        .collect()
        .await
        .expect("response body reads")
        .to_bytes();
    assert_eq!(body, bytes::Bytes::from_static(b"http/1.1 HTTP/1.1"));
    drop(sender);
    connection.abort();

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A connection pinned to HTTP/1.1 by ALPN still upgrades.
///
/// The pin is hyper's own HTTP/1 driver rather than hyper-util's, because
/// hyper-util's upgradeable driver ignores `http1_only` and sniffs; this is the
/// case that fails if the pinned arm serves without upgrades. The plaintext
/// half, which the sniffing driver serves, is `tests/unchecked.rs`'s.
#[cfg(all(feature = "tls", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tls_connection_settled_on_http1_upgrades() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio_rustls::rustls::pki_types::ServerName;

    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Test", "1"),
    );
    let service = crate::router::service::Service::new(
        document,
        |mut request: crate::http::Request| async move {
            let upgrade = hyper::upgrade::on(&mut request);
            tokio::spawn(async move {
                let Ok(upgraded) = upgrade.await else {
                    return;
                };
                let mut io = hyper_util::rt::TokioIo::new(upgraded);
                let mut buffer = [0_u8; 64];
                while let Ok(read @ 1..) = io.read(&mut buffer).await {
                    if io.write_all(&buffer[..read]).await.is_err() {
                        return;
                    }
                }
            });
            let mut response = crate::http::Response::new(crate::http::body::Body::empty());
            *response.status_mut() = http::StatusCode::SWITCHING_PROTOCOLS;
            response.headers_mut().insert(
                http::header::CONNECTION,
                http::HeaderValue::from_static("upgrade"),
            );
            response.headers_mut().insert(
                http::header::UPGRADE,
                http::HeaderValue::from_static("echo"),
            );
            response
        },
    );
    let (address, authority, shutdown_sender, server) = tls_server(service).await;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let mut stream = alpn_connector(authority.as_bytes(), &[b"http/1.1"])
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            stream,
        )
        .await
        .expect("the HTTP/1.1 handshake succeeds");
    stream
        .write_all(
            b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: upgrade\r\nUpgrade: echo\r\n\r\n",
        )
        .await
        .expect("the request head writes");

    // Byte by byte, so nothing past the head is consumed.
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let byte = tokio::time::timeout(std::time::Duration::from_secs(5), stream.read_u8())
            .await
            .expect("the response head arrives")
            .expect("the response head reads");
        head.push(byte);
    }
    assert!(
        head.starts_with(b"HTTP/1.1 101"),
        "not a 101: {}",
        String::from_utf8_lossy(&head)
    );

    stream
        .write_all(b"ping")
        .await
        .expect("the upgraded stream writes");
    let mut echoed = [0_u8; 4];
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        stream.read_exact(&mut echoed),
    )
    .await
    .expect("the echo arrives")
    .expect("the upgraded stream echoes rather than closes");
    assert_eq!(&echoed, b"ping");

    drop(stream);
    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// The other half of the offer: a connection that settled on `h2`.
///
/// Gated on `http2` alone for the reason the HTTP/1 case above gives, and it is
/// the half that matters most there: `h2` is the only identifier an
/// `http2`-only build offers, so nothing else in that build reaches the pin at
/// all.
#[cfg(all(feature = "tls", feature = "http2"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_serves_a_connection_that_settled_on_h2() {
    use http_body_util::{BodyExt as _, Empty};
    use hyper_util::rt::{TokioExecutor, TokioIo};
    use tokio_rustls::rustls::pki_types::ServerName;

    let (address, authority, shutdown_sender, server) =
        tls_server(negotiated_protocol_service()).await;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let stream = alpn_connector(authority.as_bytes(), &[b"h2"])
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            stream,
        )
        .await
        .expect("the h2 handshake succeeds");
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .expect("HTTP/2 handshake completes");
    let connection = tokio::spawn(connection);
    let request = hyper::Request::builder()
        .uri("https://localhost/")
        .body(Empty::<bytes::Bytes>::new())
        .expect("request builds");
    let response = sender
        .send_request(request)
        .await
        .expect("the request succeeds");
    assert_eq!(response.version(), hyper::Version::HTTP_2);
    let body = response
        .into_body()
        .collect()
        .await
        .expect("response body reads")
        .to_bytes();
    assert_eq!(body, bytes::Bytes::from_static(b"h2 HTTP/2.0"));
    drop(sender);
    connection.abort();

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A client that contradicts the protocol it negotiated is refused.
///
/// The whole of what pinning changes. While the driver read the protocol off
/// the first bytes of the stream, a connection that agreed on `h2` during the
/// handshake and then wrote an HTTP/1 request head was answered in HTTP/1 --
/// the wire overruling the handshake, and the connection carrying an ALPN
/// identifier its own traffic contradicts. rustls settled `h2`, so `h2` is what
/// the driver is given, and a request head that is not an HTTP/2 preface is not
/// a request.
///
/// The refusal is asserted as "no HTTP/1 response", not as a particular
/// failure: the driver may answer the malformed preface with a `GOAWAY`, close
/// the connection, or reset it, and all three are the same refusal.
#[cfg(all(feature = "tls", feature = "http1", feature = "http2"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_contradicting_its_negotiated_protocol_is_refused() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio_rustls::rustls::pki_types::ServerName;

    let (address, authority, shutdown_sender, server) =
        tls_server(negotiated_protocol_service()).await;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let mut stream = alpn_connector(authority.as_bytes(), &[b"h2"])
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            stream,
        )
        .await
        .expect("the h2 handshake succeeds");
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .expect("the request head writes");
    stream.flush().await.expect("the request head flushes");

    // The read's own result is discarded: a reset connection reports an error
    // and a closed one reports zero bytes, and both are the same refusal. What
    // the case asserts is what arrived.
    let mut answer = Vec::new();
    let _ = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        stream.read_to_end(&mut answer),
    )
    .await
    .expect("the server answers or closes rather than holding the connection open");
    assert!(
        !answer.starts_with(b"HTTP/1.1"),
        "a connection that negotiated `h2` was served HTTP/1: {}",
        String::from_utf8_lossy(&answer)
    );
    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// One request over an established `stream`, as HTTP/2 when `http2` and as
/// HTTP/1.1 otherwise, and the body the server answered with.
#[cfg(all(feature = "tls", any(feature = "http1", feature = "http2")))]
async fn served_over<S>(stream: S, http2: bool) -> bytes::Bytes
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    use http_body_util::{BodyExt as _, Empty};
    use hyper_util::rt::{TokioExecutor, TokioIo};

    let request = hyper::Request::builder()
        .uri("https://localhost/")
        .header(hyper::header::HOST, "localhost")
        .body(Empty::<bytes::Bytes>::new())
        .expect("request builds");
    let response = if http2 {
        let (mut sender, connection) =
            hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
                .await
                .expect("HTTP/2 handshake completes");
        tokio::spawn(connection);
        sender.send_request(request).await
    } else {
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .expect("HTTP/1 handshake completes");
        tokio::spawn(connection);
        sender.send_request(request).await
    };
    response
        .expect("the request succeeds")
        .into_body()
        .collect()
        .await
        .expect("response body reads")
        .to_bytes()
}

/// Offered both identifiers, in the order that puts HTTP/1.1 first, the
/// server settles on `h2`: its own preference decides, and the connection is
/// then served as HTTP/2.
#[cfg(all(feature = "tls", feature = "http1", feature = "http2"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_offering_both_protocols_is_served_h2() {
    use tokio_rustls::rustls::pki_types::ServerName;

    let (address, authority, shutdown_sender, server) =
        tls_server(negotiated_protocol_service()).await;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let stream = alpn_connector(authority.as_bytes(), &[b"http/1.1", b"h2"])
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            stream,
        )
        .await
        .expect("the handshake succeeds");
    assert_eq!(stream.get_ref().1.alpn_protocol(), Some(&b"h2"[..]));
    assert_eq!(
        served_over(stream, true).await,
        bytes::Bytes::from_static(b"h2 HTTP/2.0")
    );

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A client offering no ALPN identifier settles nothing, so the server reads
/// the protocol off the first bytes, as on a plaintext listener: an HTTP/1.1
/// request is served as one, and so is an HTTP/2 preface sent with no
/// negotiation at all.
#[cfg(all(feature = "tls", any(feature = "http1", feature = "http2")))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_offering_no_protocol_is_served_what_it_speaks() {
    use tokio_rustls::rustls::pki_types::ServerName;

    let (address, authority, shutdown_sender, server) =
        tls_server(negotiated_protocol_service()).await;

    for (http2, expected) in [
        #[cfg(feature = "http1")]
        (false, "none HTTP/1.1"),
        #[cfg(feature = "http2")]
        (true, "none HTTP/2.0"),
    ] {
        let stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        let stream = alpn_connector(authority.as_bytes(), &[])
            .connect(
                ServerName::try_from("localhost").expect("valid DNS name"),
                stream,
            )
            .await
            .expect("the handshake succeeds");
        assert_eq!(stream.get_ref().1.alpn_protocol(), None);
        assert_eq!(
            served_over(stream, http2).await,
            bytes::Bytes::from(expected),
            "HTTP/2: {http2}"
        );
    }

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// The certificate a handshake presents is the one registered for the name
/// the client sent: each name its own leaf, a certificate registered under
/// two names presented for either, a name compared without regard to case,
/// and the default for a name nothing registered.
#[cfg(feature = "tls")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_handshake_presents_the_certificate_registered_for_its_server_name() {
    use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, pem::PemObject as _};

    let (issued, servers) =
        authority_issuing(&[&["a.example.test"], &["b.example.test", "c.example.test"]]);
    let tls = crate::server::tls::TlsConfig::from_pem(
        issued.server.certificate.as_bytes(),
        issued.server.key.as_bytes(),
    )
    .expect("server identity parses")
    .with_server_certificate(
        ["a.example.test"],
        servers[0].certificate.as_bytes(),
        servers[0].key.as_bytes(),
    )
    .expect("the first SNI identity registers")
    .with_server_certificate(
        ["B.Example.Test", "c.example.test"],
        servers[1].certificate.as_bytes(),
        servers[1].key.as_bytes(),
    )
    .expect("the second SNI identity registers");
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(test_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .tls(tls)
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("TLS listener prepares");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let connector = alpn_connector(issued.certificate.as_bytes(), &[]);
    for (name, expected) in [
        ("a.example.test", &servers[0]),
        ("b.example.test", &servers[1]),
        ("C.EXAMPLE.TEST", &servers[1]),
        ("localhost", &issued.server),
    ] {
        let stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        let stream = connector
            .connect(
                ServerName::try_from(name)
                    .expect("valid DNS name")
                    .to_owned(),
                stream,
            )
            .await
            .unwrap_or_else(|error| panic!("{name}: the handshake succeeds: {error}"));
        let presented = stream
            .get_ref()
            .1
            .peer_certificates()
            .and_then(<[CertificateDer<'_>]>::first)
            .expect("the server presents a certificate")
            .clone();
        assert_eq!(
            presented,
            CertificateDer::from_pem_slice(expected.certificate.as_bytes())
                .expect("the expected leaf parses"),
            "{name}"
        );
    }

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A TLS connection that negotiated `protocol` and then says nothing is closed
/// at the header-read timeout, counted from accept.
///
/// The pin waits for the client's first byte before it builds a codec, and the
/// TLS handshake timeout ends before that wait starts, so the wait had no timer.
#[cfg(all(feature = "tls", feature = "http1"))]
async fn assert_silent_tls_connection_is_closed(protocol: &[u8]) {
    use tokio_rustls::rustls::pki_types::ServerName;

    let (address, authority, shutdown_sender, server) = tls_server_with(test_service(), |server| {
        server.http1(Http1Config::default().header_read_timeout(Some(HEAD_TIMEOUT)))
    })
    .await;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let mut stream = alpn_connector(authority.as_bytes(), &[protocol])
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            stream,
        )
        .await
        .expect("the handshake succeeds");
    assert_server_closes(&mut stream, "a silent pinned TLS connection").await;

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

#[cfg(all(feature = "tls", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_tls_connection_pinned_to_http1_is_closed() {
    assert_silent_tls_connection_is_closed(b"http/1.1").await;
}

#[cfg(all(feature = "tls", feature = "http1", feature = "http2"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_tls_connection_pinned_to_h2_is_closed() {
    assert_silent_tls_connection_is_closed(b"h2").await;
}

/// A TLS listener serving `service`, and the authority a client must trust.
///
/// Both ALPN cases need the same three parts -- an authority, the server
/// identity it issued, and a bound listener -- and neither asserts anything
/// about any of them, so the setup is written once here.
#[cfg(feature = "tls")]
async fn tls_server(
    service: crate::router::service::Service<()>,
) -> (
    std::net::SocketAddr,
    String,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
) {
    tls_server_with(service, |server| server).await
}

/// [`tls_server`], with `configure` applied to the server before it prepares.
#[cfg(feature = "tls")]
async fn tls_server_with(
    service: crate::router::service::Service<()>,
    configure: impl FnOnce(crate::server::Server<()>) -> crate::server::Server<()>,
) -> (
    std::net::SocketAddr,
    String,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
) {
    let issued = authority();
    let tls = crate::server::tls::TlsConfig::from_pem(
        issued.server.certificate.as_bytes(),
        issued.server.key.as_bytes(),
    )
    .expect("server identity parses");
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = configure(crate::server::Server::new(service))
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .tls(tls)
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("TLS listener prepares");
    let address = bound.local_addrs()[0];

    (
        address,
        issued.certificate,
        shutdown_sender,
        tokio::spawn(bound.serve()),
    )
}

/// A client trusting `authority` and offering exactly `protocols` through ALPN.
///
/// The offer is the case's whole input: which identifier the handshake settles
/// on is what the server pins its driver to.
#[cfg(feature = "tls")]
fn alpn_connector(authority: &[u8], protocols: &[&[u8]]) -> tokio_rustls::TlsConnector {
    let mut config = client_config_builder()
        .with_root_certificates(trust_anchors(authority))
        .with_no_client_auth();
    config.alpn_protocols = protocols.iter().map(|protocol| protocol.to_vec()).collect();

    tokio_rustls::TlsConnector::from(std::sync::Arc::new(config))
}

/// A client configuration builder on the provider the server side names.
///
/// `ClientConfig::builder` resolves the process-level crypto provider from
/// crate features and panics when that is ambiguous, which is the whole of what
/// [`a_caller_installed_crypto_provider_is_the_one_build_runs_on`] covers on
/// the server side. The harness would panic the same way under the same graph,
/// so both ends go through the same named provider.
#[cfg(feature = "tls")]
fn client_config_builder() -> tokio_rustls::rustls::ConfigBuilder<
    tokio_rustls::rustls::ClientConfig,
    tokio_rustls::rustls::WantsVerifier,
> {
    tokio_rustls::rustls::ClientConfig::builder_with_provider(crate::server::tls::crypto_provider())
        .with_safe_default_protocol_versions()
        .expect("the named provider serves the default protocol versions")
}

/// The PEM authority in `certificate`, as a store a client can verify against.
///
/// Every TLS case here trusts one minted authority and differs only in what it
/// does afterwards -- offering a client certificate, offering an ALPN
/// identifier, or offering neither -- so the anchors are built once and the
/// difference is left at each call site.
#[cfg(feature = "tls")]
fn trust_anchors(certificate: &[u8]) -> tokio_rustls::rustls::RootCertStore {
    use tokio_rustls::rustls::{
        RootCertStore,
        pki_types::{CertificateDer, pem::PemObject as _},
    };

    let mut roots = RootCertStore::empty();
    for anchor in CertificateDer::pem_slice_iter(certificate) {
        roots
            .add(anchor.expect("CA certificate parses"))
            .expect("CA is a trust anchor");
    }

    roots
}

/// A service whose entire response is what the connection settled on.
///
/// The ALPN identifier the handshake agreed and the HTTP version the request
/// arrived with: the first is what the driver is pinned from and the second is
/// what it actually spoke, so the two disagreeing is a visible failure rather
/// than a served request.
#[cfg(feature = "tls")]
fn negotiated_protocol_service() -> crate::router::service::Service<()> {
    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Test", "1"),
    );
    crate::router::service::Service::new(document, |request: crate::http::Request| async move {
        use crate::extract::FromRequestParts as _;

        let (mut parts, _) = request.into_parts();
        let version = parts.version;
        let connection =
            crate::extract::connection::Connection::from_request_parts(&mut parts, &())
                .await
                .expect("extracting a connection is infallible");
        let alpn = connection.alpn_protocol().map_or_else(
            || "none".to_owned(),
            |alpn| String::from_utf8_lossy(alpn).into_owned(),
        );

        crate::http::Response::new(crate::http::body::Body::from_bytes(bytes::Bytes::from(
            format!("{alpn} {version:?}"),
        )))
    })
}

/// A TLS listener with `resumption`, optionally requiring a client certificate,
/// serving how many certificates the client presented.
///
/// `None` never calls the setter, so the listener runs on whatever
/// [`TlsConfig::from_pem`](crate::server::tls::TlsConfig::from_pem) chose.
///
/// The count is what a resumed session must still carry: a resumption that
/// dropped the verified identity would answer `0` where the full handshake
/// answered `1`.
#[cfg(all(feature = "tls", feature = "http1"))]
async fn resumption_server(
    resumption: Option<crate::server::tls::SessionResumption>,
    mutual: bool,
) -> (
    std::net::SocketAddr,
    Authority,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
) {
    let issued = authority();
    let (address, shutdown_sender, server) = resumption_replica(&issued, resumption, mutual).await;

    (address, issued, shutdown_sender, server)
}

/// [`resumption_server`] under an identity the caller holds, so that several
/// listeners can present the same one — which is what makes them replicas to a
/// client rather than three different servers.
#[cfg(all(feature = "tls", feature = "http1"))]
async fn resumption_replica(
    issued: &Authority,
    resumption: Option<crate::server::tls::SessionResumption>,
    mutual: bool,
) -> (
    std::net::SocketAddr,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
) {
    let mut tls = crate::server::tls::TlsConfig::from_pem(
        issued.server.certificate.as_bytes(),
        issued.server.key.as_bytes(),
    )
    .expect("server identity parses");
    if let Some(resumption) = resumption {
        tls = tls.session_resumption(resumption);
    }
    if mutual {
        tls = tls.require_client_certificate(
            crate::server::tls::ClientCertificateConfig::from_pem_roots(
                issued.certificate.as_bytes(),
            )
            .expect("CA parses"),
        );
    }
    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Test", "1"),
    );
    let service = crate::router::service::Service::<()>::new(
        document,
        |request: crate::http::Request| async move {
            use crate::extract::FromRequestParts as _;

            let (mut parts, _) = request.into_parts();
            let connection =
                crate::extract::connection::Connection::from_request_parts(&mut parts, &())
                    .await
                    .expect("extracting a connection is infallible");
            crate::http::Response::new(crate::http::body::Body::from_bytes(bytes::Bytes::from(
                connection.peer_certificates().len().to_string(),
            )))
        },
    );
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(service)
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .tls(tls)
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("TLS listener prepares");
    let address = bound.local_addrs()[0];

    (address, shutdown_sender, tokio::spawn(bound.serve()))
}

/// A client speaking only `version`, with a session store of its own, and the
/// issued client identity when `mutual`.
///
/// Each call is a distinct client: resumption state lives in the store, so two
/// connectors from two calls never resume each other's sessions.
#[cfg(all(feature = "tls", feature = "http1"))]
fn resuming_client(
    issued: &Authority,
    version: &'static tokio_rustls::rustls::SupportedProtocolVersion,
    mutual: bool,
) -> tokio_rustls::TlsConnector {
    use tokio_rustls::rustls::{
        ClientConfig,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject as _},
    };

    let builder = ClientConfig::builder_with_provider(crate::server::tls::crypto_provider())
        .with_protocol_versions(&[version])
        .expect("the named provider serves both versions")
        .with_root_certificates(trust_anchors(issued.certificate.as_bytes()));
    let mut config = if mutual {
        let chain = CertificateDer::pem_slice_iter(issued.client.certificate.as_bytes())
            .collect::<std::result::Result<Vec<_>, _>>()
            .expect("client chain parses");
        let key =
            PrivateKeyDer::from_pem_slice(issued.client.key.as_bytes()).expect("client key parses");
        builder
            .with_client_auth_cert(chain, key)
            .expect("client identity is valid")
    } else {
        builder.with_no_client_auth()
    };
    config.alpn_protocols = vec![b"http/1.1".to_vec()];

    tokio_rustls::TlsConnector::from(std::sync::Arc::new(config))
}

/// One connection through `connector`: how its handshake went, and what the
/// server answered.
///
/// The response is read to its end because a TLS 1.3 server sends its tickets
/// after the handshake, and a client only stores what it has read.
#[cfg(all(feature = "tls", feature = "http1"))]
async fn connect(
    connector: &tokio_rustls::TlsConnector,
    address: std::net::SocketAddr,
) -> (tokio_rustls::rustls::HandshakeKind, String) {
    use http_body_util::{BodyExt as _, Empty};
    use hyper_util::rt::TokioIo;
    use tokio_rustls::rustls::pki_types::ServerName;

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let stream = connector
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            stream,
        )
        .await
        .expect("TLS handshake succeeds");
    let kind = stream
        .get_ref()
        .1
        .handshake_kind()
        .expect("a completed handshake has a kind");
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .expect("HTTP/1 handshake completes");
    let connection = tokio::spawn(connection);
    let request = hyper::Request::builder()
        .uri("/")
        .header(hyper::header::HOST, "localhost")
        .body(Empty::<bytes::Bytes>::new())
        .expect("request builds");
    let body = sender
        .send_request(request)
        .await
        .expect("request succeeds")
        .into_body()
        .collect()
        .await
        .expect("response body reads")
        .to_bytes();
    drop(sender);
    connection.abort();

    (kind, String::from_utf8_lossy(&body).into_owned())
}

/// By default a session is a ticket the client holds, so no number of other
/// clients evicts it.
///
/// It also holds that a returning client resumes by default at all, over
/// either version: its first connection is a full handshake and its return a
/// resumed one, which is everything a case asserting only that would.
///
/// This is what separates the default from rustls's own, so it builds its
/// config without the setter rather than naming a variant: reverting the
/// default to a cache fails it. In rustls's own, every session
/// was an entry in a cache of 256 — each TLS 1.3 handshake stores two and each
/// TLS 1.2 one stores one — so three hundred clients in between pushed the
/// first one's out and it paid a full handshake on return. With stateless
/// tickets the session travels with the client, so nothing it depends on is
/// stored to push. Over both versions, because the cache still exists under
/// tickets for a TLS 1.2 client that takes none, and resuming from it would
/// satisfy every other case here.
#[cfg(all(feature = "tls", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_default_session_survives_any_number_of_other_clients() {
    use tokio_rustls::rustls::{HandshakeKind, version};

    let (address, issued, shutdown_sender, server) = resumption_server(None, false).await;

    for version in [&version::TLS13, &version::TLS12] {
        let returning = resuming_client(&issued, version, false);
        assert_eq!(connect(&returning, address).await.0, HandshakeKind::Full);
        for _ in 0..300 {
            connect(&resuming_client(&issued, version, false), address).await;
        }
        assert_eq!(
            connect(&returning, address).await.0,
            HandshakeKind::Resumed,
            "{version:?}: a default session is not evicted by other clients"
        );
    }

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A bounded cache resumes what it holds and evicts what it cannot.
#[cfg(all(feature = "tls", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_cache_resumes_what_it_holds_and_evicts_past_its_capacity() {
    use std::num::NonZeroUsize;

    use tokio_rustls::rustls::{HandshakeKind, version};

    use crate::server::tls::SessionResumption;

    let (address, issued, shutdown_sender, server) = resumption_server(
        Some(SessionResumption::Cache {
            capacity: NonZeroUsize::new(4).expect("four is non-zero"),
        }),
        false,
    )
    .await;

    for version in [&version::TLS13, &version::TLS12] {
        let client = resuming_client(&issued, version, false);
        connect(&client, address).await;
        assert_eq!(
            connect(&client, address).await.0,
            HandshakeKind::Resumed,
            "{version:?}"
        );

        let evicted = resuming_client(&issued, version, false);
        connect(&evicted, address).await;
        for _ in 0..50 {
            connect(&resuming_client(&issued, version, false), address).await;
        }
        assert_eq!(
            connect(&evicted, address).await.0,
            HandshakeKind::Full,
            "{version:?}: fifty clients past a capacity of four evict the first"
        );
    }

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

#[cfg(all(feature = "tls", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabled_resumption_pays_a_full_handshake_every_time() {
    use tokio_rustls::rustls::{HandshakeKind, version};

    use crate::server::tls::SessionResumption;

    let (address, issued, shutdown_sender, server) =
        resumption_server(Some(SessionResumption::Disabled), false).await;

    for version in [&version::TLS13, &version::TLS12] {
        let client = resuming_client(&issued, version, false);
        for _ in 0..2 {
            assert_eq!(
                connect(&client, address).await.0,
                HandshakeKind::Full,
                "{version:?}"
            );
        }
    }

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A resumed session under mutual TLS still carries the certificate its full
/// handshake verified, so an operation reading the client's identity reads the
/// same one on either.
#[cfg(all(feature = "tls", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resumed_mutual_tls_session_keeps_the_client_identity() {
    use tokio_rustls::rustls::{HandshakeKind, version};

    let (address, issued, shutdown_sender, server) = resumption_server(None, true).await;

    for version in [&version::TLS13, &version::TLS12] {
        let client = resuming_client(&issued, version, true);
        assert_eq!(
            connect(&client, address).await,
            (HandshakeKind::Full, "1".to_owned()),
            "{version:?}"
        );
        assert_eq!(
            connect(&client, address).await,
            (HandshakeKind::Resumed, "1".to_owned()),
            "{version:?}"
        );
    }

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// Shared tickets under `secret`, each call deriving its keys afresh as a
/// separate process would.
#[cfg(all(feature = "tls", feature = "http1"))]
fn shared_tickets(secret: u8) -> crate::server::tls::SessionResumption {
    crate::server::tls::SessionResumption::SharedTickets {
        keys: crate::server::tls::ticket::TicketKeys::new(ticket_key(secret), []),
        lifetime: std::time::Duration::from_secs(3600),
    }
}

#[cfg(feature = "tls")]
fn ticket_key(secret: u8) -> crate::server::tls::ticket::TicketKey {
    crate::server::tls::ticket::TicketKey::from_secret(&[secret; 32])
        .expect("the named provider seals shared tickets")
}

/// Replicas given the same ticket secret resume one another's sessions, and a
/// server given another does not.
///
/// Each replica derives its keys separately, so nothing but the secret is
/// shared between them, and each has a session cache of its own that the other
/// never wrote to: a `Resumed` on the second replica can only have come from
/// opening the first one's ticket. Two clients, one per direction, because a
/// client that resumed on the second replica may then hold a ticket that
/// replica issued. Under mutual TLS, so the identity the first replica verified
/// is what the second reports.
#[cfg(all(feature = "tls", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replicas_sharing_a_ticket_secret_resume_each_others_sessions() {
    use tokio_rustls::rustls::{HandshakeKind, version};

    let issued = authority();
    let (first, first_shutdown, first_server) =
        resumption_replica(&issued, Some(shared_tickets(1)), true).await;
    let (second, second_shutdown, second_server) =
        resumption_replica(&issued, Some(shared_tickets(1)), true).await;
    let (stranger, stranger_shutdown, stranger_server) =
        resumption_replica(&issued, Some(shared_tickets(2)), true).await;

    for version in [&version::TLS13, &version::TLS12] {
        for (issuer, resumer) in [(first, second), (second, first)] {
            let client = resuming_client(&issued, version, true);
            assert_eq!(
                connect(&client, issuer).await,
                (HandshakeKind::Full, "1".to_owned()),
                "{version:?}"
            );
            assert_eq!(
                connect(&client, resumer).await,
                (HandshakeKind::Resumed, "1".to_owned()),
                "{version:?}: a replica opens the ticket its peer sealed"
            );
        }

        let client = resuming_client(&issued, version, true);
        connect(&client, first).await;
        assert_eq!(
            connect(&client, stranger).await,
            (HandshakeKind::Full, "1".to_owned()),
            "{version:?}: a server under another secret cannot open the ticket"
        );
    }

    for (shutdown, server) in [
        (first_shutdown, first_server),
        (second_shutdown, second_server),
        (stranger_shutdown, stranger_server),
    ] {
        let _ = shutdown.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }
}

/// A shared ticketer over `keys`, honouring tickets for an hour.
#[cfg(feature = "tls")]
fn shared_ticketer(
    keys: crate::server::tls::ticket::TicketKeys,
) -> crate::server::tls::ticket::SharedTicketer {
    crate::server::tls::ticket::SharedTicketer::new(
        keys,
        std::time::Duration::from_secs(3600),
        &crate::server::tls::crypto_provider(),
    )
    .expect("an hour is a valid ticket lifetime")
}

/// The ticket construction `ticket.rs` documents, byte for byte, on both
/// providers: what lets replicas on different providers resume one another's
/// sessions is that the construction is fixed, so it is pinned rather than
/// round-tripped, which a construction that changed would also pass.
///
/// The expected ticket was computed outside Rust, from RFC 5869's HKDF over
/// SHA-384 and AES-256-GCM, for the secret `[7; 32]`, a salt of thirty-two
/// `0x5a` bytes standing in for the random one, the second 1,700,000,000 and
/// the session `kynos session`: the name expanded under the name label, then
/// the key and the IV expanded under the key label, the salt and `key` or
/// `iv`, sealing the session under the name, salt and second as associated
/// data.
#[cfg(feature = "tls")]
#[test]
fn a_shared_ticket_is_the_documented_construction_on_either_provider() {
    use tokio_rustls::rustls::crypto::{
        CryptoProvider, GetRandomFailed, SecureRandom, aws_lc_rs, ring,
    };

    use crate::server::tls::ticket::{SharedTicketer, TicketKey, TicketKeys};

    #[derive(Debug)]
    struct FixedSalt;

    impl SecureRandom for FixedSalt {
        fn fill(&self, buffer: &mut [u8]) -> Result<(), GetRandomFailed> {
            buffer.fill(0x5a);
            Ok(())
        }
    }

    const ISSUED: u64 = 1_700_000_000;
    const SESSION: &[u8] = b"kynos session";
    const NAME: &str = "c531bf1f7144eb2212f6a827bc52aafe";
    const TICKET: &str = concat!(
        "c531bf1f7144eb2212f6a827bc52aafe",
        "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a",
        "000000006553f100",
        "ff07768047b4e0ab04f64f9167",
        "b58e64c4396dca0e61260881fd44f4e3",
    );

    let hex = |bytes: &[u8]| {
        use std::fmt::Write as _;

        bytes.iter().fold(String::new(), |mut hex, byte| {
            write!(hex, "{byte:02x}").expect("a String takes any write");
            hex
        })
    };
    for provider in [aws_lc_rs::default_provider(), ring::default_provider()] {
        let provider = CryptoProvider {
            secure_random: &FixedSalt,
            ..provider
        };
        let key = TicketKey::derive(&provider, &[7; 32]).expect("the provider seals tickets");
        assert_eq!(format!("{key:?}"), format!("TicketKey({NAME})"));

        let ticketer = SharedTicketer::new(
            TicketKeys::new(key, []),
            std::time::Duration::from_secs(3600),
            &provider,
        )
        .expect("an hour is a valid ticket lifetime");
        let ticket = ticketer
            .seal_at(ISSUED, SESSION)
            .expect("the session seals");
        assert_eq!(hex(&ticket), TICKET);
        assert_eq!(ticketer.open_at(ISSUED, &ticket).as_deref(), Some(SESSION));
    }
}

/// A ticket opens under its issuing key and under a key that is merely
/// accepted, from the same secret wherever it was derived, and under no other.
#[cfg(feature = "tls")]
#[test]
fn a_shared_ticket_opens_under_its_secret_and_no_other() {
    use crate::server::tls::ticket::TicketKeys;

    let issuer = shared_ticketer(TicketKeys::new(ticket_key(1), []));
    let ticket = issuer.seal_at(100, b"session").expect("a ticket seals");
    let again = issuer.seal_at(100, b"session").expect("a ticket seals");

    assert_ne!(ticket, again, "no two tickets share a salt");
    assert!(
        !ticket.windows(7).any(|window| window == b"session"),
        "the session is not carried in the clear"
    );
    for (keys, opens) in [
        (TicketKeys::new(ticket_key(1), []), true),
        (TicketKeys::new(ticket_key(2), [ticket_key(1)]), true),
        (TicketKeys::new(ticket_key(2), []), false),
        (TicketKeys::new(ticket_key(2), [ticket_key(3)]), false),
    ] {
        assert_eq!(
            shared_ticketer(keys.clone()).open_at(100, &ticket),
            opens.then(|| b"session".to_vec()),
            "{keys:?}"
        );
    }
}

/// No ticket that differs from an issued one opens: every single-byte change
/// and every truncation is refused, across the key name, the salt, the issue
/// time, the ciphertext and the tag.
///
/// The issue time is the field this matters most for, since it is sent in the
/// clear and decides whether the ticket is still honoured.
#[cfg(feature = "tls")]
#[test]
fn a_shared_ticket_that_was_altered_does_not_open() {
    let ticketer = shared_ticketer(crate::server::tls::ticket::TicketKeys::new(
        ticket_key(1),
        [],
    ));
    let ticket = ticketer.seal_at(100, b"session").expect("a ticket seals");

    for index in 0..ticket.len() {
        let mut altered = ticket.clone();
        altered[index] ^= 1;
        assert_eq!(ticketer.open_at(100, &altered), None, "byte {index}");
        assert_eq!(
            ticketer.open_at(100, &ticket[..index]),
            None,
            "truncated to {index}"
        );
    }
    let mut extended = ticket.clone();
    extended.push(0);
    assert_eq!(ticketer.open_at(100, &extended), None);
    assert_eq!(ticketer.open_at(100, &ticket), Some(b"session".to_vec()));
}

/// A ticket is honoured through its lifetime and not a second past it, and one
/// a replica with a faster clock issued is honoured rather than refused.
#[cfg(feature = "tls")]
#[test]
fn a_shared_ticket_is_honoured_for_its_lifetime_only() {
    let ticketer = shared_ticketer(crate::server::tls::ticket::TicketKeys::new(
        ticket_key(1),
        [],
    ));
    let ticket = ticketer
        .seal_at(10_000, b"session")
        .expect("a ticket seals");

    for (now, opens) in [
        (10_000, true),
        (13_600, true),
        (13_601, false),
        (9_000, true),
        (u64::MAX, false),
    ] {
        assert_eq!(
            ticketer.open_at(now, &ticket),
            opens.then(|| b"session".to_vec()),
            "at {now}"
        );
    }
    assert_eq!(
        tokio_rustls::rustls::server::ProducesTickets::lifetime(&ticketer),
        3600,
        "clients are told the lifetime tickets are held to"
    );
}

/// What rustls calls stamps and judges a ticket by the wall clock, in seconds
/// since the Unix epoch: the one clock replicas agree on. A ticketer on any
/// other clock would agree with itself and with no replica.
#[cfg(feature = "tls")]
#[test]
fn a_shared_ticket_is_stamped_and_judged_by_the_wall_clock() {
    use tokio_rustls::rustls::server::ProducesTickets;

    let wall_clock = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("the clock is past the epoch")
            .as_secs()
    };
    let ticketer = shared_ticketer(crate::server::tls::ticket::TicketKeys::new(
        ticket_key(1),
        [],
    ));

    let before = wall_clock();
    let issued = ticketer.encrypt(b"session").expect("a ticket seals");
    let after = wall_clock();
    assert_eq!(
        ticketer.open_at(after, &issued),
        Some(b"session".to_vec()),
        "issued no earlier than a lifetime ago"
    );
    assert_eq!(
        ticketer.open_at(after + 3601, &issued),
        None,
        "issued no later than now"
    );

    let fresh = ticketer
        .seal_at(before, b"session")
        .expect("a ticket seals");
    let stale = ticketer
        .seal_at(before - 3601, b"session")
        .expect("a ticket seals");
    assert_eq!(ticketer.decrypt(&fresh), Some(b"session".to_vec()));
    assert_eq!(
        ticketer.decrypt(&stale),
        None,
        "judged at no earlier than now"
    );
}

/// Rotating through a handle reaches a ticketer already built from a clone of
/// it: the two-step rotation keeps a ticket resuming until its key is dropped,
/// and issues under the new key from the step that names it.
#[cfg(feature = "tls")]
#[test]
fn rotating_shared_ticket_keys_reaches_a_running_ticketer() {
    use crate::server::tls::ticket::TicketKeys;

    let keys = TicketKeys::new(ticket_key(1), []);
    let ticketer = shared_ticketer(keys.clone());
    let only_new = shared_ticketer(TicketKeys::new(ticket_key(2), []));
    let old = ticketer.seal_at(100, b"old").expect("a ticket seals");

    keys.rotate(ticket_key(1), [ticket_key(2)]);
    let still_old = ticketer.seal_at(100, b"still").expect("a ticket seals");
    assert_eq!(
        only_new.open_at(100, &still_old),
        None,
        "accepting a key does not issue under it"
    );

    keys.rotate(ticket_key(2), [ticket_key(1)]);
    let new = ticketer.seal_at(100, b"new").expect("a ticket seals");
    assert_eq!(only_new.open_at(100, &new), Some(b"new".to_vec()));
    assert_eq!(ticketer.open_at(100, &old), Some(b"old".to_vec()));

    keys.rotate(ticket_key(2), []);
    assert_eq!(
        ticketer.open_at(100, &old),
        None,
        "a dropped key opens nothing"
    );
    assert_eq!(ticketer.open_at(100, &new), Some(b"new".to_vec()));
}

/// The two ways configuring shared tickets fails, each as its own variant: a
/// lifetime outside one second to seven days, at both edges, and a provider
/// with no AES-256-GCM to seal with.
#[cfg(feature = "tls")]
#[test]
fn shared_tickets_reject_an_unusable_lifetime_and_an_unusable_provider() {
    use std::time::Duration;

    use crate::server::tls::{error::TlsError, ticket::TicketKey};

    const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

    let identity = server_identity();
    for (lifetime, valid) in [
        (Duration::ZERO, false),
        (Duration::from_millis(999), false),
        (Duration::from_secs(1), true),
        (WEEK, true),
        (WEEK + Duration::from_nanos(1), false),
        (Duration::MAX, false),
    ] {
        let built = crate::server::tls::TlsConfig::from_pem(
            identity.certificate.as_bytes(),
            identity.key.as_bytes(),
        )
        .expect("server identity parses")
        .session_resumption(crate::server::tls::SessionResumption::SharedTickets {
            keys: crate::server::tls::ticket::TicketKeys::new(ticket_key(1), []),
            lifetime,
        })
        .build();
        match built {
            Ok(_) => assert!(valid, "{lifetime:?} was accepted"),
            Err(TlsError::TicketLifetime(reported)) => {
                assert!(!valid, "{lifetime:?} was refused");
                assert_eq!(reported, lifetime);
            }
            Err(other) => panic!("{lifetime:?}: {other}"),
        }
    }

    let provider = crate::server::tls::crypto_provider();
    let without_aes_256 = tokio_rustls::rustls::crypto::CryptoProvider {
        cipher_suites: provider
            .cipher_suites
            .iter()
            .copied()
            .filter(|suite| {
                suite.suite() != tokio_rustls::rustls::CipherSuite::TLS13_AES_256_GCM_SHA384
            })
            .collect(),
        ..(*provider).clone()
    };
    assert!(matches!(
        TicketKey::derive(&without_aes_256, &[1; 32]),
        Err(TlsError::TicketCipher)
    ));
}

#[cfg(feature = "tls")]
#[test]
fn tls_rejects_empty_pem_and_zero_handshake_timeouts() {
    let identity = server_identity();

    assert!(matches!(
        crate::server::tls::TlsConfig::from_pem(b"", b""),
        Err(crate::server::tls::error::TlsError::EmptyPem { .. })
    ));

    let config = crate::server::tls::TlsConfig::from_pem(
        identity.certificate.as_bytes(),
        identity.key.as_bytes(),
    )
    .expect("server identity parses");
    assert!(matches!(
        config.handshake_timeout(std::time::Duration::ZERO),
        Err(crate::server::tls::error::TlsError::ZeroHandshakeTimeout)
    ));

    let client = crate::server::tls::ClientCertificateConfig::from_pem_roots(
        identity.certificate.as_bytes(),
    )
    .expect("certificate parses as a trust anchor");
    assert!(matches!(
        client.with_pem_crls(b""),
        Err(crate::server::tls::error::TlsError::EmptyPem { .. })
    ));
}

/// A malformed PEM is a rustls failure Kynos wraps, and the wrapper says only
/// which material was expected. Without the cause, "invalid certificate PEM" is
/// the whole diagnostic and the reader learns nothing about what the parser
/// actually objected to.
#[cfg(feature = "tls")]
#[test]
fn a_malformed_pem_keeps_its_parser_failure_as_a_cause() {
    let error =
        crate::server::tls::TlsConfig::from_pem(b"-----BEGIN CERTIFICATE-----\nnot base64", b"")
            .expect_err("a truncated certificate does not parse");

    assert!(matches!(
        error,
        crate::server::tls::error::TlsError::Pem { .. }
    ));
    assert!(
        std::error::Error::source(&error).is_some(),
        "the parser failure must survive as a cause, not as a formatted string"
    );
}

/// Each malformed PEM names the material it was read for: the private key
/// beside a certificate, and a revocation list beside client roots.
#[cfg(feature = "tls")]
#[test]
fn a_malformed_pem_names_the_material_it_was_read_for() {
    use crate::server::tls::error::TlsError;

    let identity = server_identity();

    assert!(matches!(
        crate::server::tls::TlsConfig::from_pem(
            identity.certificate.as_bytes(),
            b"-----BEGIN PRIVATE KEY-----\nnot base64",
        ),
        Err(TlsError::Pem {
            kind: "private key",
            ..
        })
    ));

    let client = crate::server::tls::ClientCertificateConfig::from_pem_roots(
        identity.certificate.as_bytes(),
    )
    .expect("certificate parses as a trust anchor");
    assert!(matches!(
        client.with_pem_crls(b"-----BEGIN X509 CRL-----\nnot base64"),
        Err(TlsError::Pem {
            kind: "certificate revocation list",
            ..
        })
    ));
}

/// A private key that is not the certificate's own is refused when the
/// runtime is built, for the default certificate and for one selected by SNI.
#[cfg(feature = "tls")]
#[test]
fn a_private_key_that_does_not_match_its_certificate_is_refused() {
    use crate::server::tls::{TlsConfig, error::TlsError};

    let (certified, other) = (server_identity(), server_identity());

    let error = TlsConfig::from_pem(certified.certificate.as_bytes(), other.key.as_bytes())
        .expect("both halves parse")
        .build()
        .expect_err("a mismatched default key is refused");
    assert!(matches!(error, TlsError::PrivateKey(_)), "{error:?}");

    let error = TlsConfig::from_pem(certified.certificate.as_bytes(), certified.key.as_bytes())
        .expect("server identity parses")
        .with_server_certificate(
            ["example.com"],
            certified.certificate.as_bytes(),
            other.key.as_bytes(),
        )
        .expect("both halves parse")
        .build()
        .expect_err("a mismatched SNI key is refused");
    assert!(matches!(error, TlsError::PrivateKey(_)), "{error:?}");
}

/// Client-certificate material that parses as PEM but cannot verify anyone
/// is refused when the runtime is built: a root whose DER is not a
/// certificate, and a revocation list whose DER is not one either. Both keep
/// rustls's account as their cause.
#[cfg(feature = "tls")]
#[test]
fn client_verification_material_that_cannot_verify_is_refused() {
    use crate::server::tls::{ClientCertificateConfig, TlsConfig, error::TlsError};

    let identity = server_identity();
    let build = |client: ClientCertificateConfig| {
        TlsConfig::from_pem(identity.certificate.as_bytes(), identity.key.as_bytes())
            .expect("server identity parses")
            .require_client_certificate(client)
            .build()
    };

    let root = ClientCertificateConfig::from_pem_roots(
        b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n",
    )
    .expect("well-formed PEM parses");
    let crl = ClientCertificateConfig::from_pem_roots(identity.certificate.as_bytes())
        .expect("certificate parses as a trust anchor")
        .with_pem_crls(b"-----BEGIN X509 CRL-----\nAAAA\n-----END X509 CRL-----\n")
        .expect("well-formed PEM parses");
    for (case, client) in [("root", root), ("revocation list", crl)] {
        let error = build(client).expect_err("unusable material is refused");
        assert!(
            matches!(error, TlsError::ClientVerifier(_)),
            "{case}: {error:?}"
        );
        assert!(
            std::error::Error::source(&error).is_some(),
            "{case}: rustls's account survives as a cause"
        );
    }
}

#[cfg(feature = "tls")]
#[test]
fn tls_rejects_repeated_sni_names() {
    let identity = server_identity();

    let config = crate::server::tls::TlsConfig::from_pem(
        identity.certificate.as_bytes(),
        identity.key.as_bytes(),
    )
    .expect("server identity parses");
    assert!(matches!(
        config.with_server_certificate(
            ["EXAMPLE.COM", "example.com"],
            identity.certificate.as_bytes(),
            identity.key.as_bytes(),
        ),
        Err(crate::server::tls::error::TlsError::ServerName(name)) if name == "example.com"
    ));
}

#[cfg(feature = "tls")]
fn sni_refusal(
    earlier: &[&str],
    names: &[&str],
) -> std::result::Result<crate::server::tls::TlsConfig, crate::server::tls::error::TlsError> {
    let identity = server_identity();
    let mut config = crate::server::tls::TlsConfig::from_pem(
        identity.certificate.as_bytes(),
        identity.key.as_bytes(),
    )
    .expect("server identity parses");
    if !earlier.is_empty() {
        config = config
            .with_server_certificate(
                earlier.iter().copied(),
                identity.certificate.as_bytes(),
                identity.key.as_bytes(),
            )
            .expect("the earlier names register");
    }
    config.with_server_certificate(
        names.iter().copied(),
        identity.certificate.as_bytes(),
        identity.key.as_bytes(),
    )
}

#[cfg(feature = "tls")]
#[test]
fn tls_rejects_an_empty_sni_name_list() {
    assert!(matches!(
        sni_refusal(&[], &[]),
        Err(crate::server::tls::error::TlsError::ServerName(name)) if name.is_empty()
    ));
}

#[cfg(feature = "tls")]
#[test]
fn tls_rejects_an_empty_sni_name() {
    assert!(matches!(
        sni_refusal(&[], &["example.com", ""]),
        Err(crate::server::tls::error::TlsError::ServerName(name)) if name.is_empty()
    ));
}

/// Registered names are compared after lowercasing, like the names a call
/// repeats within itself.
#[cfg(feature = "tls")]
#[test]
fn tls_rejects_an_sni_name_an_earlier_call_registered() {
    assert!(matches!(
        sni_refusal(&["example.com"], &["Example.COM"]),
        Err(crate::server::tls::error::TlsError::ServerName(name)) if name == "example.com"
    ));
    assert!(
        matches!(
            sni_refusal(&["example.com"], &["example.org", "example.com"]),
            Err(crate::server::tls::error::TlsError::ServerName(name)) if name == "example.com"
        ),
        "the refusal names the registered name, not the call's first"
    );
    assert!(
        sni_refusal(&["example.com"], &["example.org"]).is_ok(),
        "a name no earlier call registered is accepted"
    );
}

#[cfg(feature = "tls")]
#[test]
fn tls_rejects_an_sni_name_that_is_not_a_server_name() {
    assert!(matches!(
        sni_refusal(&[], &["example.com", "not a host"]),
        Err(crate::server::tls::error::TlsError::ServerName(name)) if name == "not a host"
    ));
}

/// rustls never selects a certificate by an IP literal, which RFC 6066 §3
/// forbids as an SNI `HostName`, so such a certificate could never be served.
#[cfg(feature = "tls")]
#[test]
fn tls_rejects_an_ip_literal_sni_name() {
    for literal in ["192.0.2.1", "2001:db8::1"] {
        assert!(
            matches!(
                sni_refusal(&[], &["example.com", literal]),
                Err(crate::server::tls::error::TlsError::ServerName(name)) if name == literal
            ),
            "{literal} must be refused as an SNI name"
        );
    }
}

/// `TlsConfig::build` with no crypto provider installed anywhere.
///
/// rustls resolves the process-level provider from the `aws-lc-rs` and `ring`
/// features of whatever `rustls` the graph unified on, and *panics* when zero
/// or two of them are compiled in. Cargo features are additive, so a dependency
/// that wants `ring` for its own reasons puts the whole graph in that state and
/// no downstream manifest can leave it. The provider Kynos builds on therefore
/// has to be one Kynos names, and this is the case saying that a build with
/// nothing installed still reaches it.
#[cfg(feature = "tls")]
#[test]
fn tls_builds_on_a_provider_kynos_names_rather_than_one_it_resolves() {
    assert!(
        tokio_rustls::rustls::crypto::CryptoProvider::get_default().is_none(),
        "the premise of this case is that nothing installed a default provider"
    );

    let identity = server_identity();

    crate::server::tls::TlsConfig::from_pem(
        identity.certificate.as_bytes(),
        identity.key.as_bytes(),
    )
    .expect("server identity parses")
    .build()
    .expect("a TLS runtime builds with no provider installed by anyone");

    assert!(
        tokio_rustls::rustls::crypto::CryptoProvider::get_default().is_none(),
        "naming a provider must not install one: the process default is the binary's to set"
    );
}

/// The same two claims, on the path a client certificate adds.
///
/// `require_client_certificate` puts a second rustls constructor in `build` --
/// the client verifier's -- and rustls resolves *its* provider the same
/// implicit way, so a fix that reaches only the `ServerConfig` half leaves the
/// panic on the mutual-TLS path and starts writing the process-wide static
/// there. The install half needs no ambiguous graph to see, which is why it is
/// what this case asserts: after an mutual-TLS `build`, an application that
/// calls `install_default` with its own FIPS or hardware-backed provider must
/// still win, and it cannot if Kynos got there first.
#[cfg(feature = "tls")]
#[test]
fn a_mutual_tls_build_installs_no_process_wide_provider() {
    assert!(
        tokio_rustls::rustls::crypto::CryptoProvider::get_default().is_none(),
        "the premise of this case is that nothing installed a default provider"
    );

    let issued = authority();
    let client_authentication =
        crate::server::tls::ClientCertificateConfig::from_pem_roots(issued.certificate.as_bytes())
            .expect("CA parses");

    crate::server::tls::TlsConfig::from_pem(
        issued.server.certificate.as_bytes(),
        issued.server.key.as_bytes(),
    )
    .expect("server identity parses")
    .require_client_certificate(client_authentication)
    .build()
    .expect("a mutual-TLS runtime builds with no provider installed by anyone");

    assert!(
        tokio_rustls::rustls::crypto::CryptoProvider::get_default().is_none(),
        "configuring client-certificate verification must not install a process default either"
    );
}

/// A *usable* caller-installed provider is the one that serves.
///
/// The negative case below shows a caller's provider being consulted by
/// refusing to build on it, which says nothing about a server that starts. This
/// is the positive half, and the two are not the same claim: "a FIPS or
/// hardware-backed provider still wins" is a promise about traffic, so what
/// holds it has to be traffic.
///
/// The discriminator is the cipher suite. Both providers list
/// `TLS13_AES_256_GCM_SHA384` first, so a server on the installed provider --
/// restricted to `ChaCha20` and nothing else -- settles on a suite a server on
/// Kynos's own `aws-lc-rs` would not have chosen, against a client whose offer
/// is deliberately left wide so the intersection is the server's restriction
/// alone. `ring` rather than a doctored `aws-lc-rs` because it is a different
/// provider, which is the situation being claimed.
#[cfg(all(feature = "tls", feature = "http1"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_usable_caller_installed_provider_is_the_one_that_serves() {
    use tokio_rustls::rustls::{
        CipherSuite, ClientConfig,
        crypto::{CryptoProvider, ring},
        pki_types::ServerName,
    };

    CryptoProvider {
        cipher_suites: vec![ring::cipher_suite::TLS13_CHACHA20_POLY1305_SHA256],
        ..ring::default_provider()
    }
    .install_default()
    .expect("no other test in this process installed a provider");

    let (address, authority, shutdown_sender, server) = tls_server(test_service()).await;

    let mut client =
        ClientConfig::builder_with_provider(std::sync::Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("ring serves the default protocol versions")
            .with_root_certificates(trust_anchors(authority.as_bytes()))
            .with_no_client_auth();
    client.alpn_protocols = vec![b"http/1.1".to_vec()];

    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    let stream = tokio_rustls::TlsConnector::from(std::sync::Arc::new(client))
        .connect(
            ServerName::try_from("localhost").expect("valid DNS name"),
            stream,
        )
        .await
        .expect("the handshake completes on the installed provider");

    let negotiated = stream
        .get_ref()
        .1
        .negotiated_cipher_suite()
        .expect("a completed handshake settled a cipher suite");
    assert_eq!(
        negotiated.suite(),
        CipherSuite::TLS13_CHACHA20_POLY1305_SHA256,
        "the server served on the provider the caller installed, not on Kynos's own"
    );

    drop(stream);
    let _ = shutdown_sender.send(());
    server.await.expect("server task joins").expect("serves");
}

/// A provider a caller installed is the one `build` runs on, and a provider
/// that can serve nothing is reported rather than panicked on.
///
/// Both halves are one case because one provider shows them: a provider with no
/// cipher suites is usable for nothing, so a `build` that succeeds cannot have
/// consulted it, and a `build` that panics has not reported it. rustls's own
/// `ServerConfig::builder` does the second -- it unwraps the protocol-version
/// check -- from inside a function whose signature already carries a
/// `TlsError`.
///
/// `install_default` writes a process-wide static that accepts one write. That
/// is shared state only within a process, and nextest gives each test its own,
/// so this case observes a default nothing else in the suite can have touched.
/// It rests on the property `tests/hermeticity.rs` holds the runner to rather
/// than making an exception to it.
#[cfg(feature = "tls")]
#[test]
fn a_caller_installed_crypto_provider_is_the_one_build_runs_on() {
    let unusable = tokio_rustls::rustls::crypto::CryptoProvider {
        cipher_suites: Vec::new(),
        ..tokio_rustls::rustls::crypto::aws_lc_rs::default_provider()
    };
    unusable
        .install_default()
        .expect("no other test in this process installed a provider");

    let identity = server_identity();
    let error = crate::server::tls::TlsConfig::from_pem(
        identity.certificate.as_bytes(),
        identity.key.as_bytes(),
    )
    .expect("server identity parses")
    .build()
    .expect_err("a provider that serves nothing cannot build a TLS runtime");

    assert!(
        matches!(
            error,
            crate::server::tls::error::TlsError::CryptoProvider(_)
        ),
        "an unusable provider is its own failure, not a certificate one: {error}"
    );
    assert!(
        std::error::Error::source(&error).is_some(),
        "rustls's account of why the provider is unusable must survive as a cause"
    );
}

/// A PEM certificate and the key that signs for it.
///
/// Minted here rather than committed. A published archive is immutable, so a
/// private key that reaches one reaches it permanently -- and the argument
/// `examples/tls.rs` makes for itself applies unchanged to a test: a transport
/// case that mints its own material runs with nothing prepared, and has no PEM
/// to expire.
#[cfg(feature = "tls")]
struct Identity {
    certificate: String,
    key: String,
}

/// A self-signed server identity for `localhost`, trusted by nothing.
///
/// Enough for every case that only has to parse an identity or configure one.
#[cfg(feature = "tls")]
fn server_identity() -> Identity {
    let certified = rcgen::generate_simple_self_signed(["localhost".to_owned()])
        .expect("a self-signed certificate");

    Identity {
        certificate: certified.cert.pem(),
        key: certified.signing_key.serialize_pem(),
    }
}

/// A certificate authority and the two identities it issues.
///
/// One authority signs both ends, because that is what the mutual case needs:
/// the client verifies the server against this trust anchor and the server
/// verifies the client against the same one.
#[cfg(feature = "tls")]
struct Authority {
    /// The trust anchor itself, which both ends are given.
    certificate: String,
    server: Identity,
    client: Identity,
}

#[cfg(feature = "tls")]
fn authority() -> Authority {
    authority_issuing(&[]).0
}

/// [`authority`], also issuing one server identity per entry of `servers`,
/// each for the names that entry lists.
#[cfg(feature = "tls")]
fn authority_issuing(servers: &[&[&str]]) -> (Authority, Vec<Identity>) {
    use rcgen::{
        BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose,
        IsCa, KeyPair, KeyUsagePurpose,
    };

    let mut root = CertificateParams::new(Vec::new()).expect("no subject alternative names");
    root.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    root.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    root.distinguished_name
        .push(DnType::CommonName, "Kynos test authority");
    let issuer = CertifiedIssuer::self_signed(root, KeyPair::generate().expect("a key pair"))
        .expect("a self-signed authority");

    // A distinct common name per identity, so no leaf shares a subject with the
    // authority that issued it and chain building has one answer.
    let leaf = |names: Vec<String>, common: &str, purpose: ExtendedKeyUsagePurpose| {
        let mut params = CertificateParams::new(names).expect("usable subject alternative names");
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![purpose];
        params
            .distinguished_name
            .push(DnType::CommonName, common.to_owned());

        let key = KeyPair::generate().expect("a key pair");
        let certificate = params
            .signed_by(&key, &issuer)
            .expect("an issued certificate");

        Identity {
            certificate: certificate.pem(),
            key: key.serialize_pem(),
        }
    };

    let authority = Authority {
        certificate: issuer.pem(),
        server: leaf(
            vec!["localhost".to_owned()],
            "Kynos test server",
            ExtendedKeyUsagePurpose::ServerAuth,
        ),
        client: leaf(
            vec!["client.example.test".to_owned()],
            "Kynos test client",
            ExtendedKeyUsagePurpose::ClientAuth,
        ),
    };
    let servers = servers
        .iter()
        .enumerate()
        .map(|(index, names)| {
            leaf(
                names.iter().map(|name| (*name).to_owned()).collect(),
                &format!("Kynos test server {index}"),
                ExtendedKeyUsagePurpose::ServerAuth,
            )
        })
        .collect();
    (authority, servers)
}

/// A `serve_io` connection between two documentation addresses.
fn documentation_peer() -> crate::extract::connection::Connection {
    crate::extract::connection::Connection::from_peer(
        std::net::SocketAddr::from(([192, 0, 2, 1], 50_000)),
        std::net::SocketAddr::from(([192, 0, 2, 2], 80)),
    )
}

fn test_service() -> crate::router::service::Service<()> {
    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Test", "1"),
    );
    crate::router::service::Service::new(document, |_| async {
        crate::http::Response::new(crate::http::body::Body::from_bytes(
            bytes::Bytes::from_static(b"ok"),
        ))
    })
}

#[cfg(feature = "http1")]
fn blocking_service() -> (
    crate::router::service::Service<()>,
    std::sync::Arc<tokio::sync::Notify>,
    std::sync::Arc<tokio::sync::Notify>,
) {
    let started = std::sync::Arc::new(tokio::sync::Notify::new());
    let release = std::sync::Arc::new(tokio::sync::Notify::new());
    let service = {
        let started = std::sync::Arc::clone(&started);
        let release = std::sync::Arc::clone(&release);
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        crate::router::service::Service::new(document, move |_| {
            let started = std::sync::Arc::clone(&started);
            let release = std::sync::Arc::clone(&release);
            async move {
                started.notify_one();
                release.notified().await;
                crate::http::Response::new(crate::http::body::Body::from_bytes(
                    bytes::Bytes::from_static(b"ok"),
                ))
            }
        })
    };
    (service, started, release)
}

/// A service whose first response body sends nothing until the returned
/// sender fires, and whose later responses are the usual `ok`.
#[cfg(feature = "http2")]
fn held_body_service() -> (
    crate::router::service::Service<()>,
    tokio::sync::oneshot::Sender<()>,
) {
    /// `ok`, once `0` resolves.
    struct Held(Option<tokio::sync::oneshot::Receiver<()>>);

    impl http_body::Body for Held {
        type Data = bytes::Bytes;
        type Error = crate::http::body::BoxError;

        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            context: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
            let Some(held) = self.0.as_mut() else {
                return std::task::Poll::Ready(None);
            };
            // A dropped sender releases the body as a sent one does.
            let _ = std::task::ready!(std::future::Future::poll(std::pin::Pin::new(held), context));
            self.0 = None;
            std::task::Poll::Ready(Some(Ok(http_body::Frame::data(bytes::Bytes::from_static(
                b"ok",
            )))))
        }
    }

    let (release, held) = tokio::sync::oneshot::channel();
    let held = std::sync::Arc::new(std::sync::Mutex::new(Some(held)));
    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Test", "1"),
    );
    let service = crate::router::service::Service::new(document, move |_| {
        let held = held.lock().expect("the held receiver's lock").take();
        async move {
            let body = match held {
                Some(held) => crate::http::body::Body::from_body(Held(Some(held))),
                None => crate::http::body::Body::from_bytes(bytes::Bytes::from_static(b"ok")),
            };
            crate::http::Response::new(body)
        }
    });
    (service, release)
}

#[cfg(feature = "http1")]
fn request_http1(address: std::net::SocketAddr) -> String {
    use std::io::{Read as _, Write as _};

    let mut stream = std::net::TcpStream::connect(address).expect("server accepts");
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("request writes");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("response reads");
    response
}

/// Every configuration `validate_protocol_config` refuses.
///
/// One row per refused condition rather than per `return`: several conditions
/// share one refusal, and a condition dropped from an `||` chain reads as a
/// branch that still has a case. A limit that stops being checked is one hyper
/// is handed instead -- where a zero window stalls a connection and an
/// oversized send buffer does not fit the protocol field it is written to.
///
/// Gated on both protocols because the function takes one argument per enabled
/// protocol; the feature matrix builds combinations with only one, and there
/// the signature is a different one.
#[cfg(all(feature = "http1", feature = "http2"))]
mod protocol_configuration {
    use std::time::Duration;

    use crate::server::{
        error::ServerError,
        protocol::{
            http1::Http1Config,
            http2::{Http2Config, Http2FlowControl, Http2KeepAlive},
            validate_protocol_config,
        },
    };

    fn refused(http1: Http1Config, http2: Http2Config) -> String {
        match validate_protocol_config(http1, http2) {
            Err(ServerError::InvalidConfiguration(reason)) => reason.to_owned(),
            Err(other) => panic!("expected an invalid configuration, got {other}"),
            Ok(()) => panic!("this configuration must be refused"),
        }
    }

    /// One row per condition: what was set, and what it must be told.
    #[expect(clippy::too_many_lines)]
    fn cases() -> Vec<(&'static str, Http1Config, Http2Config, &'static str)> {
        vec![
            (
                "no room for a single header",
                Http1Config::default().max_headers(0),
                Http2Config::default(),
                "HTTP/1 max_headers must be non-zero",
            ),
            (
                "a read buffer under the floor",
                Http1Config::default().max_buffer_size(8_191),
                Http2Config::default(),
                "HTTP/1 max_buffer_size must be at least 8192",
            ),
            (
                "a header read timeout that expires at once",
                Http1Config::default().header_read_timeout(Some(Duration::ZERO)),
                Http2Config::default(),
                "HTTP/1 header_read_timeout must be non-zero when enabled",
            ),
            (
                "no stream may be opened",
                Http1Config::default(),
                Http2Config::default().max_concurrent_streams(0),
                "HTTP/2 limits must be non-zero and fit their protocol fields",
            ),
            (
                "no room for a single header",
                Http1Config::default(),
                Http2Config::default().max_header_list_size(0),
                "HTTP/2 limits must be non-zero and fit their protocol fields",
            ),
            (
                "a send buffer that holds nothing",
                Http1Config::default(),
                Http2Config::default().max_send_buffer_size(0),
                "HTTP/2 limits must be non-zero and fit their protocol fields",
            ),
            (
                "a send buffer larger than the field that carries it",
                Http1Config::default(),
                Http2Config::default().max_send_buffer_size(u32::MAX as usize + 1),
                "HTTP/2 limits must be non-zero and fit their protocol fields",
            ),
            (
                "no reset stream may await acceptance",
                Http1Config::default(),
                Http2Config::default().max_pending_accept_reset_streams(0),
                "HTTP/2 limits must be non-zero and fit their protocol fields",
            ),
            (
                "no stream may be reset for a local error",
                Http1Config::default(),
                Http2Config::default().max_local_error_reset_streams(0),
                "HTTP/2 limits must be non-zero and fit their protocol fields",
            ),
            (
                "a fixed stream window that admits nothing",
                Http1Config::default(),
                Http2Config::default().flow_control(Http2FlowControl::Fixed {
                    initial_stream_window_size: 0,
                    initial_connection_window_size: 1024,
                }),
                "HTTP/2 fixed flow-control windows must be non-zero",
            ),
            (
                "a fixed connection window that admits nothing",
                Http1Config::default(),
                Http2Config::default().flow_control(Http2FlowControl::Fixed {
                    initial_stream_window_size: 1024,
                    initial_connection_window_size: 0,
                }),
                "HTTP/2 fixed flow-control windows must be non-zero",
            ),
            (
                "a fixed stream window past the protocol ceiling",
                Http1Config::default(),
                Http2Config::default().flow_control(Http2FlowControl::Fixed {
                    initial_stream_window_size: 1 << 31,
                    initial_connection_window_size: 1024,
                }),
                "HTTP/2 fixed flow-control windows must not exceed 2147483647",
            ),
            (
                "a fixed connection window past the protocol ceiling",
                Http1Config::default(),
                Http2Config::default().flow_control(Http2FlowControl::Fixed {
                    initial_stream_window_size: 1024,
                    initial_connection_window_size: 1 << 31,
                }),
                "HTTP/2 fixed flow-control windows must not exceed 2147483647",
            ),
            (
                "a keep-alive that never waits",
                Http1Config::default(),
                Http2Config::default().keep_alive(Some(Http2KeepAlive::new(
                    Duration::ZERO,
                    Duration::from_secs(5),
                ))),
                "HTTP/2 keep-alive durations must be non-zero",
            ),
            (
                "a keep-alive that never waits for its acknowledgement",
                Http1Config::default(),
                Http2Config::default().keep_alive(Some(Http2KeepAlive::new(
                    Duration::from_secs(5),
                    Duration::ZERO,
                ))),
                "HTTP/2 keep-alive durations must be non-zero",
            ),
            (
                "an idle timeout that expires at once",
                Http1Config::default(),
                Http2Config::default().idle_timeout(Some(Duration::ZERO)),
                "HTTP/2 idle_timeout must be non-zero when enabled",
            ),
        ]
    }

    #[test]
    fn each_case_is_refused_for_the_reason_it_names() {
        for (description, http1, http2, expected) in cases() {
            assert_eq!(refused(http1, http2), expected, "{description}");
        }
    }

    #[test]
    fn the_defaults_are_accepted() {
        validate_protocol_config(Http1Config::default(), Http2Config::default())
            .expect("the defaults Kynos ships must be a configuration it accepts");
    }

    /// The case table refuses one byte under the floor; this accepts the floor
    /// itself, so the refusal cannot creep up to include it.
    #[test]
    fn a_read_buffer_of_exactly_the_floor_is_accepted() {
        use crate::server::protocol::http1::MIN_HTTP1_BUFFER_SIZE;

        validate_protocol_config(
            Http1Config::default().max_buffer_size(MIN_HTTP1_BUFFER_SIZE),
            Http2Config::default(),
        )
        .expect("a read buffer of exactly the floor is one hyper accepts");
    }

    /// The case table refuses a send buffer one past `u32::MAX`; this accepts
    /// `u32::MAX` itself, the largest the protocol field carries, so the
    /// refusal cannot creep down to include it.
    #[test]
    fn a_send_buffer_of_exactly_the_field_width_is_accepted() {
        validate_protocol_config(
            Http1Config::default(),
            Http2Config::default().max_send_buffer_size(u32::MAX as usize),
        )
        .expect("a send buffer of exactly u32::MAX fits the field that carries it");
    }

    /// RFC 9113 §6.9.1 caps a flow-control window at 2^31-1, and `h2` asserts
    /// it during the handshake, so a larger window panicked every HTTP/2
    /// connection instead of failing `prepare`. The case table refuses one
    /// past the ceiling on either window; this holds the ceiling itself to
    /// acceptance, and the far end of `u32` to refusal.
    #[test]
    fn fixed_windows_are_held_to_the_protocol_ceiling_on_either_side() {
        const CEILING: u32 = (1 << 31) - 1;
        let fixed = |stream, connection| {
            Http2Config::default().flow_control(Http2FlowControl::Fixed {
                initial_stream_window_size: stream,
                initial_connection_window_size: connection,
            })
        };

        validate_protocol_config(Http1Config::default(), fixed(CEILING, CEILING))
            .expect("a window of exactly 2^31-1 is one the protocol carries");
        assert_eq!(
            refused(Http1Config::default(), fixed(CEILING, u32::MAX)),
            "HTTP/2 fixed flow-control windows must not exceed 2147483647",
        );
    }

    /// A count of conditions, so a limit added without a case fails the
    /// build, whether as a refusal of its own or as one more `||` on a shared
    /// one: each refusal is one condition, and each `||` adds another.
    #[test]
    fn every_refusal_has_a_case() {
        const SOURCE: &str = include_str!("protocol.rs");

        let code = SOURCE
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let conditions =
            code.matches("ServerError::InvalidConfiguration(").count() + code.matches("||").count();
        assert_eq!(
            cases().len(),
            conditions,
            "`protocol.rs` refuses {conditions} condition(s) and {} have a case",
            cases().len()
        );
    }
}

/// Every [`InvalidConfiguration`](crate::server::error::ServerError::InvalidConfiguration)
/// the crate constructs, as the file under `src/` that constructs it and its
/// message.
///
/// Each message is asserted exactly by the case that reaches it: the
/// `protocol_configuration` table, the TCP keepalive and request-body idle
/// timeout cases, the mutual-TLS, TLS-over-Unix and accept-shard cases here,
/// and `tests/serve_io.rs`.
const CONFIGURATION_REFUSALS: &[(&str, &str)] = &[
    (
        "server/request_body.rs",
        "request_body_idle_timeout must be non-zero when enabled",
    ),
    (
        "server/mod.rs",
        "TLS is not served over a Unix socket listener",
    ),
    (
        "server/mod.rs",
        "accept_shards shards only the addresses the server binds, so no listener bound elsewhere may be added",
    ),
    (
        "server/mod.rs",
        "mutual TLS adds itself to the document, so no serve_io connection may still share the service",
    ),
    (
        "server/mod.rs",
        "serve_io serves plaintext, so TLS must not be configured",
    ),
    ("server/protocol.rs", "HTTP/1 max_headers must be non-zero"),
    (
        "server/protocol.rs",
        "HTTP/1 max_buffer_size must be at least 8192",
    ),
    (
        "server/protocol.rs",
        "HTTP/1 header_read_timeout must be non-zero when enabled",
    ),
    (
        "server/protocol.rs",
        "HTTP/2 limits must be non-zero and fit their protocol fields",
    ),
    (
        "server/protocol.rs",
        "HTTP/2 fixed flow-control windows must be non-zero",
    ),
    (
        "server/protocol.rs",
        "HTTP/2 fixed flow-control windows must not exceed 2147483647",
    ),
    (
        "server/protocol.rs",
        "HTTP/2 keep-alive durations must be non-zero",
    ),
    (
        "server/protocol.rs",
        "HTTP/2 idle_timeout must be non-zero when enabled",
    ),
    (
        "server/request_body.rs",
        "request_body_idle_timeout is off, so the router must not declare its 408: build it with declare_body_stall(false)",
    ),
    (
        "server/request_body.rs",
        "the router was built with declare_body_stall(false), so the 408 request_body_idle_timeout answers with is undeclared: set request_body_idle_timeout(None)",
    ),
    (
        "server/tcp.rs",
        "TCP keepalive durations must be between 1 and 32767 seconds",
    ),
    (
        "server/tcp.rs",
        "TCP user_timeout must be between 1 and 2147483647 milliseconds",
    ),
];

/// The configuration refusals in `src/`, read from the source, are exactly
/// [`CONFIGURATION_REFUSALS`].
///
/// Read crate-wide rather than per file, so a refusal added in a module no
/// count covered fails here instead of going unasserted; and by message, so
/// one reworded without its case moving fails too. Test files are skipped, as
/// are comment lines, so a doc example cannot count.
#[test]
fn every_configuration_refusal_in_the_crate_is_listed() {
    const CONSTRUCTOR: &str = "ServerError::InvalidConfiguration(";

    fn sources(directory: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(directory).expect("a readable source directory") {
            let path = entry.expect("a readable directory entry").path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != "tests") {
                    sources(&path, found);
                }
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && path.file_name().is_some_and(|name| name != "tests.rs")
            {
                found.push(path);
            }
        }
    }

    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src"));
    let mut files = Vec::new();
    sources(root, &mut files);

    let mut constructed = Vec::new();
    for file in files {
        let source = std::fs::read_to_string(&file).expect("a readable source file");
        let code = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let relative = file
            .strip_prefix(root)
            .expect("a file under `src/`")
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");

        for (at, _) in code.match_indices(CONSTRUCTOR) {
            let message = code[at + CONSTRUCTOR.len()..]
                .split('"')
                .nth(1)
                .expect("a refusal's message is a string literal");
            constructed.push((relative.clone(), message.to_owned()));
        }
    }
    constructed.sort();

    let mut listed = CONFIGURATION_REFUSALS
        .iter()
        .map(|(file, message)| ((*file).to_owned(), (*message).to_owned()))
        .collect::<Vec<_>>();
    listed.sort();

    assert_eq!(
        constructed, listed,
        "the configuration refusals `src/` constructs and the ones listed here differ"
    );
}

/// An accept loop that ended without returning is its own failure, not an
/// invalid setting, and the error says which way it ended.
#[tokio::test]
async fn a_failed_accept_loop_is_reported_as_one() {
    use crate::server::{accept_loop_failure, error::ServerError};

    let mut loops = tokio::task::JoinSet::new();
    loops.spawn(async { panic!("an accept loop panicking on purpose") });
    let panicked = loops
        .join_next()
        .await
        .expect("one loop was spawned")
        .expect_err("the loop panicked");

    loops.spawn(std::future::pending::<()>());
    loops.abort_all();
    let cancelled = loops
        .join_next()
        .await
        .expect("one loop was spawned")
        .expect_err("the loop was cancelled");

    for (error, expected_panicked, message) in [
        (panicked, true, "an accept loop panicked"),
        (cancelled, false, "an accept loop was cancelled"),
    ] {
        let failure = accept_loop_failure(&error);
        assert_eq!(failure.to_string(), message);
        assert!(
            matches!(failure, ServerError::AcceptLoop { panicked } if panicked == expected_panicked),
            "{failure:?}"
        );
    }
}

/// A served request carries the address it arrived from.
///
/// [`ConnectInfo`](crate::extract::connection::ConnectInfo) documents that the
/// server inserts one before handing a request over, and its extractor
/// `expect`s exactly that. Nothing did: `serve_http` inserted a private
/// `ConnectionMetadata` instead, so every handler taking a `ConnectInfo`
/// panicked on every request under the real server —
/// [`examples/parameters.rs`](../../examples/parameters.rs) among them, where
/// it is presented as working code.
///
/// The assertion is on the *value* rather than on mere presence, because an
/// address the server invented would satisfy presence and still be wrong.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_served_request_carries_the_address_it_arrived_from() {
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = crate::server::Server::new(peer_address_service())
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    let server = tokio::spawn(bound.serve());

    let (client_address, response) =
        tokio::task::spawn_blocking(move || request_http1_from(address))
            .await
            .expect("blocking client joins");

    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    let reported = response
        .rsplit("\r\n\r\n")
        .next()
        .expect("a response has a body")
        .to_owned();
    assert_eq!(
        reported,
        client_address.to_string(),
        "the handler was told `{reported}` and the client connected from `{client_address}`"
    );

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// A service whose entire response is the peer address it was handed.
///
/// Reports `absent` rather than panicking, so a failure reads as a comparison
/// against the address the client actually used instead of as a dropped
/// connection.
#[cfg(feature = "http1")]
fn peer_address_service() -> crate::router::service::Service<()> {
    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Test", "1"),
    );
    crate::router::service::Service::new(document, |request: crate::http::Request| async move {
        // Through the extractor rather than through the extension it happens to
        // read, so the test cannot pass while `ConnectInfo` is broken.
        use crate::extract::FromRequestParts as _;

        let (mut parts, _) = request.into_parts();
        let crate::extract::connection::ConnectInfo(peer) =
            crate::extract::connection::ConnectInfo::from_request_parts(&mut parts, &())
                .await
                .expect("extracting a peer address is infallible");
        crate::http::Response::new(crate::http::body::Body::from_bytes(bytes::Bytes::from(
            peer.to_string(),
        )))
    })
}

/// Requests over HTTP/1, reporting the address the client connected from.
///
/// The peer address the server sees is this socket's local address, which is
/// what makes the comparison in the caller a real one rather than a round trip
/// through a value the server chose.
#[cfg(feature = "http1")]
fn request_http1_from(address: std::net::SocketAddr) -> (std::net::SocketAddr, String) {
    use std::io::{Read as _, Write as _};

    let mut stream = std::net::TcpStream::connect(address).expect("server accepts");
    let client_address = stream.local_addr().expect("a connected socket has one");
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("request writes");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("response reads");
    (client_address, response)
}

/// The HTTP/1 header cap holds on the wire: a request head carrying exactly
/// the configured number of fields is served, and one more is answered 431
/// (RFC 6585 section 5).
///
/// Over a real socket, because what is owed is the driver refusing the head,
/// not a value handed to it. The default cap and a configured one, each at
/// the boundary, so neither a cap that stopped reaching the driver nor one
/// off by one passes.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_head_past_the_http1_header_cap_is_answered_431() {
    for (http1, cap) in [
        (Http1Config::default(), 100),
        (Http1Config::default().max_headers(8), 8),
    ] {
        let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
        let bound = crate::server::Server::new(test_service())
            .http1(http1)
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
                let _ = shutdown_receiver.await;
            }))
            .prepare()
            .await
            .expect("loopback listener binds");
        let address = bound.local_addrs()[0];
        let server = tokio::spawn(bound.serve());

        let (at_cap, past_cap) = tokio::task::spawn_blocking(move || {
            (
                request_http1_with_fields(address, cap),
                request_http1_with_fields(address, cap + 1),
            )
        })
        .await
        .expect("blocking client joins");

        assert!(
            at_cap.starts_with("HTTP/1.1 200 OK"),
            "{cap} field(s) under a cap of {cap}: {at_cap}"
        );
        assert!(
            past_cap.starts_with("HTTP/1.1 431 "),
            "{} field(s) under a cap of {cap}: {past_cap}",
            cap + 1
        );

        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }
}

/// A plaintext server over [`test_service`], configured by `configure`.
#[cfg(any(feature = "http1", feature = "http2"))]
async fn configured_server(
    configure: impl FnOnce(crate::server::Server<()>) -> crate::server::Server<()>,
) -> (
    std::net::SocketAddr,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
) {
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let bound = configure(crate::server::Server::new(test_service()))
        .bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
            let _ = shutdown_receiver.await;
        }))
        .prepare()
        .await
        .expect("loopback listener binds");
    let address = bound.local_addrs()[0];
    (address, shutdown_sender, tokio::spawn(bound.serve()))
}

/// `keep_alive(false)` reaches the driver: the response says `close`, and the
/// server closes after it. A client that asked for nothing is what tells this
/// apart from honouring the client's own `close`; with keep-alive on, the
/// read below would wait for a close that never came.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http1_server_without_keep_alive_closes_after_one_response() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let (address, shutdown_sender, server) =
        configured_server(|server| server.http1(Http1Config::default().keep_alive(false))).await;

    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .expect("the request writes");
    let mut response = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        stream.read_to_end(&mut response),
    )
    .await
    .expect("the server closes the connection")
    .expect("the response reads");
    let response = String::from_utf8(response)
        .expect("the response is text")
        .to_ascii_lowercase();

    assert!(response.starts_with("http/1.1 200 ok\r\n"), "{response}");
    assert!(response.contains("\r\nconnection: close\r\n"), "{response}");

    let _ = shutdown_sender.send(());
    server
        .await
        .expect("server task joins")
        .expect("server exits cleanly");
}

/// `max_buffer_size` reaches the driver: a head of four fields filling the
/// 8 KiB floor is answered 431 under that floor, while the default's own edge
/// is the per-connection figure `nfr.md` states for an HTTP/1 head: a complete
/// head one byte short of 417,792 bytes is served, and an unterminated one of
/// exactly that many is read whole before its 431.
///
/// Each refused head is unterminated and exactly the buffer, so the driver has
/// read every byte when it refuses: unread bytes at its close would reset the
/// connection, and a reset may discard the 431 before the client reads it.
#[cfg(feature = "http1")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_head_past_the_http1_buffer_is_answered_431() {
    use std::io::{Read as _, Write as _};

    const PREFIX: &str = "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nX-Padding: ";
    let default = Http1Config::default().max_buffer_size;

    for (http1, head, status) in [
        (
            Http1Config::default(),
            format!(
                "{PREFIX}{}\r\n\r\n",
                "a".repeat(default - 1 - PREFIX.len() - 4)
            ),
            "HTTP/1.1 200 ",
        ),
        (
            Http1Config::default(),
            format!("{PREFIX}{}", "a".repeat(default - PREFIX.len())),
            "HTTP/1.1 431 ",
        ),
        (
            Http1Config::default().max_buffer_size(8_192),
            format!("{PREFIX}{}", "a".repeat(8_192 - PREFIX.len())),
            "HTTP/1.1 431 ",
        ),
    ] {
        let (address, shutdown_sender, server) =
            configured_server(|server| server.http1(http1)).await;

        let response = tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(address).expect("server accepts");
            stream.write_all(head.as_bytes()).expect("request writes");
            let mut response = String::new();
            stream
                .read_to_string(&mut response)
                .expect("response reads");
            response
        })
        .await
        .expect("blocking client joins");

        assert!(response.starts_with(status), "{http1:?}: {response}");

        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }
}

/// What a server announces at the start of an HTTP/2 connection, read off the
/// frames it sends before it answers the client's first PING.
#[cfg(feature = "http2")]
#[derive(Debug, PartialEq, Eq)]
struct Announced {
    /// The server's SETTINGS frame, by identifier (RFC 9113 §6.5.2).
    settings: std::collections::BTreeMap<u16, u32>,
    /// The connection window: RFC 9113 §6.9.2's 65,535 plus every
    /// `WINDOW_UPDATE` the server sent on stream 0.
    connection_window: u32,
}

/// Opens a prior-knowledge HTTP/2 connection to `address` and reads what the
/// server announces, until it answers a PING sent once it acknowledged the
/// client's empty SETTINGS: the driver writes what it queued at the start of
/// the connection before it answers the PING.
#[cfg(feature = "http2")]
async fn announced(address: std::net::SocketAddr) -> Announced {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts");
    stream
        .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0")
        .await
        .expect("the preface and an empty SETTINGS write");

    let mut announced = Announced {
        settings: std::collections::BTreeMap::new(),
        connection_window: 65_535,
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let mut header = [0_u8; 9];
            stream
                .read_exact(&mut header)
                .await
                .expect("a frame header reads");
            let length = u32::from_be_bytes([0, header[0], header[1], header[2]]);
            let (kind, flags) = (header[3], header[4]);
            let stream_id = u32::from_be_bytes([header[5], header[6], header[7], header[8]]);
            let mut payload = vec![0_u8; usize::try_from(length).expect("a frame fits")];
            stream
                .read_exact(&mut payload)
                .await
                .expect("a frame payload reads");
            match (kind, flags & 0x1, stream_id) {
                // SETTINGS with ACK: the server has read the client's.
                (0x4, 0x1, 0) => stream
                    .write_all(b"\0\0\x08\x06\0\0\0\0\0kynos-ok")
                    .await
                    .expect("a PING writes"),
                // The PING's ACK.
                (0x6, 0x1, 0) => return,
                (0x4, 0x0, 0) => {
                    for entry in payload.chunks_exact(6) {
                        announced.settings.insert(
                            u16::from_be_bytes([entry[0], entry[1]]),
                            u32::from_be_bytes([entry[2], entry[3], entry[4], entry[5]]),
                        );
                    }
                }
                (0x8, _, 0) => {
                    let increment =
                        u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                    announced.connection_window += increment & 0x7fff_ffff;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("the server acknowledges the client's SETTINGS and its PING");
    announced
}

/// The HTTP/2 settings that reach a client do so as configured: the stream
/// cap, both fixed windows and the header-list cap, under the defaults and
/// under values that differ from every one of them. An adaptive window starts
/// from the protocol's own 65,535 on both sides and grows from there, so the
/// fixed windows it replaces reach no frame.
///
/// The send buffer and the two reset-stream caps announce nothing, so no
/// frame can show them reaching the driver; they are left to the setter and
/// validation cases.
#[cfg(feature = "http2")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http2_server_announces_the_settings_it_was_configured_with() {
    const MAX_CONCURRENT_STREAMS: u16 = 0x3;
    const INITIAL_WINDOW_SIZE: u16 = 0x4;
    const MAX_HEADER_LIST_SIZE: u16 = 0x6;

    let fixed = Http2Config::default()
        .max_concurrent_streams(64)
        .flow_control(Http2FlowControl::Fixed {
            initial_stream_window_size: 256 * 1024,
            initial_connection_window_size: 512 * 1024,
        })
        .max_header_list_size(8 * 1024);
    let adaptive = Http2Config::default().flow_control(Http2FlowControl::Adaptive);

    for (http2, settings, connection_window) in [
        (
            Http2Config::default(),
            vec![
                (MAX_CONCURRENT_STREAMS, 200),
                (INITIAL_WINDOW_SIZE, 1024 * 1024),
                (MAX_HEADER_LIST_SIZE, 16 * 1024),
            ],
            1024 * 1024,
        ),
        (
            fixed,
            vec![
                (MAX_CONCURRENT_STREAMS, 64),
                (INITIAL_WINDOW_SIZE, 256 * 1024),
                (MAX_HEADER_LIST_SIZE, 8 * 1024),
            ],
            512 * 1024,
        ),
        (
            adaptive,
            vec![
                (MAX_CONCURRENT_STREAMS, 200),
                (INITIAL_WINDOW_SIZE, 65_535),
                (MAX_HEADER_LIST_SIZE, 16 * 1024),
            ],
            65_535,
        ),
    ] {
        let (address, shutdown_sender, server) =
            configured_server(|server| server.http2(http2)).await;

        let mut announced = announced(address).await;
        // Only what Kynos configures; the frame size, say, is hyper's own.
        announced.settings.retain(|identifier, _| {
            [
                MAX_CONCURRENT_STREAMS,
                INITIAL_WINDOW_SIZE,
                MAX_HEADER_LIST_SIZE,
            ]
            .contains(identifier)
        });
        assert_eq!(
            announced,
            Announced {
                settings: settings.into_iter().collect(),
                connection_window,
            },
            "{http2:?}"
        );

        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }
}

/// Requests over HTTP/1 with a head of exactly `fields` header fields, `Host`
/// and `Connection: close` among them.
#[cfg(feature = "http1")]
fn request_http1_with_fields(address: std::net::SocketAddr, fields: usize) -> String {
    use std::{
        fmt::Write as _,
        io::{Read as _, Write as _},
    };

    let mut head = String::from("GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    for field in 2..fields {
        write!(head, "X-Field-{field}: {field}\r\n").expect("a String takes any write");
    }
    head.push_str("\r\n");

    let mut stream = std::net::TcpStream::connect(address).expect("server accepts");
    stream.write_all(head.as_bytes()).expect("request writes");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("response reads");
    response
}

/// The HTTP/2 header-list cap holds on the wire: a request whose header list
/// is past the cap is answered 431 on its stream, and one under it is served
/// on the same connection.
///
/// The default cap and a configured one. A list of 8 KiB is under the first
/// and past the second, so a configured cap that stopped reaching the driver
/// is served where it must be refused.
#[cfg(feature = "http2")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_header_list_past_the_http2_cap_is_answered_431() {
    use http_body_util::Empty;
    use hyper_util::rt::{TokioExecutor, TokioIo};

    for (http2, past, under) in [
        (Http2Config::default(), 20 * 1024, 8 * 1024),
        (
            Http2Config::default().max_header_list_size(4 * 1024),
            8 * 1024,
            1024,
        ),
    ] {
        let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
        let bound = crate::server::Server::new(test_service())
            .http2(http2)
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
                let _ = shutdown_receiver.await;
            }))
            .prepare()
            .await
            .expect("loopback listener binds");
        let address = bound.local_addrs()[0];
        let server = tokio::spawn(bound.serve());

        let stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        let (mut sender, connection) =
            hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
                .await
                .expect("HTTP/2 handshake completes");
        let connection = tokio::spawn(connection);

        let mut statuses = Vec::new();
        for length in [past, under] {
            let request = hyper::Request::builder()
                .uri("http://localhost/")
                .header("x-padding", "a".repeat(length))
                .body(Empty::<bytes::Bytes>::new())
                .expect("request builds");
            let response = sender
                .send_request(request)
                .await
                .expect("the server answers the stream");
            statuses.push(response.status());
        }
        assert_eq!(
            statuses,
            [
                crate::http::StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                crate::http::StatusCode::OK
            ],
            "{http2:?}"
        );

        drop(sender);
        connection
            .await
            .expect("client connection task joins")
            .expect("client connection closes cleanly");
        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }
}

/// The idle timeout on a request body: a client that stops sending part-way
/// through a body held the connection, its permit and the handler task for as
/// long as it kept the socket open, because nothing below the handler bounded
/// the wait for the next frame.
mod request_body_idle {
    use std::time::Duration;

    use crate::{
        server::request_body::{validate_body_stall, validate_request_body_idle_timeout},
        server::{Server, error::ServerError},
    };

    /// The idle timeout the stalling cases configure: short, so a passing case
    /// is quick, and far below [`STALL_BOUND`].
    #[cfg(any(feature = "http1", feature = "http2"))]
    const IDLE: Duration = Duration::from_millis(200);

    /// How long a stalling case waits for the server's answer.
    #[cfg(any(feature = "http1", feature = "http2"))]
    const STALL_BOUND: Duration = Duration::from_secs(5);

    /// The body a stalling client declares, of which it sends only `abc`.
    #[cfg(feature = "http1")]
    const STALLED_HEAD: &[u8] =
        b"POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 10\r\n\r\nabc";

    #[test]
    fn a_server_bounds_a_request_body_by_default() {
        assert_eq!(
            Server::DEFAULT_REQUEST_BODY_IDLE_TIMEOUT,
            Duration::from_secs(30)
        );
        assert_eq!(
            Server::new(super::test_service()).request_body_idle_timeout,
            Some(Server::DEFAULT_REQUEST_BODY_IDLE_TIMEOUT),
            "a server bounds a stalled body unless told not to"
        );
    }

    #[test]
    fn a_timeout_that_expires_at_once_is_refused() {
        assert!(matches!(
            validate_request_body_idle_timeout(Some(Duration::ZERO)),
            Err(ServerError::InvalidConfiguration(
                "request_body_idle_timeout must be non-zero when enabled"
            ))
        ));
        validate_request_body_idle_timeout(None).expect("waiting indefinitely is a decision");
        validate_request_body_idle_timeout(Some(Duration::from_nanos(1)))
            .expect("any positive limit is accepted");
    }

    /// The timer and the router's declaration of the 408 it sends agree, or
    /// the document is wrong about every operation reading a body.
    #[test]
    fn a_timer_disagreeing_with_the_declared_stall_is_refused() {
        let refusal = |declared, timeout| match validate_body_stall(declared, timeout) {
            Err(ServerError::InvalidConfiguration(reason)) => Some(reason),
            Err(other) => panic!("refused as {other:?}"),
            Ok(()) => None,
        };

        let declared_but_off = refusal(true, None).expect("a 408 nothing sends is refused");
        assert!(
            declared_but_off.contains("declare_body_stall(false)"),
            "{declared_but_off}"
        );
        let omitted_but_on =
            refusal(false, Some(Duration::from_secs(1))).expect("an undeclared 408 is refused");
        assert!(
            omitted_but_on.contains("request_body_idle_timeout(None)"),
            "{omitted_but_on}"
        );
        assert_eq!(refusal(true, Some(Duration::from_secs(1))), None);
        assert_eq!(refusal(false, None), None);
    }

    /// `prepare` and `serve_io` refuse it, before a socket is bound or a
    /// stream is read.
    #[tokio::test]
    async fn a_server_with_no_timer_refuses_a_service_declaring_the_stall() {
        let error = Server::new(super::test_service())
            .request_body_idle_timeout(None)
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .prepare()
            .await
            .expect_err("the default router declares the stall");
        assert!(
            matches!(
                error,
                crate::Error::Server(ServerError::InvalidConfiguration(reason))
                    if reason.contains("declare_body_stall(false)")
            ),
            "{error}"
        );

        let service = super::test_service().with_body_stall(false);
        let (io, _peer) = tokio::io::duplex(64);
        let connection = crate::extract::connection::Connection::from_peer(
            std::net::SocketAddr::from(([127, 0, 0, 1], 1)),
            std::net::SocketAddr::from(([127, 0, 0, 1], 2)),
        );
        let refused = Server::new(service).serve_io(io, connection).err();
        assert!(
            matches!(
                refused,
                Some(crate::Error::Server(ServerError::InvalidConfiguration(reason)))
                    if reason.contains("request_body_idle_timeout(None)")
            ),
            "a service declaring no stall under the default timer is refused"
        );
    }

    /// `prepare` refuses what the validator refuses, rather than binding with it.
    #[tokio::test]
    async fn prepare_refuses_a_timeout_that_expires_at_once() {
        let error = Server::new(super::test_service())
            .request_body_idle_timeout(Some(Duration::ZERO))
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .prepare()
            .await
            .expect_err("a zero idle timeout prevents preparation");
        assert!(matches!(
            error,
            crate::Error::Server(ServerError::InvalidConfiguration(
                "request_body_idle_timeout must be non-zero when enabled"
            ))
        ));
    }

    /// A limit past the end of the clock -- `Duration::MAX` -- leaves the body
    /// waiting rather than panicking in `Instant + Duration`, and never marks
    /// the request stalled.
    #[tokio::test]
    async fn a_limit_past_the_clock_leaves_the_body_waiting() {
        use std::{
            pin::pin,
            task::{Context, Waker},
        };

        use http_body::Body as _;

        use crate::{
            http::{StatusCode, Version},
            server::request_body::{answer, bounded},
        };

        let (body, stall) = bounded(Silent, Some(Duration::MAX), Version::HTTP_11, |_| {
            unreachable!("a body that is not over is bounded")
        });
        let mut body = pin!(body);
        let mut context = Context::from_waker(Waker::noop());
        for _ in 0..2 {
            assert!(
                body.as_mut().poll_frame(&mut context).is_pending(),
                "a limit the clock cannot reach never fires"
            );
        }

        let response = answer(crate::http::Response::default(), stall);
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "a body that only waited is not a stall"
        );
        assert!(
            !response
                .headers()
                .contains_key(crate::http::header::CONNECTION),
            "a connection whose body only waited stays open"
        );
    }

    /// The bound body reports its inner body's end and size, so a reader that
    /// sizes a buffer or stops early sees the body it would have unbounded.
    #[test]
    fn a_bounded_body_reports_its_inner_end_and_size() {
        use std::{
            pin::pin,
            task::{Context, Waker},
        };

        use bytes::Bytes;
        use http_body::Body as _;
        use http_body_util::Full;

        use crate::{http::Version, server::request_body::bounded};

        let (body, _) = bounded(
            Full::new(Bytes::from_static(b"abc")),
            Some(IDLE_UNREACHED),
            Version::HTTP_11,
            |_| unreachable!("a body that is not over is bounded"),
        );
        let mut body = pin!(body);
        assert!(
            !body.is_end_stream(),
            "a body with a frame left is not over"
        );
        assert_eq!(body.size_hint().exact(), Some(3));

        let mut context = Context::from_waker(Waker::noop());
        let frame = body.as_mut().poll_frame(&mut context);
        assert!(
            matches!(frame, std::task::Poll::Ready(Some(Ok(_)))),
            "the inner frame passes through"
        );
        assert!(
            body.is_end_stream(),
            "a body whose inner body ended is over"
        );
        assert_eq!(body.size_hint().exact(), Some(0));
    }

    /// A body that stalls ends with a [`BodyStalled`] naming the limit it
    /// passed, and the chain's answer stands -- status and headers alike --
    /// closing an HTTP/1 connection, and carrying no `Connection` field on
    /// HTTP/2, which hyper would strip before a client could see it.
    ///
    /// [`BodyStalled`]: crate::http::body::BodyStalled
    #[tokio::test]
    async fn a_stalled_body_names_its_limit_and_closes_only_http1() {
        use http_body_util::BodyExt as _;

        use crate::{
            http::{HeaderValue, StatusCode, Version, body::BodyStalled, header},
            server::request_body::{answer, bounded},
        };

        let limit = Duration::from_millis(1);
        for (version, connection) in [
            (Version::HTTP_10, Some(HeaderValue::from_static("close"))),
            (Version::HTTP_11, Some(HeaderValue::from_static("close"))),
            (Version::HTTP_2, None),
        ] {
            let (mut body, stall) = bounded(Silent, Some(limit), version, |_| {
                unreachable!("a body that is not over is bounded")
            });
            let error = tokio::time::timeout(IDLE_UNREACHED, body.frame())
                .await
                .expect("the limit fires before the bound")
                .expect("a stall ends the body with a frame")
                .expect_err("the frame is the stall");
            assert_eq!(
                error.downcast_ref::<BodyStalled>(),
                Some(&BodyStalled::new(limit)),
                "{error}"
            );
            assert_eq!(
                error.to_string(),
                "no request body frame arrived within 1ms"
            );

            // A handler reading the stall itself may answer any status; the
            // unread rest of the body still loses HTTP/1's framing.
            for status in [
                StatusCode::REQUEST_TIMEOUT,
                StatusCode::UNPROCESSABLE_ENTITY,
            ] {
                let mut chained = crate::http::Response::default();
                *chained.status_mut() = status;
                chained
                    .headers_mut()
                    .insert("x-request-id", HeaderValue::from_static("7"));
                let response = answer(chained, stall.clone());
                assert_eq!(response.status(), status);
                assert_eq!(
                    response.headers().get("x-request-id"),
                    Some(&HeaderValue::from_static("7")),
                    "the chain's headers survive"
                );
                assert_eq!(
                    response.headers().get(header::CONNECTION),
                    connection.as_ref(),
                    "{version:?} {status}"
                );
            }
        }
    }

    /// A body whose peer never sends another frame.
    struct Silent;

    impl http_body::Body for Silent {
        type Data = bytes::Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
            std::task::Poll::Pending
        }
    }

    /// A limit no unit test waits out.
    const IDLE_UNREACHED: Duration = Duration::from_secs(60);

    /// Reads the whole body, as every buffering codec does, and answers with
    /// its length -- or with what a codec makes of a failed read: the 408 of a
    /// stall.
    #[cfg(any(feature = "http1", feature = "http2"))]
    async fn read_whole(request: crate::http::Request) -> crate::http::Response {
        use http_body_util::BodyExt as _;

        use crate::response::IntoResponse as _;

        match request.into_body().collect().await {
            Ok(collected) => crate::http::Response::new(crate::http::body::Body::from(
                collected.to_bytes().len().to_string(),
            )),
            Err(error) => {
                crate::error::rejection::BodyRejection::read_failed(&*error).into_response()
            }
        }
    }

    /// A service answering with [`read_whole`].
    #[cfg(any(feature = "http1", feature = "http2"))]
    fn reading_service() -> crate::router::service::Service<()> {
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        crate::router::service::Service::new(document, read_whole)
    }

    /// A plaintext server over [`reading_service`] with `idle` as its limit.
    #[cfg(any(feature = "http1", feature = "http2"))]
    async fn idle_timed_server(
        idle: Option<Duration>,
    ) -> (
        std::net::SocketAddr,
        tokio::sync::oneshot::Sender<()>,
        tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
    ) {
        idle_timed_server_over(reading_service(), idle).await
    }

    /// [`idle_timed_server`] over `service`.
    #[cfg(any(feature = "http1", feature = "http2"))]
    async fn idle_timed_server_over(
        service: crate::router::service::Service<()>,
        idle: Option<Duration>,
    ) -> (
        std::net::SocketAddr,
        tokio::sync::oneshot::Sender<()>,
        tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
    ) {
        let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
        // Declaring the stall exactly where the timer sends it.
        let bound = Server::new(service.with_body_stall(idle.is_some()))
            .request_body_idle_timeout(idle)
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
                let _ = shutdown_receiver.await;
            }))
            .prepare()
            .await
            .expect("loopback listener binds");
        let address = bound.local_addrs()[0];
        (address, shutdown_sender, tokio::spawn(bound.serve()))
    }

    /// Everything the server sends before it closes, failing past
    /// [`STALL_BOUND`].
    #[cfg(feature = "http1")]
    async fn read_until_closed(stream: &mut tokio::net::TcpStream) -> String {
        use tokio::io::AsyncReadExt as _;

        let mut response = Vec::new();
        tokio::time::timeout(STALL_BOUND, stream.read_to_end(&mut response))
            .await
            .expect("the server answers and closes within the bound")
            .expect("the response reads");
        String::from_utf8(response).expect("the response is text")
    }

    /// RFC 9110 §15.5.9: a request the server stopped waiting for is a 408,
    /// and the `close` option keeps the client from framing what it sends next
    /// as a new request -- so the server also lets go of the socket.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_http1_body_that_stalls_is_answered_408_and_the_connection_closed() {
        use tokio::io::AsyncWriteExt as _;

        let (address, shutdown_sender, server) = idle_timed_server(Some(IDLE)).await;

        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        stream
            .write_all(STALLED_HEAD)
            .await
            .expect("request writes");
        let response = read_until_closed(&mut stream).await.to_ascii_lowercase();

        assert!(
            response.starts_with("http/1.1 408 request timeout\r\n"),
            "{response}"
        );
        assert!(response.contains("\r\nconnection: close\r\n"), "{response}");
        assert!(
            response.contains("\r\ncontent-type: application/problem+json\r\n"),
            "{response}"
        );
        assert!(
            response.contains(r#""detail":"the request body sent nothing for 200ms""#),
            "the 408 names the limit the body passed: {response}"
        );

        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }

    /// A service that waits `delay` before it reads its body, says on
    /// `reading` when it starts, and answers as [`reading_service`] does.
    #[cfg(feature = "http1")]
    fn late_reading_service(
        delay: Duration,
        reading: std::sync::Arc<tokio::sync::Notify>,
    ) -> crate::router::service::Service<()> {
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        crate::router::service::Service::new(document, move |request: crate::http::Request| {
            let reading = std::sync::Arc::clone(&reading);
            async move {
                tokio::time::sleep(delay).await;
                reading.notify_one();
                read_whole(request).await
            }
        })
    }

    /// The clock starts when the handler reads, not when the request arrives:
    /// a handler that waits three limits before reading, and then waits half
    /// of one for the rest of the body, reads it whole. Counted from arrival,
    /// the limit would long have passed.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_handler_that_reads_late_is_not_charged_for_the_wait() {
        use tokio::io::AsyncWriteExt as _;

        const LIMIT: Duration = Duration::from_millis(400);

        let reading = std::sync::Arc::new(tokio::sync::Notify::new());
        let service = late_reading_service(LIMIT * 3, std::sync::Arc::clone(&reading));
        let (address, shutdown_sender, server) = idle_timed_server_over(service, Some(LIMIT)).await;

        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        stream
            .write_all(
                b"POST / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 10\r\n\r\nabc",
            )
            .await
            .expect("the head and part of the body write");
        tokio::time::timeout(STALL_BOUND, reading.notified())
            .await
            .expect("the handler starts reading");
        tokio::time::sleep(LIMIT / 2).await;
        stream.write_all(b"defghij").await.expect("the rest writes");
        let response = read_until_closed(&mut stream).await;

        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        assert!(response.ends_with("\r\n\r\n10"), "{response}");

        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }

    /// A client sending `Expect: 100-continue` sends no body until it is told
    /// to, which happens on the handler's first read, so waiting for the
    /// `100 Continue` is not a stall: the clock starts with the read that
    /// sends it, here two limits after the request arrived.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_client_awaiting_100_continue_is_not_a_stall() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        const LIMIT: Duration = Duration::from_millis(400);
        const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";

        let reading = std::sync::Arc::new(tokio::sync::Notify::new());
        let service = late_reading_service(LIMIT * 2, reading);
        let (address, shutdown_sender, server) = idle_timed_server_over(service, Some(LIMIT)).await;

        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        stream
            .write_all(
                b"POST / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nExpect: 100-continue\r\nContent-Length: 3\r\n\r\n",
            )
            .await
            .expect("the head writes");
        let mut interim = vec![0_u8; CONTINUE.len()];
        tokio::time::timeout(STALL_BOUND, stream.read_exact(&mut interim))
            .await
            .expect("the server asks for the body")
            .expect("the interim response reads");
        assert_eq!(interim, CONTINUE, "{}", String::from_utf8_lossy(&interim));
        tokio::time::sleep(LIMIT / 2).await;
        stream.write_all(b"abc").await.expect("the body writes");
        let response = read_until_closed(&mut stream).await;

        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        assert!(response.ends_with("\r\n\r\n3"), "{response}");

        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }

    /// A response the handler returned before the body stalled stands: its
    /// head may already be on the wire, so the stall ends that response's
    /// body rather than turning it into a 408.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_response_returned_before_the_stall_stands() {
        use tokio::io::AsyncWriteExt as _;

        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        // Answers at once, echoing the request body as its own.
        let echo = crate::router::service::Service::new(
            document,
            |request: crate::http::Request| async move {
                crate::http::Response::new(request.into_body())
            },
        );
        let (address, shutdown_sender, server) = idle_timed_server_over(echo, Some(IDLE)).await;

        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        stream
            .write_all(STALLED_HEAD)
            .await
            .expect("request writes");
        let response = read_until_closed(&mut stream).await;

        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        assert!(!response.contains(" 408 "), "{response}");

        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }

    /// The limit is on the gap, not the total: a body whose every gap is under
    /// it is read whole however long it takes altogether.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_http1_body_arriving_steadily_outlives_its_idle_timeout() {
        use tokio::io::AsyncWriteExt as _;

        const LIMIT: Duration = Duration::from_secs(1);
        const GAP: Duration = Duration::from_millis(300);

        let (address, shutdown_sender, server) = idle_timed_server(Some(LIMIT)).await;

        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        stream
            .write_all(
                b"POST / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 10\r\n\r\n",
            )
            .await
            .expect("head writes");
        // Five gaps of 300 ms: 1.5 s altogether, past the limit, and never 1 s
        // without a byte.
        for chunk in [&b"ab"[..], b"cd", b"ef", b"gh", b"ij"] {
            tokio::time::sleep(GAP).await;
            stream.write_all(chunk).await.expect("chunk writes");
        }
        let response = read_until_closed(&mut stream).await;

        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        assert!(response.ends_with("\r\n\r\n10"), "{response}");

        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }

    /// `None` waits: a body that stalls well past [`IDLE`] is still read once
    /// the rest of it arrives.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_disabled_idle_timeout_waits_for_the_rest_of_the_body() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let (address, shutdown_sender, server) = idle_timed_server(None).await;

        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        stream
            .write_all(STALLED_HEAD)
            .await
            .expect("request writes");

        let mut early = [0_u8; 1];
        let answered = tokio::time::timeout(IDLE * 3, stream.read(&mut early)).await;
        assert!(
            answered.is_err(),
            "the server answered a body it was told to wait for"
        );

        stream.write_all(b"defghij").await.expect("the rest writes");
        let mut response = vec![0_u8; 256];
        let read = tokio::time::timeout(STALL_BOUND, stream.read(&mut response))
            .await
            .expect("the server answers within the bound")
            .expect("the response reads");
        let response = String::from_utf8_lossy(&response[..read]);
        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");

        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }

    /// A request body that yields one frame and then nothing, ever.
    #[cfg(feature = "http2")]
    struct SendsOnceThenStalls(Option<bytes::Bytes>);

    #[cfg(feature = "http2")]
    impl http_body::Body for SendsOnceThenStalls {
        type Data = bytes::Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<http_body::Frame<bytes::Bytes>, Self::Error>>> {
            match self.get_mut().0.take() {
                Some(data) => std::task::Poll::Ready(Some(Ok(http_body::Frame::data(data)))),
                None => std::task::Poll::Pending,
            }
        }
    }

    /// Over HTTP/2 the stall held one stream, so the 408 ends that stream and
    /// carries no `Connection` field, which RFC 9113 §8.2.2 makes malformed.
    #[cfg(feature = "http2")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_http2_body_that_stalls_is_answered_408_on_its_stream() {
        use hyper_util::rt::{TokioExecutor, TokioIo};

        let (address, shutdown_sender, server) = idle_timed_server(Some(IDLE)).await;

        let stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        let (mut sender, connection) =
            hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
                .await
                .expect("HTTP/2 handshake completes");
        let connection = tokio::spawn(connection);
        let request = hyper::Request::builder()
            .method("POST")
            .uri("http://localhost/")
            .body(SendsOnceThenStalls(Some(bytes::Bytes::from_static(b"abc"))))
            .expect("request builds");
        let response = tokio::time::timeout(STALL_BOUND, sender.send_request(request))
            .await
            .expect("the server answers within the bound")
            .expect("the request is answered");

        assert_eq!(response.status(), crate::http::StatusCode::REQUEST_TIMEOUT);
        assert!(
            !response
                .headers()
                .contains_key(crate::http::header::CONNECTION),
            "{:?}",
            response.headers()
        );
        assert_eq!(
            response.headers().get(crate::http::header::CONTENT_TYPE),
            Some(&crate::http::HeaderValue::from_static(
                "application/problem+json"
            )),
            "{:?}",
            response.headers()
        );
        let body = http_body_util::BodyExt::collect(response.into_body())
            .await
            .expect("the problem document reads")
            .to_bytes();
        let body = String::from_utf8_lossy(&body);
        assert!(
            body.contains(r#""detail":"the request body sent nothing for 200ms""#),
            "the 408 names the limit the body passed: {body}"
        );

        drop(sender);
        connection.abort();
        let _ = shutdown_sender.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }
}

/// `on_paused_clock`, the half of `TestRequest::send_timed` naming the
/// runtime: what it measures, its wall-clock guard, and the clock it leaves.
#[cfg(feature = "test-util")]
mod on_paused_clock {
    use std::time::Duration;

    use crate::server::request_body::on_paused_clock;

    /// A wait on a tokio timer passes at once in real time, and is measured
    /// on the paused clock, which is running again afterwards.
    ///
    /// The thread stalls between building the wait and running it, as a
    /// loaded host preempts it, and the hour measured is still the hour: the
    /// timer is set when the wait is first polled, on the paused clock, where
    /// `tokio::time::sleep` called here would fix its deadline on the running
    /// one and lose the stall from the hour.
    ///
    /// Its guard never expires, so how long the host takes to reach the
    /// timer is no input to the outcome; nextest's slow-timeout bounds a
    /// wait the timer fails to end, and the sibling test holds the guard.
    #[tokio::test]
    async fn an_hour_on_a_timer_is_measured_and_the_clock_resumed() {
        let hour = Duration::from_secs(60 * 60);
        let wait = async move { tokio::time::sleep(hour).await };
        std::thread::sleep(Duration::from_millis(5));
        let ((), waited) = on_paused_clock(wait, Duration::MAX)
            .await
            .expect("the timer ends the wait");

        assert!((hour..=hour + Duration::from_millis(1)).contains(&waited));
        // Pausing again succeeds only on a running clock.
        tokio::time::pause();
    }

    /// A wait nothing on the clock ends is cut off by the guard, which a
    /// paused clock cannot jump to.
    #[tokio::test]
    async fn a_wait_no_timer_ends_is_cut_off_by_the_guard() {
        let outcome =
            on_paused_clock(std::future::pending::<()>(), Duration::from_millis(20)).await;

        assert!(outcome.is_none());
        tokio::time::pause();
    }
}

/// The absolute target `TestClient::through_server` sends over prior-knowledge
/// HTTP/2: the request's own scheme and authority (RFC 9112 section 3.2.2),
/// then its `Host` header, then `localhost` (RFC 9113 section 8.3.1).
#[cfg(feature = "test-util")]
mod http2_target {
    use crate::{
        http::{body::Body, header::HOST},
        server::connection::test_client::http2_target,
    };

    fn target(uri: &str, host: Option<&str>) -> String {
        let mut request = http::Request::builder().uri(uri);
        if let Some(host) = host {
            request = request.header(HOST, host);
        }
        let request = request.body(Body::empty()).expect("a valid request");
        http2_target(&request)
            .expect("a target HTTP/2 can carry")
            .to_string()
    }

    #[test]
    fn an_absolute_form_target_keeps_its_own_scheme_and_authority() {
        assert_eq!(
            target("http://example.com/users/42?verbose=1", Some("other.test")),
            "http://example.com/users/42?verbose=1"
        );
        assert_eq!(
            target("https://example.com:8443/users/42", None),
            "https://example.com:8443/users/42"
        );
    }

    #[test]
    fn an_origin_form_target_takes_its_authority_from_the_host_header() {
        assert_eq!(
            target("/users/42?verbose=1", Some("example.com:8080")),
            "http://example.com:8080/users/42?verbose=1"
        );
    }

    #[test]
    fn an_origin_form_target_without_a_host_header_is_sent_to_localhost() {
        assert_eq!(target("/users/42", None), "http://localhost/users/42");
    }

    /// An authority without a scheme is no absolute form, and HTTP/2 needs
    /// both.
    #[test]
    fn an_authority_form_target_is_sent_to_the_host_header() {
        assert_eq!(
            target("example.com:443", Some("other.test")),
            "http://other.test/"
        );
    }
}

/// How the test client reports a connection that ended without a response.
#[cfg(all(feature = "test-util", feature = "http1"))]
mod test_client {
    use std::{
        io::{Error, ErrorKind},
        pin::Pin,
        task::{Context, Poll},
    };

    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

    use super::documentation_peer;
    use crate::{
        http::{Request, Response, body::Body},
        router::service::Service,
        server::{Server, connection::test_client::stall_on},
    };

    fn describing<F>(handler: impl Fn(Request) -> F + Send + Sync + 'static) -> Service<()>
    where
        F: Future<Output = Response> + Send + 'static,
    {
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        Service::new(document, handler)
    }

    /// A body with no first frame. It fails at once, or it never comes and
    /// holds its connection open past its end, until `held`'s sender drops.
    struct Unfinished {
        held: Option<std::sync::mpsc::Receiver<()>>,
    }

    impl http_body::Body for Unfinished {
        type Data = bytes::Bytes;
        type Error = crate::http::body::BoxError;

        fn poll_frame(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
            match self.held {
                None => Poll::Ready(Some(Err("the body failed".into()))),
                Some(_) => Poll::Pending,
            }
        }
    }

    impl Drop for Unfinished {
        fn drop(&mut self) {
            if let Some(held) = &self.held {
                // Every other task goes on. Bounded, so a test that fails ends.
                tokio::task::block_in_place(|| {
                    let _ = held.recv_timeout(std::time::Duration::from_secs(20));
                });
            }
        }
    }

    /// How an exchange answered with `headers` fields and an [`Unfinished`]
    /// body fails, which it must do without waiting.
    async fn failure(headers: usize, held: Option<std::sync::mpsc::Receiver<()>>) -> Error {
        let held = std::sync::Mutex::new(Some(Unfinished { held }));
        let service = describing(move |_| {
            let body = held.lock().expect("one request").take().expect("one");
            let mut response = Response::new(Body::from_body(body));
            for _ in 0..headers {
                response.headers_mut().append(
                    crate::http::header::WARNING,
                    crate::http::HeaderValue::from_static("x"),
                );
            }
            std::future::ready(response)
        });
        let exchange =
            Server::new(service).exchange(Request::new(Body::empty()), documentation_peer());
        tokio::time::timeout(std::time::Duration::from_secs(10), exchange)
            .await
            .expect("nothing is waited for")
            .expect_err("no response arrives")
    }

    /// A connection the server ended before it answered is reported with the
    /// server's reason beside the client's.
    #[tokio::test]
    async fn a_connection_the_server_ended_says_why() {
        let error = failure(0, None).await.to_string();

        assert!(error.contains("; the server ended it: "), "{error}");
    }

    /// One the client gave up on, as it does on more fields than it reads, is
    /// reported as the client's own failure where the server is still
    /// serving it, and without waiting for the server.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_answer_the_client_cannot_read_is_its_own_failure() {
        let (release, held) = std::sync::mpsc::channel();
        let error = failure(101, Some(held)).await;
        drop(release);

        let source = error.get_ref().expect("the client's failure");
        assert!(source.is::<hyper::Error>(), "{error:?}");
    }

    /// A stream whose writes, or whose reads, fail with one kind of error.
    struct Broken {
        write: Option<ErrorKind>,
        read: Option<ErrorKind>,
    }

    impl AsyncRead for Broken {
        fn poll_read(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            _: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            Poll::Ready(self.read.map_or(Ok(()), |kind| Err(kind.into())))
        }
    }

    impl AsyncWrite for Broken {
        fn poll_write(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            Poll::Ready(self.write.map_or(Ok(buf.len()), |kind| Err(kind.into())))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    /// A reset and a refused write are closes, marked as resets wherever they
    /// are met; an orderly close is marked none, and any other failure is the
    /// client's own.
    #[tokio::test]
    async fn only_a_close_is_read_as_one() {
        let stalled = |write, read| async move {
            let started = tokio::time::Instant::now();
            stall_on(Broken { write, read }, b"GET", started)
                .await
                .map(|closed| closed.is_reset())
                .map_err(|error: Error| error.kind())
        };

        assert_eq!(stalled(None, None).await, Ok(false));
        for closing in [
            ErrorKind::BrokenPipe,
            ErrorKind::ConnectionAborted,
            ErrorKind::ConnectionReset,
        ] {
            assert_eq!(stalled(Some(closing), None).await, Ok(true));
            assert_eq!(stalled(None, Some(closing)).await, Ok(true));
        }
        let other = ErrorKind::PermissionDenied;
        assert_eq!(stalled(Some(other), None).await, Err(other));
        assert_eq!(stalled(None, Some(other)).await, Err(other));
    }

    /// A refused head the connection holds whole is written whole, so the
    /// server's close is an orderly one; one past what it holds is a write
    /// refused. Either way its answer is read.
    #[tokio::test]
    async fn a_refused_head_is_reset_only_where_the_connection_cannot_hold_it() {
        let http1 =
            crate::server::protocol::http1::Http1Config::default().max_buffer_size(8 * 1024);
        for (padding, reset) in [
            (9_000, false),
            (20_000, false),
            (63_000, false),
            // Past what the server reads before it refuses, and the 64 KiB.
            (256 * 1024, true),
        ] {
            let head = format!(
                "GET / HTTP/1.1\r\nhost: example\r\nx-padding: {}",
                "a".repeat(padding)
            );
            let closed = Server::new(super::test_service())
                .http1(http1)
                .stall(head.into(), documentation_peer())
                .await
                .expect("the connection closes");

            assert_eq!(closed.is_reset(), reset, "{padding} octets");
            assert!(
                closed.received().starts_with(b"HTTP/1.1 431 "),
                "{padding} octets: {closed:?}"
            );
        }
    }
}

/// What a connection's streams pass through to the one accepted, and what
/// ALPN pins of it.
#[cfg(feature = "http1")]
mod accepted_stream {
    use std::{
        io::IoSlice,
        pin::Pin,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        task::{Context, Poll},
    };

    use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, ReadBuf};

    use super::{documentation_peer, test_service};
    use crate::{
        extract::connection::{Connection, TlsIdentity},
        http::{Request, Response, body::Body},
        router::service::Service,
        server::Server,
    };

    /// A connection whose handshake settled on `alpn`.
    fn settled_on(alpn: &[u8]) -> Connection {
        Connection::from_tls_peer(
            std::net::SocketAddr::from(([192, 0, 2, 1], 50_000)),
            std::net::SocketAddr::from(([192, 0, 2, 2], 443)),
            TlsIdentity::default().with_alpn_protocol(alpn),
        )
    }

    /// A stream that counts the vectored writes made on it.
    struct Gathering {
        io: tokio::io::DuplexStream,
        vectored: bool,
        gathered: Arc<AtomicUsize>,
    }

    impl AsyncRead for Gathering {
        fn poll_read(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            Pin::new(&mut self.io).poll_read(context, buf)
        }
    }

    impl AsyncWrite for Gathering {
        fn poll_write(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            Pin::new(&mut self.io).poll_write(context, buf)
        }

        fn poll_write_vectored(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
            buffers: &[IoSlice<'_>],
        ) -> Poll<std::io::Result<usize>> {
            self.gathered.fetch_add(1, Ordering::Relaxed);
            Pin::new(&mut self.io).poll_write_vectored(context, buffers)
        }

        fn is_write_vectored(&self) -> bool {
            self.vectored
        }

        fn poll_flush(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
        ) -> Poll<std::io::Result<()>> {
            Pin::new(&mut self.io).poll_flush(context)
        }

        fn poll_shutdown(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
        ) -> Poll<std::io::Result<()>> {
            Pin::new(&mut self.io).poll_shutdown(context)
        }
    }

    /// A response is gathered into vectored writes exactly where the stream
    /// accepted says it takes them, whether or not a byte was read ahead.
    #[tokio::test]
    async fn a_response_is_gathered_where_the_stream_takes_it() {
        for connection in [documentation_peer, || settled_on(b"http/1.1")] {
            for vectored in [true, false] {
                let document = kynos_openapi::Document::new(
                    kynos_openapi::SpecVersion::V3_1,
                    kynos_openapi::Info::new("Test", "1"),
                );
                let service: Service<()> = Service::new(document, |_: Request| async {
                    Response::new(Body::from_bytes(bytes::Bytes::from(vec![b'x'; 32 * 1024])))
                });
                let (mut client, io) = tokio::io::duplex(64 * 1024);
                let gathered = Arc::new(AtomicUsize::new(0));
                let io = Gathering {
                    io,
                    vectored,
                    gathered: Arc::clone(&gathered),
                };
                let serving = tokio::spawn(
                    Server::new(service)
                        .serve_io(io, connection())
                        .expect("the default configuration is accepted"),
                );

                client
                    .write_all(b"GET / HTTP/1.1\r\nhost: example\r\nconnection: close\r\n\r\n")
                    .await
                    .expect("the request is written");
                let mut response = Vec::new();
                client
                    .read_to_end(&mut response)
                    .await
                    .expect("the response is read");

                assert!(response.starts_with(b"HTTP/1.1 200 "));
                assert!(response.ends_with(&vec![b'x'; 32 * 1024]));
                assert_eq!(gathered.load(Ordering::Relaxed) > 0, vectored);
                serving
                    .await
                    .expect("the connection task joins")
                    .expect("the connection ends cleanly");
            }
        }
    }

    /// A response is flushed through to a stream that holds what it is
    /// written, so a client of a connection kept alive is answered.
    #[tokio::test(start_paused = true)]
    async fn a_response_is_flushed_to_the_stream_accepted() {
        for connection in [documentation_peer(), settled_on(b"http/1.1")] {
            let (mut client, io) = tokio::io::duplex(64 * 1024);
            let serving = tokio::spawn(
                Server::new(test_service())
                    .serve_io(tokio::io::BufWriter::new(io), connection)
                    .expect("the default configuration is accepted"),
            );
            client
                .write_all(b"GET / HTTP/1.1\r\nhost: example\r\n\r\n")
                .await
                .expect("the request is written");

            let mut status = [0; 12];
            let answered = client.read_exact(&mut status);
            tokio::time::timeout(std::time::Duration::from_secs(1), answered)
                .await
                .expect("the response is not held back")
                .expect("the status line is read");
            assert_eq!(&status, b"HTTP/1.1 200");
            serving.abort();
        }
    }

    /// A handler reads the length its request declared, through whatever
    /// wraps the body, and none where the body is chunked.
    #[tokio::test]
    async fn a_request_body_reports_the_length_it_declares() {
        for (framing, body, expected) in [
            ("content-length: 2", "ok", Some(2)),
            ("transfer-encoding: chunked", "2\r\nok\r\n0\r\n\r\n", None),
        ] {
            let (sender, read) = tokio::sync::oneshot::channel();
            let sender = std::sync::Mutex::new(Some(sender));
            let document = kynos_openapi::Document::new(
                kynos_openapi::SpecVersion::V3_1,
                kynos_openapi::Info::new("Test", "1"),
            );
            let service: Service<()> = Service::new(document, move |request: Request| {
                let length = http_body::Body::size_hint(request.body()).exact();
                let sender = sender.lock().expect("one request").take().expect("one");
                sender.send(length).expect("the length is waited for");
                std::future::ready(Response::new(Body::empty()))
            });
            let (mut client, io) = tokio::io::duplex(64 * 1024);
            let serving = tokio::spawn(
                Server::new(service)
                    .serve_io(io, documentation_peer())
                    .expect("the default configuration is accepted"),
            );
            client
                .write_all(
                    format!("POST / HTTP/1.1\r\nhost: example\r\n{framing}\r\n\r\n{body}")
                        .as_bytes(),
                )
                .await
                .expect("the request is written");

            let length = read.await.expect("the handler runs");
            assert_eq!(length, expected, "{framing}");
            serving.abort();
        }
    }

    /// Marking an exchange already marked leaves it marked.
    #[test]
    fn an_exchange_is_marked_once_for_all() {
        let exchange = crate::server::connection::linger::Exchange::default();
        assert!(!exchange.is_unread());

        for _ in 0..2 {
            exchange.mark(exchange.current());
            assert!(exchange.is_unread());
        }
    }

    /// A peer that closes before its first byte ends its connection without
    /// a failure, which nothing it did was.
    #[tokio::test]
    async fn a_peer_that_never_speaks_ends_a_settled_connection() {
        let (client, io) = tokio::io::duplex(64);
        let serving = Server::new(test_service())
            .serve_io(io, settled_on(b"http/1.1"))
            .expect("the default configuration is accepted");
        drop(client);

        tokio::spawn(serving)
            .await
            .expect("the connection task joins")
            .expect("the connection ends cleanly");
    }

    /// A protocol Kynos does not name pins nothing, so what the client speaks
    /// is sniffed as it is where no protocol was settled.
    #[cfg(feature = "http2")]
    #[tokio::test]
    async fn a_connection_settled_on_another_protocol_is_sniffed() {
        const SETTINGS: u8 = 0x4;

        let (mut client, io) = tokio::io::duplex(64 * 1024);
        let serving = tokio::spawn(
            Server::new(test_service())
                .serve_io(io, settled_on(b"acme-tls/1"))
                .expect("the default configuration is accepted"),
        );
        client
            .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0")
            .await
            .expect("the preface and an empty SETTINGS write");

        let mut header = [0_u8; 9];
        client
            .read_exact(&mut header)
            .await
            .expect("the server answers the preface");
        assert_eq!(header[3], SETTINGS, "{header:?}");
        serving.abort();
    }
}

/// The PROXY protocol header a trusted proxy opens a connection with: what the
/// reader admits and refuses, and what a listener does with it.
mod proxy_protocol {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    use crate::{
        extract::connection::TransportAddress,
        http::forwarded::{ProxyHeader, TrustedProxies},
        server::{
            accept::Peer,
            proxy_protocol::{Header, Malformed, Parsed, parse, receive},
        },
    };

    const V2_SIGNATURE: &[u8] = b"\r\n\r\n\0\r\nQUIT\n";

    /// A version 2 header with `command`, `family` and `block`, its length the
    /// block's.
    fn v2(command: u8, family: u8, block: &[u8]) -> Vec<u8> {
        let mut header = V2_SIGNATURE.to_vec();
        header.push(0x20 | command);
        header.push(family);
        let length = u16::try_from(block.len()).expect("a block fits the length field");
        header.extend_from_slice(&length.to_be_bytes());
        header.extend_from_slice(block);
        header
    }

    /// An IPv4 address block: source, destination, then their ports.
    fn ipv4_block(source: SocketAddr) -> Vec<u8> {
        let SocketAddr::V4(source) = source else {
            panic!("an IPv4 source");
        };
        let mut block = source.ip().octets().to_vec();
        block.extend_from_slice(&[192, 0, 2, 2]);
        block.extend_from_slice(&source.port().to_be_bytes());
        block.extend_from_slice(&443_u16.to_be_bytes());
        block
    }

    /// An IPv6 address block: source, destination, then their ports.
    fn ipv6_block(source: SocketAddr) -> Vec<u8> {
        let SocketAddr::V6(source) = source else {
            panic!("an IPv6 source");
        };
        let mut block = source.ip().octets().to_vec();
        block.extend_from_slice(&Ipv6Addr::LOCALHOST.octets());
        block.extend_from_slice(&source.port().to_be_bytes());
        block.extend_from_slice(&443_u16.to_be_bytes());
        block
    }

    fn client_v4() -> SocketAddr {
        SocketAddr::new(Ipv4Addr::new(203, 0, 113, 7).into(), 4711)
    }

    fn client_v6() -> SocketAddr {
        SocketAddr::new(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).into(), 50000)
    }

    /// `header` reads whole, as `expected`, with what follows it left unread;
    /// and every prefix of it reads as a header still arriving, so a reader
    /// fed one byte at a time reaches the same answer.
    #[track_caller]
    fn admits(header: &[u8], expected: Header) {
        let mut connection = header.to_vec();
        connection.extend_from_slice(b"GET / HTTP/1.1\r\n");
        assert_eq!(
            parse(&connection),
            Ok(Parsed::Complete(expected, header.len())),
            "{header:?}"
        );
        // Read at its last byte, so a peer that then waits is not waited for.
        assert_eq!(
            parse(header),
            Ok(Parsed::Complete(expected, header.len())),
            "{header:?}"
        );
        for end in 0..header.len() {
            assert_eq!(
                parse(&header[..end]),
                Ok(Parsed::Partial),
                "{:?}",
                &header[..end]
            );
        }
    }

    #[track_caller]
    fn refuses(connection: &[u8]) {
        assert_eq!(parse(connection), Err(Malformed), "{connection:?}");
    }

    #[test]
    fn version_1_names_an_ipv4_or_ipv6_client() {
        admits(
            b"PROXY TCP4 203.0.113.7 192.0.2.2 4711 443\r\n",
            Header::Relayed(client_v4()),
        );
        admits(
            b"PROXY TCP6 2001:db8::1 ::1 50000 443\r\n",
            Header::Relayed(client_v6()),
        );
        admits(
            b"PROXY TCP4 0.0.0.0 255.255.255.255 0 65535\r\n",
            Header::Relayed(SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), 0)),
        );
    }

    /// `UNKNOWN` names no client, and the specification says to ignore
    /// whatever follows it on the line.
    #[test]
    fn version_1_unknown_leaves_the_socket_peer() {
        admits(b"PROXY UNKNOWN\r\n", Header::Local);
        admits(
            b"PROXY UNKNOWN ffff:f...f:ffff ffff:f...f:ffff 65535 65535\r\n",
            Header::Local,
        );
    }

    /// The longest line the specification allows is 107 bytes, its CRLF
    /// included; a reader may give up on one longer.
    #[test]
    fn version_1_is_at_most_107_bytes() {
        let mut longest = b"PROXY UNKNOWN ".to_vec();
        longest.resize(105, b'x');
        longest.extend_from_slice(b"\r\n");
        admits(&longest, Header::Local);

        let mut longer = b"PROXY UNKNOWN ".to_vec();
        longer.resize(106, b'x');
        longer.extend_from_slice(b"\r\n");
        refuses(&longer);
        // Refused once the 107th byte arrives without a line end.
        refuses(&longer[..107]);
        assert_eq!(parse(&longer[..106]), Ok(Parsed::Partial));
    }

    #[test]
    fn version_1_refuses_what_the_grammar_does_not_admit() {
        for line in [
            &b"PROXY TCP4 203.0.113.7 192.0.2.2 4711 443\n"[..],
            b"PROXY TCP4 203.0.113.7 192.0.2.2 4711 443\r\r\n",
            b"PROXY TCP4 203.0.113.7 192.0.2.2 4711\r\n",
            b"PROXY TCP4 203.0.113.7 192.0.2.2 4711 443 80\r\n",
            b"PROXY TCP4 203.0.113.7  192.0.2.2 4711 443\r\n",
            b"PROXY TCP4 203.0.113.7 192.0.2.2 4711 443 \r\n",
            b"PROXY TCP4 203.0.113.7 192.0.2.2 +4711 443\r\n",
            b"PROXY TCP4 203.0.113.7 192.0.2.2 65536 443\r\n",
            b"PROXY TCP4 203.0.113.7 192.0.2.2 4711 -1\r\n",
            b"PROXY TCP4 203.0.113.7 192.0.2.2  443\r\n",
            b"PROXY TCP4 203.0.113.7 192.0.2.2 004711 443\r\n",
            b"PROXY TCP4 203.0.113.07 192.0.2.2 4711 443\r\n",
            b"PROXY TCP4 2001:db8::1 ::1 50000 443\r\n",
            b"PROXY TCP6 203.0.113.7 192.0.2.2 4711 443\r\n",
            b"PROXY TCP4 203.0.113.7 not-an-address 4711 443\r\n",
            b"PROXY TCP5 203.0.113.7 192.0.2.2 4711 443\r\n",
            b"PROXY tcp4 203.0.113.7 192.0.2.2 4711 443\r\n",
            b"PROXY UNKNOWNx\r\n",
            b"PROXY \r\n",
            b"proxy TCP4 203.0.113.7 192.0.2.2 4711 443\r\n",
            b"PROXY  TCP4 203.0.113.7 192.0.2.2 4711 443\r\n",
        ] {
            refuses(line);
        }
    }

    #[test]
    fn version_2_names_an_ipv4_or_ipv6_client_over_either_transport() {
        let ipv4 = ipv4_block(client_v4());
        let ipv6 = ipv6_block(client_v6());
        admits(&v2(1, 0x11, &ipv4), Header::Relayed(client_v4()));
        admits(&v2(1, 0x12, &ipv4), Header::Relayed(client_v4()));
        admits(&v2(1, 0x21, &ipv6), Header::Relayed(client_v6()));
        admits(&v2(1, 0x22, &ipv6), Header::Relayed(client_v6()));
    }

    /// TLVs follow the address block inside the stated length, and are read
    /// past.
    #[test]
    fn version_2_reads_past_its_tlvs() {
        let mut block = ipv4_block(client_v4());
        // PP2_TYPE_AUTHORITY, then PP2_TYPE_NOOP.
        block.extend_from_slice(&[0x02, 0x00, 0x07]);
        block.extend_from_slice(b"example");
        block.extend_from_slice(&[0x04, 0x00, 0x00]);
        admits(&v2(1, 0x11, &block), Header::Relayed(client_v4()));
    }

    /// `LOCAL` is the proxy's own connection, whatever family it states, and
    /// an unspecified or Unix family names no client this server reports.
    #[test]
    fn version_2_without_an_ip_client_leaves_the_socket_peer() {
        admits(&v2(0, 0x00, &[]), Header::Local);
        admits(&v2(0, 0x11, &ipv4_block(client_v4())), Header::Local);
        admits(&v2(0, 0xff, b"anything"), Header::Local);
        admits(&v2(1, 0x00, &[]), Header::Local);
        admits(&v2(1, 0x31, &[0; 216]), Header::Local);
        admits(&v2(1, 0x32, &[0; 216]), Header::Local);
    }

    #[test]
    fn version_2_refuses_what_the_specification_does_not_list() {
        let block = ipv4_block(client_v4());
        let mut version_1 = v2(1, 0x11, &block);
        version_1[12] = 0x11;
        refuses(&version_1);
        let mut version_3 = v2(1, 0x11, &block);
        version_3[12] = 0x31;
        refuses(&version_3);
        refuses(&v2(2, 0x11, &block));
        refuses(&v2(0x0f, 0x11, &block));
        for family in [0x01, 0x02, 0x10, 0x13, 0x20, 0x41] {
            refuses(&v2(1, family, &block));
        }
    }

    /// A block shorter than its family's addresses is refused at the fixed
    /// part, before the rest is waited for.
    #[test]
    fn version_2_refuses_a_block_too_short_for_its_family() {
        refuses(&v2(1, 0x11, &[0; 11])[..16]);
        refuses(&v2(1, 0x21, &[0; 35])[..16]);
        refuses(&v2(1, 0x31, &[0; 215])[..16]);
        assert_eq!(
            parse(&v2(1, 0x11, &[0; 12])[..16]),
            Ok(Parsed::Partial),
            "a long enough block is waited for"
        );
    }

    /// A connection that opens with anything else is refused at the first
    /// byte that tells, not at the deadline.
    #[test]
    fn a_connection_without_a_header_is_refused_as_soon_as_it_tells() {
        refuses(b"G");
        refuses(b"GET / HTTP/1.1\r\n");
        refuses(b"PRI * HTTP/2.0\r\n");
        refuses(b"\x16\x03\x01");
        refuses(b"PX");
        refuses(b"\r\n\r\nX");
        assert_eq!(parse(b""), Ok(Parsed::Partial));
        assert_eq!(parse(b"P"), Ok(Parsed::Partial));
        assert_eq!(parse(b"\r\n\r\n\0"), Ok(Parsed::Partial));
    }

    /// A stream holding what its peer already sent, which counts
    /// its reads and records each call a writer makes on it.
    struct Recording {
        unread: Vec<u8>,
        reads: usize,
        vectored: bool,
        calls: Vec<&'static str>,
    }

    impl Recording {
        fn new(unread: Vec<u8>, vectored: bool) -> Self {
            Self {
                unread,
                reads: 0,
                vectored,
                calls: Vec::new(),
            }
        }
    }

    impl tokio::io::AsyncRead for Recording {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            self.reads += 1;
            let taken = self.unread.len().min(buf.remaining());
            buf.put_slice(&self.unread[..taken]);
            self.unread.drain(..taken);
            std::task::Poll::Ready(Ok(()))
        }
    }

    impl tokio::io::AsyncWrite for Recording {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            self.calls.push("write");
            std::task::Poll::Ready(Ok(buf.len()))
        }

        fn poll_write_vectored(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buffers: &[std::io::IoSlice<'_>],
        ) -> std::task::Poll<std::io::Result<usize>> {
            self.calls.push("write_vectored");
            std::task::Poll::Ready(Ok(buffers.iter().map(|buffer| buffer.len()).sum()))
        }

        fn is_write_vectored(&self) -> bool {
            self.vectored
        }

        fn poll_flush(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            self.calls.push("flush");
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            self.calls.push("shutdown");
            std::task::Poll::Ready(Ok(()))
        }
    }

    /// The longest header is read in few reads, each with room for as much
    /// again as came before, and the reader never holds more of the connection
    /// than that header could take.
    #[tokio::test]
    async fn the_longest_header_is_read_in_few_bounded_reads() {
        let header = v2(0, 0x00, &vec![0; usize::from(u16::MAX)]);
        // Enough behind it that the reader could take too much.
        let mut sent = header.clone();
        sent.resize(4 * header.len(), b'x');
        let mut io = Recording::new(sent, true);

        let (read, mut rewound) = receive(&mut io).await.expect("a whole header");
        assert_eq!(read, Header::Local);
        let mut unread = [0; 1];
        let held = tokio::io::AsyncReadExt::read(&mut rewound, &mut unread);
        held.await.expect("the rest is readable");

        // 128 bytes doubled to 64 KiB is nine steps, and the tail one more.
        assert!(io.reads <= 13, "{} reads", io.reads);
        assert!(
            io.unread.len() >= 3 * header.len() - 1,
            "{} octets past the header were taken",
            3 * header.len() - io.unread.len()
        );
    }

    /// What a header was read off is written to as it was before: each call
    /// reaches the stream, and whether it gathers writes is its own answer.
    #[tokio::test]
    async fn a_stream_is_written_through_its_header() {
        use tokio::io::{AsyncWrite as _, AsyncWriteExt as _};

        for vectored in [true, false] {
            let mut io = Recording::new(v2(0, 0x00, &[]), vectored);
            let (_, mut rewound) = receive(&mut io).await.expect("a whole header");
            assert_eq!(rewound.is_write_vectored(), vectored);

            assert_eq!(rewound.write(b"four").await.expect("a write"), 4);
            let parts = [b"two", b"too"].map(|part| std::io::IoSlice::new(part));
            let written = rewound.write_vectored(&parts).await;
            assert_eq!(written.expect("a vectored write"), 6);
            rewound.flush().await.expect("a flush");
            rewound.shutdown().await.expect("a shutdown");

            assert_eq!(io.calls, ["write", "write_vectored", "flush", "shutdown"]);
        }
    }

    /// A peer whose header was read owes none, whoever it named.
    #[test]
    fn a_peer_whose_header_was_read_owes_none() {
        for header in [Header::Local, Header::Relayed(client_v4())] {
            let mut peer = Peer::from(TransportAddress::from(client_v6()));
            peer.proxied = true;
            assert!(!peer.relayed(header).proxied, "{header:?}");
        }
    }

    /// A peer is trusted to send a header exactly where the policy believes
    /// it: by address or network, in either IPv4 form, or as any nearest hop.
    /// The field the policy names plays no part.
    #[test]
    fn a_peer_is_trusted_where_the_policy_believes_it() {
        let balancer: IpAddr = Ipv4Addr::new(10, 0, 0, 5).into();
        let mapped: IpAddr = Ipv4Addr::new(10, 0, 0, 5).to_ipv6_mapped().into();
        let other: IpAddr = Ipv4Addr::new(192, 0, 2, 9).into();

        let network = "10.0.0.0/8".parse().expect("a network");
        let networks = TrustedProxies::networks(ProxyHeader::XForwarded, [network]);
        assert!(networks.trusts_peer(balancer));
        assert!(networks.trusts_peer(mapped));
        assert!(!networks.trusts_peer(other));

        let addresses = TrustedProxies::addresses(ProxyHeader::Forwarded, [balancer]);
        assert!(addresses.trusts_peer(mapped));
        assert!(!addresses.trusts_peer(other));

        assert!(TrustedProxies::hops(ProxyHeader::Forwarded, 1).trusts_peer(other));
        assert!(TrustedProxies::everyone(ProxyHeader::Forwarded).trusts_peer(other));
        assert!(!TrustedProxies::hops(ProxyHeader::Forwarded, 0).trusts_peer(other));
        assert!(!TrustedProxies::none().trusts_peer(balancer));
        let unnamed = TrustedProxies::none().and_addresses([balancer]);
        assert!(!unnamed.trusts_peer(balancer));
    }

    /// A service answering with the peer its connection reports.
    #[cfg(feature = "http1")]
    fn peer_service() -> crate::router::service::Service<()> {
        use crate::extract::connection::{Connection, TransportAddress};

        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        crate::router::service::Service::new(document, |request: crate::http::Request| {
            let peer = match request
                .extensions()
                .get::<Connection>()
                .expect("a served request carries its connection")
                .peer()
            {
                TransportAddress::Ip(address) => address.to_string(),
                other => format!("{other:?}"),
            };
            async move {
                crate::http::Response::new(crate::http::body::Body::from_bytes(bytes::Bytes::from(
                    peer,
                )))
            }
        })
    }

    /// A loopback server requiring a header from the peers `trusted` believes,
    /// with `configure` applied before it prepares.
    #[cfg(feature = "http1")]
    async fn proxied_server(
        trusted: TrustedProxies,
        configure: impl FnOnce(crate::server::Server<()>) -> crate::server::Server<()>,
    ) -> (
        SocketAddr,
        tokio::sync::oneshot::Sender<()>,
        tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
    ) {
        let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
        let bound = configure(crate::server::Server::new(peer_service()))
            .bind((Ipv4Addr::LOCALHOST, 0))
            .proxy_protocol(trusted)
            .graceful_shutdown(crate::server::shutdown::Shutdown::on(async move {
                let _ = shutdown_receiver.await;
            }))
            .prepare()
            .await
            .expect("loopback listener binds");
        let address = bound.local_addrs()[0];
        (address, shutdown_sender, tokio::spawn(bound.serve()))
    }

    /// The loopback client, which every test here connects from.
    #[cfg(feature = "http1")]
    fn loopback() -> TrustedProxies {
        TrustedProxies::addresses(ProxyHeader::Forwarded, [Ipv4Addr::LOCALHOST.into()])
    }

    /// Sends `preface` and one request in a single write, so the request
    /// arrives in the read that takes the header, and reads until the server
    /// closes. A connection closed unanswered reads as empty.
    #[cfg(feature = "http1")]
    async fn exchange(address: SocketAddr, preface: Vec<u8>) -> String {
        use std::io::{Read as _, Write as _};

        tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(address).expect("server accepts");
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .expect("a read timeout sets");
            let mut sent = preface;
            sent.extend_from_slice(
                b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            );
            stream.write_all(&sent).expect("request writes");
            let mut response = Vec::new();
            // A close with the request unread may reset rather than end.
            let _ = stream.read_to_end(&mut response);
            String::from_utf8(response).expect("a text response")
        })
        .await
        .expect("blocking client joins")
    }

    #[cfg(feature = "http1")]
    async fn stop(
        shutdown: tokio::sync::oneshot::Sender<()>,
        server: tokio::task::JoinHandle<crate::error::Result<crate::server::lifecycle::Stopped>>,
    ) {
        let _ = shutdown.send(());
        server
            .await
            .expect("server task joins")
            .expect("server exits cleanly");
    }

    /// The client a trusted proxy's header names is the connection's peer,
    /// in either version, and the request that follows it in the same read
    /// is served.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_trusted_proxys_header_names_the_peer() {
        let (address, shutdown, server) = proxied_server(loopback(), |server| server).await;

        let v1 = b"PROXY TCP4 203.0.113.7 192.0.2.2 4711 443\r\n".to_vec();
        let response = exchange(address, v1).await;
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(response.ends_with("\r\n\r\n203.0.113.7:4711"), "{response}");

        let mut block = ipv6_block(client_v6());
        block.extend_from_slice(&[0x04, 0x00, 0x02, 0, 0]);
        let response = exchange(address, v2(1, 0x21, &block)).await;
        assert!(
            response.ends_with("\r\n\r\n[2001:db8::1]:50000"),
            "{response}"
        );

        // TLVs past what the first read takes: the header is read in more.
        let mut block = ipv4_block(client_v4());
        block.extend_from_slice(&[0x04, 0x01, 0x2c]);
        block.extend_from_slice(&[0; 300]);
        let response = exchange(address, v2(1, 0x11, &block)).await;
        assert!(response.ends_with("\r\n\r\n203.0.113.7:4711"), "{response}");

        stop(shutdown, server).await;
    }

    /// A header naming no client, such as a load balancer's health check,
    /// leaves the socket's own peer.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_header_naming_no_client_leaves_the_socket_peer() {
        let (address, shutdown, server) = proxied_server(loopback(), |server| server).await;

        for preface in [v2(0, 0x00, &[]), b"PROXY UNKNOWN\r\n".to_vec()] {
            let response = exchange(address, preface).await;
            assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
            assert!(response.contains("\r\n\r\n127.0.0.1:"), "{response}");
        }

        stop(shutdown, server).await;
    }

    /// A trusted peer that sends no header, or a malformed one, is closed
    /// unanswered.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_trusted_peer_without_a_valid_header_is_closed_unanswered() {
        let (address, shutdown, server) = proxied_server(loopback(), |server| server).await;

        for preface in [
            Vec::new(),
            b"PROXY TCP4 203.0.113.7 192.0.2.2 4711\r\n".to_vec(),
            v2(2, 0x11, &ipv4_block(client_v4())),
        ] {
            assert_eq!(exchange(address, preface).await, "");
        }

        stop(shutdown, server).await;
    }

    /// A peer the policy does not believe is served as it is: no header is
    /// read from it, so one it sends is the start of a malformed request
    /// rather than a claim to another address.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_untrusted_peer_is_served_without_a_header() {
        let elsewhere =
            TrustedProxies::addresses(ProxyHeader::Forwarded, [Ipv4Addr::new(192, 0, 2, 1).into()]);
        let (address, shutdown, server) = proxied_server(elsewhere, |server| server).await;

        let response = exchange(address, Vec::new()).await;
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(response.contains("\r\n\r\n127.0.0.1:"), "{response}");

        let v1 = b"PROXY TCP4 203.0.113.7 192.0.2.2 4711 443\r\n".to_vec();
        let response = exchange(address, v1).await;
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");

        stop(shutdown, server).await;
    }

    /// A trusted peer that sends nothing is closed at the first-head
    /// deadline, which the header is read within.
    #[cfg(feature = "http1")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_silent_trusted_peer_is_closed_at_the_first_head_deadline() {
        use std::{io::Read as _, time::Duration};

        let (address, shutdown, server) = proxied_server(loopback(), |server| {
            server.http1(
                crate::server::protocol::http1::Http1Config::default()
                    .header_read_timeout(Some(Duration::from_millis(200))),
            )
        })
        .await;

        let (read, elapsed) = tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(address).expect("server accepts");
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .expect("a read timeout sets");
            let started = std::time::Instant::now();
            let mut response = Vec::new();
            let read = stream.read_to_end(&mut response).map(|_| response);
            (read, started.elapsed())
        })
        .await
        .expect("blocking client joins");

        assert_eq!(read.expect("the server closes the connection"), b"");
        assert!(elapsed < Duration::from_secs(5), "closed after {elapsed:?}");

        stop(shutdown, server).await;
    }

    /// The header precedes the TLS handshake, and the client it names is the
    /// peer of the requests served over it.
    #[cfg(all(feature = "tls", feature = "http1"))]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_header_precedes_the_tls_handshake() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tokio_rustls::rustls::pki_types::ServerName;

        let (address, authority, shutdown, server) =
            super::tls_server_with(peer_service(), |server| server.proxy_protocol(loopback()))
                .await;

        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("server accepts");
        stream
            .write_all(b"PROXY TCP4 203.0.113.7 192.0.2.2 4711 443\r\n")
            .await
            .expect("header writes");
        let mut client = super::alpn_connector(authority.as_bytes(), &[b"http/1.1"])
            .connect(
                ServerName::try_from("localhost").expect("valid DNS name"),
                stream,
            )
            .await
            .expect("the handshake follows the header");
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .expect("request writes");
        let mut response = String::new();
        client
            .read_to_string(&mut response)
            .await
            .expect("response reads");

        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        assert!(response.ends_with("\r\n\r\n203.0.113.7:4711"), "{response}");
        stop(shutdown, server).await;
    }
}

/// Witnesses a type that crosses a task boundary, and is shared across one.
fn assert_send_sync<T: Send + Sync>() {}

/// A configured server, and the trigger it holds, can be shared, so a
/// `TestClient` driving one is shared too.
#[test]
fn a_server_and_its_shutdown_trigger_are_send_and_sync() {
    assert_send_sync::<super::shutdown::Shutdown>();
    assert_send_sync::<super::Server<()>>();
}

/// A trigger's waits can be awaited on a spawned task.
#[test]
fn a_shutdown_triggers_waits_are_send() {
    fn assert_send<T: Send>(_: T) {}

    let shutdown = super::shutdown::Shutdown::on(async {});
    assert_send(shutdown.begun());
    assert_send(shutdown.forced());
}

/// Serves `io` as a listener's connection, under a stop the caller signals.
#[cfg(feature = "http1")]
fn accepted(
    io: tokio::io::DuplexStream,
    service: crate::router::service::Service<()>,
    http1: super::Http1Config,
    lifecycle: tokio::sync::watch::Receiver<super::Lifecycle>,
) -> tokio::task::JoinHandle<()> {
    let config = super::TransportConfig {
        http1,
        #[cfg(feature = "http2")]
        http2: super::Http2Config::default(),
        #[cfg(feature = "tls")]
        tls: None,
        shutdown_timeout: std::time::Duration::from_secs(25),
        max_connections: std::num::NonZeroUsize::new(1).expect("one is non-zero"),
        request_body_idle_timeout: Some(std::time::Duration::from_secs(30)),
    };
    let address = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 80));
    tokio::spawn(crate::server::connection::serve_connection(
        io,
        crate::extract::connection::TransportAddress::from(address).into(),
        address.into(),
        std::sync::Arc::new(service),
        config,
        lifecycle,
    ))
}

/// A stop is seen by a connection whose own work spends tokio's cooperative
/// budget on every poll, so a saturated pipeline cannot outlast the drain.
#[cfg(feature = "http1")]
#[tokio::test(start_paused = true)]
async fn a_stop_is_seen_though_every_poll_spends_the_budget() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    const PIPELINED: usize = 200;
    /// The request whose handler begins the drain, mid-poll.
    const STOPPING: usize = 3;

    let (stop, lifecycle) = tokio::sync::watch::channel(super::Lifecycle::Running);
    let served = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&served);
    let document = kynos_openapi::Document::new(
        kynos_openapi::SpecVersion::V3_1,
        kynos_openapi::Info::new("Test", "1"),
    );
    let exhausting = crate::router::service::Service::new(document, move |_| {
        if counted.fetch_add(1, Ordering::Relaxed) + 1 == STOPPING {
            stop.send_replace(super::Lifecycle::Draining);
        }
        async {
            // Past the 128 a poll is given, so each spends all of its own
            // while a request is still buffered.
            for _ in 0..200 {
                tokio::task::consume_budget().await;
            }
            crate::http::Response::new(crate::http::body::Body::empty())
        }
    });
    let (mut client, io) = tokio::io::duplex(64 * 1024);
    client
        .write_all(
            "GET / HTTP/1.1\r\nhost: example\r\n\r\n"
                .repeat(PIPELINED)
                .as_bytes(),
        )
        .await
        .expect("the pipeline is written");
    let connection = accepted(io, exhausting, super::Http1Config::default(), lifecycle);
    let mut responses = Vec::new();
    client
        .read_to_end(&mut responses)
        .await
        .expect("the responses are read");
    drop(client);
    connection.await.expect("the connection task joins");

    let served = served.load(Ordering::Relaxed);
    assert!(served <= STOPPING + 1, "{served} requests were served");
}

/// A connection whose server is gone, its sender dropped without a word, ends
/// as one whose stop was forced.
#[cfg(feature = "http1")]
#[tokio::test(start_paused = true)]
async fn a_connection_whose_server_is_gone_ends() {
    let (stop, lifecycle) = tokio::sync::watch::channel(super::Lifecycle::Running);
    let (_client, io) = tokio::io::duplex(64 * 1024);
    let connection = accepted(io, test_service(), super::Http1Config::default(), lifecycle);
    tokio::task::yield_now().await;
    assert!(!connection.is_finished(), "the server is still running");

    let started = tokio::time::Instant::now();
    drop(stop);
    // Counted in turns: a connection woken by a stop it does not read is
    // never idle, so the paused clock would bound no wait for it.
    for _ in 0..1_000 {
        tokio::task::yield_now().await;
    }
    assert!(connection.is_finished(), "the stop was not acted on");
    connection.await.expect("the connection task joins");
    assert!(started.elapsed().is_zero(), "{:?}", started.elapsed());
}

/// A kept-alive connection is held to the header-read timeout from the end of
/// the exchange before: idle, or stalled inside its second head, whose octets
/// buy it no more time.
#[cfg(feature = "http1")]
#[tokio::test(start_paused = true)]
async fn a_kept_alive_connection_without_a_second_head_is_closed_at_the_header_read_timeout() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(7);
    /// The wait before the first request, which sets the first-head deadline
    /// apart from this one, and the wait before the stalled head.
    const PAUSE: std::time::Duration = std::time::Duration::from_secs(3);

    for second in ["", "GET / HTTP/1.1\r\nhost: exa"] {
        let (_stop, lifecycle) = tokio::sync::watch::channel(super::Lifecycle::Running);
        let (mut client, io) = tokio::io::duplex(64 * 1024);
        let http1 = super::Http1Config::default().header_read_timeout(Some(TIMEOUT));
        let connection = accepted(io, test_service(), http1, lifecycle);
        tokio::time::sleep(PAUSE).await;
        client
            .write_all(b"GET / HTTP/1.1\r\nhost: example\r\n\r\n")
            .await
            .expect("the first request is written");
        let mut answer = Vec::new();
        while !answer.ends_with(b"\r\n\r\nok") {
            answer.push(client.read_u8().await.expect("the response is read"));
        }

        let idle = tokio::time::Instant::now();
        tokio::time::sleep(PAUSE).await;
        client
            .write_all(second.as_bytes())
            .await
            .expect("the second head is begun");
        let mut rest = Vec::new();
        // On the paused clock, so a connection held for good fails at once.
        tokio::time::timeout(TIMEOUT * 100, client.read_to_end(&mut rest))
            .await
            .unwrap_or_else(|_| panic!("{second:?}: still held after {:?}", idle.elapsed()))
            .expect("the close is read");
        let held = idle.elapsed();
        assert!(
            (TIMEOUT..TIMEOUT + TIMEOUT / 100).contains(&held),
            "{second:?}: closed after {held:?}"
        );
        connection.await.expect("the connection task joins");
    }
}

/// A connection whose stop has already begun serves nothing, though a whole
/// request is buffered for it: the stop is read before the request is.
#[cfg(feature = "http1")]
#[tokio::test(start_paused = true)]
async fn a_request_buffered_under_a_begun_stop_is_not_served() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    for stop in [super::Lifecycle::Draining, super::Lifecycle::Forced] {
        let (_stop, lifecycle) = tokio::sync::watch::channel(stop);
        let served = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = std::sync::Arc::clone(&served);
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        let counting = crate::router::service::Service::new(document, move |_| {
            counted.fetch_add(1, Ordering::Relaxed);
            async { crate::http::Response::new(crate::http::body::Body::empty()) }
        });
        let (mut client, io) = tokio::io::duplex(64 * 1024);
        client
            .write_all(b"GET / HTTP/1.1\r\nhost: example\r\n\r\n")
            .await
            .expect("the request is written");
        let connection = accepted(io, counting, super::Http1Config::default(), lifecycle);
        let mut answer = String::new();
        client
            .read_to_string(&mut answer)
            .await
            .expect("the close is read");
        connection.await.expect("the connection task joins");

        let served = served.load(Ordering::Relaxed);
        assert_eq!(served, 0, "{stop:?}: {answer}");
        assert_eq!(answer, "", "{stop:?}");
    }
}

/// A refusal that leaves request body unread still reaches its client: the
/// connection is half-closed and the body discarded for a bounded while,
/// rather than closed on octets whose reset erases the response (RFC 9112
/// §9.6).
#[cfg(feature = "http1")]
mod lingering {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::documentation_peer;
    use crate::{
        http::{self, body::Body},
        router::service::Service,
        server::{
            Server,
            connection::linger::{DISCARDED, LINGER},
        },
    };

    /// Past what the sockets of either end buffer by default, so a client
    /// that does not read cannot write it all to a server that stopped
    /// reading.
    const BODY: usize = 5 << 20;

    /// The head of a request whose body is `length` octets long.
    fn head(length: usize) -> String {
        format!("POST / HTTP/1.1\r\nhost: example\r\ncontent-length: {length}\r\n\r\n")
    }

    /// Answers every request with `status`, its body unread.
    fn answering(status: http::StatusCode) -> Service<()> {
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        Service::new(document, move |_| async move {
            let mut response = http::Response::new(Body::empty());
            *response.status_mut() = status;
            response
        })
    }

    /// Refuses every request, its body unread.
    fn refusing() -> Service<()> {
        answering(http::StatusCode::PAYLOAD_TOO_LARGE)
    }

    /// A finite body is written whole to a connection that answered it early,
    /// and the answer is then read to its end.
    #[tokio::test]
    async fn a_refused_body_is_written_whole_and_its_refusal_read() {
        let (mut client, io) = tokio::io::duplex(64 * 1024);
        let connection = tokio::spawn(
            Server::new(refusing())
                .serve_io(io, documentation_peer())
                .expect("the default configuration is accepted"),
        );

        client
            .write_all(head(BODY).as_bytes())
            .await
            .expect("the head is written");
        client
            .write_all(&vec![b' '; BODY])
            .await
            .expect("the body is written whole");
        let mut response = String::new();
        client
            .read_to_string(&mut response)
            .await
            .expect("the response is read");

        assert!(response.starts_with("HTTP/1.1 413 "), "{response}");
        drop(client);
        connection
            .await
            .expect("the connection task joins")
            .expect("the connection ends cleanly");
    }

    /// The same over a real socket, from a client that reads only once it has
    /// written: no write fails, and the socket holds no error after.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refused_body_over_a_socket_meets_no_reset() {
        use std::io::{Read as _, Write as _};

        let running = Server::new(refusing())
            .bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .prepare()
            .await
            .expect("loopback listener binds")
            .spawn();
        let address = running.local_addrs()[0];

        let client = tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(address).expect("the server accepts");
            stream
                .write_all(head(BODY).as_bytes())
                .expect("the head is written");
            stream
                .write_all(&vec![b' '; BODY])
                .expect("the body is written whole");
            let mut response = String::new();
            stream
                .read_to_string(&mut response)
                .expect("the response is read");
            (response, stream.take_error().expect("the error is read"))
        });
        let (response, error) = client.await.expect("the blocking client joins");

        assert!(response.starts_with("HTTP/1.1 413 "), "{response}");
        assert!(error.is_none(), "{error:?}");
        running
            .shutdown()
            .await
            .expect("an idle server drains cleanly");
    }

    /// `service` serving one end of a duplex, and the client's end of it.
    fn serving(
        service: Service<()>,
    ) -> (
        tokio::io::DuplexStream,
        tokio::task::JoinHandle<std::io::Result<()>>,
    ) {
        let (client, io) = tokio::io::duplex(64 * 1024);
        let connection = Server::new(service)
            .serve_io(io, documentation_peer())
            .expect("the default configuration is accepted");
        (client, tokio::spawn(connection))
    }

    /// A client that neither sends the body nor closes is let go at the
    /// bound: its response ended at once, and the permit it holds at two
    /// seconds.
    #[tokio::test(start_paused = true)]
    async fn a_silent_client_is_lingered_for_until_the_bound() {
        let started = tokio::time::Instant::now();
        let (mut client, connection) = serving(refusing());
        client
            .write_all(head(BODY).as_bytes())
            .await
            .expect("the head is written");
        let mut response = String::new();
        client
            .read_to_string(&mut response)
            .await
            .expect("the response is read");
        assert!(response.starts_with("HTTP/1.1 413 "), "{response}");
        assert!(started.elapsed().is_zero(), "{:?}", started.elapsed());

        connection
            .await
            .expect("the connection task joins")
            .expect("the connection ends cleanly");
        let held = started.elapsed();
        assert!(
            (LINGER..LINGER + LINGER / 100).contains(&held),
            "held for {held:?}"
        );
    }

    /// A client that never stops writing has no more than the octet bound
    /// read, and is held off rather than reset until the time bound.
    #[tokio::test(start_paused = true)]
    async fn an_endless_body_is_read_to_the_bound_and_then_held_off() {
        let started = tokio::time::Instant::now();
        let (mut client, _connection) = serving(refusing());
        client
            .write_all(b"POST / HTTP/1.1\r\nhost: example\r\ntransfer-encoding: chunked\r\n\r\n")
            .await
            .expect("the head is written");
        let chunk = [&b"1000\r\n"[..], &[b' '; 0x1000], b"\r\n"].concat();
        // What the duplex still holds, and what hyper read before it refused.
        let slack = 64 * 1024 + 417_792;
        let mut written = 0;
        // Bounded: a paused clock stands still while each write is taken, so a
        // server that never held off would be written to for ever.
        while written <= DISCARDED + slack {
            let Ok(wrote @ 1..) = client.write(&chunk).await else {
                break;
            };
            written += wrote;
        }

        assert!(
            (LINGER..LINGER + LINGER / 100).contains(&started.elapsed()),
            "reset after {:?}",
            started.elapsed()
        );
        assert!(
            (DISCARDED..=DISCARDED + slack).contains(&written),
            "{written} octets were taken"
        );
    }

    /// What a client already sent is discarded in as few reads as a 16 KiB
    /// buffer takes it in, and no more of it than the bound.
    #[tokio::test(start_paused = true)]
    async fn a_body_already_sent_is_discarded_in_large_reads() {
        use std::{
            io::Result,
            pin::Pin,
            sync::{
                Arc,
                atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
            },
            task::{Context, Poll},
        };

        use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

        /// How much is there to discard, so that the test ends whatever the
        /// server does.
        const SENT: usize = 2 * DISCARDED;

        #[derive(Default)]
        struct Discarded {
            shut: AtomicBool,
            reads: AtomicUsize,
            octets: AtomicUsize,
        }

        /// A request whose body is always ready to be read, counted from the
        /// shutdown on.
        struct Sent {
            head: Vec<u8>,
            discarded: Arc<Discarded>,
        }

        impl AsyncRead for Sent {
            fn poll_read(
                mut self: Pin<&mut Self>,
                _: &mut Context<'_>,
                buf: &mut ReadBuf<'_>,
            ) -> Poll<Result<()>> {
                let of_head = self.head.len().min(buf.remaining());
                if of_head > 0 {
                    buf.put_slice(&self.head[..of_head]);
                    self.head.drain(..of_head);
                } else if self.discarded.octets.load(Relaxed) < SENT {
                    let room = buf.initialize_unfilled().len();
                    buf.advance(room);
                }
                if self.discarded.shut.load(Relaxed) {
                    self.discarded.reads.fetch_add(1, Relaxed);
                    let read = buf.filled().len();
                    self.discarded.octets.fetch_add(read, Relaxed);
                }
                Poll::Ready(Ok(()))
            }
        }

        impl AsyncWrite for Sent {
            fn poll_write(
                self: Pin<&mut Self>,
                _: &mut Context<'_>,
                buf: &[u8],
            ) -> Poll<Result<usize>> {
                Poll::Ready(Ok(buf.len()))
            }

            fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<()>> {
                Poll::Ready(Ok(()))
            }

            fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<()>> {
                self.discarded.shut.store(true, Relaxed);
                Poll::Ready(Ok(()))
            }
        }

        let discarded = Arc::new(Discarded::default());
        let io = Sent {
            head: head(1 << 30).into_bytes(),
            discarded: Arc::clone(&discarded),
        };
        Server::new(refusing())
            .serve_io(io, documentation_peer())
            .expect("the default configuration is accepted")
            .await
            .expect("the connection ends cleanly");

        assert_eq!(discarded.octets.load(Relaxed), DISCARDED);
        assert_eq!(discarded.reads.load(Relaxed), DISCARDED / (16 << 10));
    }

    /// A connection that read its request whole closes at once, whichever way
    /// the body was framed and though its client stays open.
    #[tokio::test(start_paused = true)]
    async fn a_connection_whose_body_was_read_does_not_linger() {
        for body in [
            "\r\n",
            "content-length: 2\r\n\r\nok",
            "transfer-encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n",
        ] {
            let document = kynos_openapi::Document::new(
                kynos_openapi::SpecVersion::V3_1,
                kynos_openapi::Info::new("Test", "1"),
            );
            let reading = Service::new(document, |request: http::Request| async move {
                use http_body_util::BodyExt as _;

                let body = request.into_body().collect().await;
                http::Response::new(Body::from_bytes(body.expect("the body is read").to_bytes()))
            });
            let started = tokio::time::Instant::now();
            let (mut client, connection) = serving(reading);
            client
                .write_all(
                    format!("POST / HTTP/1.1\r\nhost: example\r\nconnection: close\r\n{body}")
                        .as_bytes(),
                )
                .await
                .expect("the request is written");

            connection
                .await
                .expect("the connection task joins")
                .expect("the connection ends cleanly");
            assert!(started.elapsed().is_zero(), "{body:?} lingered");
            drop(client);
        }
    }

    /// The mark is the last request's: a later request with no body clears
    /// the one a body hyper drained itself left.
    #[tokio::test(start_paused = true)]
    async fn a_later_request_clears_the_mark_of_a_drained_body() {
        let started = tokio::time::Instant::now();
        let (mut client, connection) = serving(refusing());
        client
            .write_all(
                b"POST / HTTP/1.1\r\nhost: example\r\ncontent-length: 2\r\n\r\nok\
                  GET / HTTP/1.1\r\nhost: example\r\nconnection: close\r\n\r\n",
            )
            .await
            .expect("both requests are written");
        let mut responses = String::new();
        client
            .read_to_string(&mut responses)
            .await
            .expect("the responses are read");
        assert_eq!(responses.matches("HTTP/1.1 413 ").count(), 2, "{responses}");

        connection
            .await
            .expect("the connection task joins")
            .expect("the connection ends cleanly");
        assert!(started.elapsed().is_zero(), "{:?}", started.elapsed());
    }

    /// An upgraded stream's shutdown leaves what its peer sends to whoever
    /// took the stream, though the request that upgraded it left body unread,
    /// whether that body is dropped before the answer or after it.
    #[tokio::test(start_paused = true)]
    async fn an_upgraded_stream_is_not_discarded() {
        for kept in [false, true] {
            let document = kynos_openapi::Document::new(
                kynos_openapi::SpecVersion::V3_1,
                kynos_openapi::Info::new("Test", "1"),
            );
            let (ended, received) = tokio::sync::oneshot::channel();
            let ended = std::sync::Mutex::new(Some(ended));
            let upgrading = Service::new(document, move |mut request: http::Request| {
                let ended = ended.lock().expect("one request").take().expect("one");
                async move {
                    let upgrade = hyper::upgrade::on(&mut request);
                    let body = kept.then(|| request.into_body());
                    tokio::spawn(async move {
                        let upgraded = upgrade.await.expect("the connection upgrades");
                        drop(body);
                        let mut io = hyper_util::rt::TokioIo::new(upgraded);
                        io.shutdown().await.expect("the write side closes");
                        let mut late = Vec::new();
                        io.read_to_end(&mut late).await.expect("the rest is read");
                        let _ = ended.send(late);
                    });
                    let mut response = http::Response::new(Body::empty());
                    *response.status_mut() = http::StatusCode::SWITCHING_PROTOCOLS;
                    response.headers_mut().insert(
                        http::header::CONNECTION,
                        http::HeaderValue::from_static("upgrade"),
                    );
                    response
                        .headers_mut()
                        .insert(http::header::UPGRADE, http::HeaderValue::from_static("x"));
                    response
                }
            });
            let (mut client, _connection) = serving(upgrading);
            client
                .write_all(
                    b"POST / HTTP/1.1\r\nhost: example\r\nconnection: upgrade\r\nupgrade: x\r\n\
                      content-length: 2\r\n\r\n",
                )
                .await
                .expect("the head is written");
            if kept {
                // hyper hands over no stream while it still owes a body that
                // a handler holds, so a held one is buffered whole.
                client.write_all(b"ok").await.expect("the body is written");
            }
            let mut response = String::new();
            client
                .read_to_string(&mut response)
                .await
                .expect("the response is read to the shutdown");
            assert!(response.starts_with("HTTP/1.1 101 "), "{response}");
            client.write_all(b"late").await.expect("the stream is open");
            drop(client);

            let late = received.await.expect("the upgraded stream is read");
            assert_eq!(late, b"late", "the body was kept: {kept}");
        }
    }

    /// A forced stop does not wait for a lingering connection, whether or not
    /// a drain came first, and a drain that its client ends in time does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stop_ends_a_lingering_connection_as_it_ends_any_other() {
        use crate::server::lifecycle::Stopped;

        for (timeout, stopped) in [
            (std::time::Duration::ZERO, Stopped::TimedOut),
            (std::time::Duration::from_millis(20), Stopped::TimedOut),
            (std::time::Duration::from_secs(60), Stopped::Drained),
        ] {
            let running = Server::new(refusing())
                .bind((std::net::Ipv4Addr::LOCALHOST, 0))
                .shutdown_timeout(timeout)
                .prepare()
                .await
                .expect("loopback listener binds")
                .spawn();
            let mut client = tokio::net::TcpStream::connect(running.local_addrs()[0])
                .await
                .expect("the server accepts");
            client
                .write_all(head(BODY).as_bytes())
                .await
                .expect("the head is written");
            // To the half-close: from here the connection only lingers.
            let mut response = String::new();
            client
                .read_to_string(&mut response)
                .await
                .expect("the response is read");

            let stopping = std::time::Instant::now();
            let stop = running.shutdown();
            if stopped == Stopped::Drained {
                drop(client);
            }
            let outcome = stop.await;
            assert_eq!(outcome.expect("the stop was asked for"), stopped);
            assert!(stopping.elapsed() < LINGER, "{:?}", stopping.elapsed());
        }
    }

    /// Over TLS the discarding is of records rather than segments, and the
    /// refusal is read behind a body written whole.
    #[cfg(feature = "tls")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refused_body_over_tls_is_written_whole_and_its_refusal_read() {
        use tokio_rustls::rustls::pki_types::ServerName;

        // Both drivers: pinned by ALPN, and sniffed without it.
        for protocols in [&[&b"http/1.1"[..]][..], &[]] {
            let (address, authority, shutdown, server) = super::tls_server(refusing()).await;
            let stream = tokio::net::TcpStream::connect(address)
                .await
                .expect("the server accepts");
            let mut client = super::alpn_connector(authority.as_bytes(), protocols)
                .connect(
                    ServerName::try_from("localhost").expect("valid DNS name"),
                    stream,
                )
                .await
                .expect("the handshake succeeds");
            client
                .write_all(head(BODY).as_bytes())
                .await
                .expect("the head is written");
            client
                .write_all(&vec![b' '; BODY])
                .await
                .expect("the body is written whole");
            client.flush().await.expect("the body is flushed");
            let mut response = String::new();
            client
                .read_to_string(&mut response)
                .await
                .expect("the response is read to its close_notify");
            assert!(response.starts_with("HTTP/1.1 413 "), "{response}");

            drop(client);
            let _ = shutdown.send(());
            server
                .await
                .expect("the server task joins")
                .expect("the server exits cleanly");
        }
    }

    type Served = std::pin::Pin<Box<dyn Future<Output = std::io::Result<()>> + Send>>;

    /// A connection polled by hand, and at once whenever it is woken, on
    /// whichever thread and inside whatever call woke it.
    struct Eager {
        connection: std::sync::Mutex<Option<Served>>,
        ended: std::sync::atomic::AtomicBool,
    }

    impl Eager {
        fn poll(self: &std::sync::Arc<Self>) {
            // Held where the wake came from inside its own poll.
            let Ok(mut connection) = self.connection.try_lock() else {
                return;
            };
            let waker = std::task::Waker::from(std::sync::Arc::clone(self));
            let mut context = std::task::Context::from_waker(&waker);
            let ended = (connection.as_mut())
                .is_some_and(|connection| connection.as_mut().poll(&mut context).is_ready());
            if ended {
                *connection = None;
                self.ended.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }

        fn ended(&self) -> bool {
            self.ended.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    impl std::task::Wake for Eager {
        fn wake(self: std::sync::Arc<Self>) {
            self.poll();
        }
    }

    /// A body dropped off the connection's task has marked it by the time that
    /// task is woken, so a connection polled inside that wake, the soonest
    /// another thread could poll it, still lingers.
    #[tokio::test(start_paused = true)]
    async fn a_dropped_body_marks_its_connection_before_waking_it() {
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        let (keep, mut kept) = tokio::sync::mpsc::unbounded_channel();
        let keeping: Service<()> = Service::new(document, move |request: http::Request| {
            let _ = keep.send(request.into_body());
            async {
                let mut response = http::Response::new(Body::empty());
                *response.status_mut() = http::StatusCode::PAYLOAD_TOO_LARGE;
                response
            }
        });
        let (mut client, io) = tokio::io::duplex(64 * 1024);
        let connection = Server::new(keeping)
            .serve_io(io, documentation_peer())
            .expect("the default configuration is accepted");
        let connection = std::sync::Arc::new(Eager {
            connection: std::sync::Mutex::new(Some(Box::pin(connection))),
            ended: std::sync::atomic::AtomicBool::new(false),
        });
        client
            .write_all(head(BODY).as_bytes())
            .await
            .expect("the head is written");
        connection.poll();
        let body = kept.try_recv().expect("the request was handled");
        let mut status = [0; 13];
        client
            .read_exact(&mut status)
            .await
            .expect("the response is written");
        assert_eq!(&status, b"HTTP/1.1 413 ");
        assert!(!connection.ended(), "the body is still held");

        drop(body);
        let mut rest = Vec::new();
        client
            .read_to_end(&mut rest)
            .await
            .expect("the wake polled the connection to its half-close");
        assert!(!connection.ended(), "closed before the mark was set");

        drop(client);
        assert!(connection.ended(), "the client's close ends the linger");
    }

    /// Reads one response that has no body, to the end of its head.
    async fn response(client: &mut tokio::io::DuplexStream) -> String {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(client.read_u8().await.expect("the response is read"));
        }
        String::from_utf8(head).expect("a head is ASCII")
    }

    /// A body hyper drained leaves no mark on the connection it kept: the
    /// drain of an idle one ends it at once, though its client stays open and
    /// whether or not it has a header timeout.
    #[tokio::test(start_paused = true)]
    async fn an_idle_connection_whose_body_was_drained_does_not_linger() {
        use crate::server::{Lifecycle, protocol::http1::Http1Config};

        for timeout in [Some(std::time::Duration::from_secs(30)), None] {
            for body in [
                "content-length: 2\r\n\r\nok",
                "transfer-encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n",
            ] {
                let (stop, lifecycle) = tokio::sync::watch::channel(Lifecycle::Running);
                let (mut client, io) = tokio::io::duplex(64 * 1024);
                let http1 = Http1Config {
                    header_read_timeout: timeout,
                    ..Http1Config::default()
                };
                let connection = super::accepted(io, refusing(), http1, lifecycle);
                client
                    .write_all(format!("POST / HTTP/1.1\r\nhost: example\r\n{body}").as_bytes())
                    .await
                    .expect("the request is written");
                response(&mut client).await;
                // Idle, and kept: short of the one timeout and past no other.
                tokio::time::sleep(LINGER).await;
                assert!(!connection.is_finished(), "{timeout:?}: closed while idle");

                let stopping = tokio::time::Instant::now();
                stop.send_replace(Lifecycle::Draining);
                connection.await.expect("the connection task joins");
                let held = stopping.elapsed();
                assert!(held.is_zero(), "{timeout:?} {body:?}: held for {held:?}");
                drop(client);
            }
        }
    }

    /// A body held past its own exchange marks nothing: the connection has
    /// moved on to a request that left none unread.
    #[tokio::test(start_paused = true)]
    async fn a_body_dropped_in_a_later_exchange_does_not_mark_it() {
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        let held = std::sync::Mutex::new(None);
        let holding = Service::new(document, move |request: http::Request| {
            let body = request.into_body();
            let earlier = if http_body::Body::is_end_stream(&body) {
                held.lock().expect("one request at a time").take()
            } else {
                held.lock().expect("one request at a time").replace(body)
            };
            drop(earlier);
            async { http::Response::new(Body::empty()) }
        });
        let started = tokio::time::Instant::now();
        let (mut client, connection) = serving(holding);
        client
            .write_all(
                b"POST / HTTP/1.1\r\nhost: example\r\ncontent-length: 2\r\n\r\nok\
                  GET / HTTP/1.1\r\nhost: example\r\nconnection: close\r\n\r\n",
            )
            .await
            .expect("both requests are written");
        connection
            .await
            .expect("the connection task joins")
            .expect("the connection ends cleanly");
        assert!(started.elapsed().is_zero(), "{:?}", started.elapsed());
        drop(client);
    }

    /// A body held from before the upgrade marks nothing, though the request
    /// that upgraded the connection had none: what its peer sends after the
    /// shutdown is the upgraded protocol's.
    #[tokio::test(start_paused = true)]
    async fn an_upgrade_without_a_body_is_not_discarded_for_an_earlier_one() {
        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        let (ended, received) = tokio::sync::oneshot::channel();
        let ended = std::sync::Mutex::new(Some(ended));
        let held = std::sync::Mutex::new(None);
        let upgrading = Service::new(document, move |mut request: http::Request| {
            let upgrade = hyper::upgrade::on(&mut request);
            let body = request.into_body();
            let mut response = http::Response::new(Body::empty());
            if http_body::Body::is_end_stream(&body) {
                let held = held.lock().expect("one request at a time").take();
                let ended = ended.lock().expect("one upgrade").take().expect("one");
                tokio::spawn(async move {
                    let upgraded = upgrade.await.expect("the connection upgrades");
                    drop::<Option<Body>>(held);
                    let mut io = hyper_util::rt::TokioIo::new(upgraded);
                    io.shutdown().await.expect("the write side closes");
                    let mut late = Vec::new();
                    io.read_to_end(&mut late).await.expect("the rest is read");
                    let _ = ended.send(late);
                });
                *response.status_mut() = http::StatusCode::SWITCHING_PROTOCOLS;
                response.headers_mut().insert(
                    http::header::CONNECTION,
                    http::HeaderValue::from_static("upgrade"),
                );
                response
                    .headers_mut()
                    .insert(http::header::UPGRADE, http::HeaderValue::from_static("x"));
            } else {
                held.lock().expect("one request at a time").replace(body);
            }
            async { response }
        });
        let (mut client, _connection) = serving(upgrading);
        client
            .write_all(
                b"POST / HTTP/1.1\r\nhost: example\r\ncontent-length: 2\r\n\r\nok\
                  GET / HTTP/1.1\r\nhost: example\r\nconnection: upgrade\r\nupgrade: x\r\n\r\n",
            )
            .await
            .expect("both requests are written");
        let mut responses = String::new();
        client
            .read_to_string(&mut responses)
            .await
            .expect("the responses are read to the shutdown");
        assert!(responses.contains("HTTP/1.1 101 "), "{responses}");
        client.write_all(b"late").await.expect("the stream is open");
        drop(client);

        let late = received.await.expect("the upgraded stream is read");
        assert_eq!(late, b"late");
    }

    /// A client that keeps sending, however little, is let go at the same
    /// bound as a silent one: no octet extends it.
    #[tokio::test(start_paused = true)]
    async fn a_trickling_client_does_not_extend_the_linger() {
        let step = LINGER / 40;
        let started = tokio::time::Instant::now();
        let (mut client, _connection) = serving(refusing());
        client
            .write_all(head(BODY).as_bytes())
            .await
            .expect("the head is written");
        while started.elapsed() < LINGER * 3 && client.write_all(b" ").await.is_ok() {
            tokio::time::sleep(step).await;
        }
        let held = started.elapsed();
        assert!(
            (LINGER..LINGER + step * 2).contains(&held),
            "held for {held:?}"
        );
    }

    /// Without an idle timeout the body reaches the chain erased rather than
    /// wrapped, and one left unread still lingers.
    #[tokio::test(start_paused = true)]
    async fn a_refusal_lingers_without_a_body_idle_timeout() {
        let started = tokio::time::Instant::now();
        let (mut client, io) = tokio::io::duplex(64 * 1024);
        let connection = Server::new(refusing().with_body_stall(false))
            .request_body_idle_timeout(None)
            .serve_io(io, documentation_peer())
            .expect("the configuration is accepted");
        let connection = tokio::spawn(connection);
        client
            .write_all(head(BODY).as_bytes())
            .await
            .expect("the head is written");
        client
            .write_all(&vec![b' '; BODY])
            .await
            .expect("the body is written whole");
        assert!(response(&mut client).await.starts_with("HTTP/1.1 413 "));
        connection
            .await
            .expect("the connection task joins")
            .expect("the connection ends cleanly");
        let held = started.elapsed();
        assert!(
            (LINGER..LINGER + LINGER / 100).contains(&held),
            "held for {held:?}"
        );
    }

    /// A CONNECT is not tracked: refused, its connection closes at once, and
    /// accepted, what its peer sends after the shutdown is the tunnel's.
    #[tokio::test(start_paused = true)]
    async fn a_connect_is_neither_lingered_for_nor_discarded() {
        const CONNECT: &[u8] = b"CONNECT example:80 HTTP/1.1\r\nhost: example:80\r\n\
                                 content-length: 5242880\r\n\r\n";

        let started = tokio::time::Instant::now();
        let (mut client, connection) = serving(refusing());
        client
            .write_all(CONNECT)
            .await
            .expect("the head is written");
        connection
            .await
            .expect("the connection task joins")
            .expect("the connection ends cleanly");
        assert!(started.elapsed().is_zero(), "{:?}", started.elapsed());
        drop(client);

        let document = kynos_openapi::Document::new(
            kynos_openapi::SpecVersion::V3_1,
            kynos_openapi::Info::new("Test", "1"),
        );
        let (ended, received) = tokio::sync::oneshot::channel();
        let ended = std::sync::Mutex::new(Some(ended));
        let tunnelling = Service::new(document, move |mut request: http::Request| {
            let ended = ended.lock().expect("one request").take().expect("one");
            let upgrade = hyper::upgrade::on(&mut request);
            tokio::spawn(async move {
                let upgraded = upgrade.await.expect("the connection tunnels");
                let mut io = hyper_util::rt::TokioIo::new(upgraded);
                io.shutdown().await.expect("the write side closes");
                let mut late = Vec::new();
                io.read_to_end(&mut late).await.expect("the rest is read");
                let _ = ended.send(late);
            });
            async { http::Response::new(Body::empty()) }
        });
        let (mut client, _connection) = serving(tunnelling);
        client
            .write_all(CONNECT)
            .await
            .expect("the head is written");
        let mut answered = String::new();
        client
            .read_to_string(&mut answered)
            .await
            .expect("the response is read to the shutdown");
        assert!(answered.starts_with("HTTP/1.1 200 "), "{answered}");
        client.write_all(b"late").await.expect("the tunnel is open");
        drop(client);
        let late = received.await.expect("the tunnel is read");
        assert_eq!(late, b"late");
    }

    /// An HTTP/2 connection closes as soon as its drain is done, though a
    /// stream's body was left unread and its client keeps the socket open.
    #[cfg(feature = "http2")]
    #[tokio::test(start_paused = true)]
    async fn an_http2_connection_does_not_linger() {
        use crate::server::{Lifecycle, protocol::http1::Http1Config};

        const HEADERS: u8 = 0x1;
        const SETTINGS: u8 = 0x4;
        const PING: u8 = 0x6;
        const ACK: u8 = 0x1;

        let (stop, lifecycle) = tokio::sync::watch::channel(Lifecycle::Running);
        let (mut client, io) = tokio::io::duplex(64 * 1024);
        let connection = super::accepted(io, refusing(), Http1Config::default(), lifecycle);
        let started = tokio::time::Instant::now();
        client
            .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\0\0\0\x04\0\0\0\0\0")
            .await
            .expect("the preface and an empty SETTINGS write");
        // `POST http /`, its headers ended and its stream left open.
        client
            .write_all(&[0, 0, 3, HEADERS, 0x4, 0, 0, 0, 1, 0x83, 0x86, 0x84])
            .await
            .expect("the request head is written");
        let mut answered = false;
        let mut header = [0_u8; 9];
        while client.read_exact(&mut header).await.is_ok() {
            let length = u32::from_be_bytes([0, header[0], header[1], header[2]]);
            let mut payload = vec![0; usize::try_from(length).expect("a frame fits")];
            client
                .read_exact(&mut payload)
                .await
                .expect("a frame payload reads");
            match (header[3], header[4] & ACK) {
                (HEADERS, _) => {
                    answered = true;
                    stop.send_replace(Lifecycle::Draining);
                }
                (SETTINGS, 0) => client
                    .write_all(&[0, 0, 0, SETTINGS, ACK, 0, 0, 0, 0])
                    .await
                    .expect("the SETTINGS is acknowledged"),
                (PING, 0) => {
                    let answer = [&[0, 0, 8, PING, ACK, 0, 0, 0, 0][..], &payload].concat();
                    client
                        .write_all(&answer)
                        .await
                        .expect("the PING is acknowledged");
                }
                _ => {}
            }
        }
        assert!(answered, "the request was answered");
        connection.await.expect("the connection task joins");
        assert!(started.elapsed().is_zero(), "{:?}", started.elapsed());
        drop(client);
    }
}
