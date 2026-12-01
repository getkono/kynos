//! Serving one accepted connection.
//!
//! This is where the TLS handshake happens when it is configured, and where
//! hyper's protocol driver is handed the socket, or the stream
//! [`Server::serve_io`](crate::server::Server::serve_io) was given. The
//! runtime's read and write halves are named here and nowhere else outside the
//! accept loop, the PROXY protocol reader and that method's bound.

use std::{
    convert::Infallible,
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
};

use hyper::service::service_fn;
use hyper_util::{
    rt::{TokioExecutor, TokioIo},
    server::conn::auto,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::{Notify, watch},
    time::Instant,
};

use crate::{
    extract::connection::{Connection, TransportAddress},
    http::body::BoxError,
    router::service::Service,
    server::{
        TransportConfig,
        accept::Peer,
        address::Shown,
        lifecycle::{Draining, Lifecycle, wait_until_stopping},
        proxy_protocol, request_body,
    },
};

#[cfg(feature = "http2")]
use crate::server::protocol::http2::{Http2FlowControl, InFlight, Streams};

pub(in crate::server) async fn serve_connection<C, I>(
    stream: I,
    peer: Peer,
    local_addr: TransportAddress,
    service: Arc<Service<C>>,
    config: TransportConfig,
    lifecycle: watch::Receiver<Lifecycle>,
) where
    C: 'static,
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let deadline = first_head_deadline_from_now(&config);
    if !peer.proxied {
        return serve_accepted(
            stream, peer, local_addr, service, config, lifecycle, deadline,
        )
        .await;
    }

    // Before TLS and before the first request head, and under its deadline:
    // the header is the first thing the proxy sends.
    let mut stopping = lifecycle.clone();
    let received = tokio::select! {
        biased;
        _ = wait_until_stopping(&mut stopping) => return,
        () = unheard(deadline, None) => Err(std::io::ErrorKind::TimedOut.into()),
        received = proxy_protocol::receive(stream) => received,
    };
    match received {
        Ok((header, stream)) => {
            let peer = peer.relayed(header);
            serve_accepted(
                stream, peer, local_addr, service, config, lifecycle, deadline,
            )
            .await;
        }
        Err(error) => tracing::debug!(
            %error,
            local_addr = %Shown(&local_addr),
            peer_addr = %Shown(&peer.address),
            "PROXY protocol header refused"
        ),
    }
}

/// Serves a connection whose peer is settled, from the TLS handshake on.
async fn serve_accepted<C, I>(
    stream: I,
    peer: Peer,
    local_addr: TransportAddress,
    service: Arc<Service<C>>,
    config: TransportConfig,
    lifecycle: watch::Receiver<Lifecycle>,
    deadline: Option<Instant>,
) where
    C: 'static,
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    // Carried on the connection's shared record, so a request pays nothing
    // for it until a handler extracts it.
    let draining = Draining::of(lifecycle.clone());

    #[cfg(feature = "tls")]
    let mut lifecycle = lifecycle;

    #[cfg(feature = "tls")]
    if let Some(tls) = &config.tls {
        let handshake = tokio::select! {
            biased;
            _ = wait_until_stopping(&mut lifecycle) => return,
            handshake = tokio::time::timeout(tls.handshake_timeout, tls.acceptor.accept(stream)) => handshake,
        };
        match handshake {
            Ok(Ok(stream)) => {
                // Built once and reference-counted onto every request.
                let identity = crate::server::tls::identity(stream.get_ref().1);
                let connection = peer.connection(local_addr, Some(identity), draining);
                let record = connection.clone();
                let served = serve_http(stream, service, config, connection, lifecycle, deadline);
                if let Err(error) = served.await {
                    tracing::debug!(
                        %error,
                        local_addr = %Shown(record.local()),
                        peer_addr = %Shown(record.peer()),
                        "TLS connection failed"
                    );
                }
            }
            Ok(Err(error)) => tracing::debug!(
                %error,
                local_addr = %Shown(&local_addr),
                peer_addr = %Shown(&peer.address),
                "TLS handshake failed"
            ),
            Err(_) => tracing::debug!(
                local_addr = %Shown(&local_addr),
                peer_addr = %Shown(&peer.address),
                "TLS handshake timed out"
            ),
        }
        return;
    }

    let connection = peer.connection(local_addr, None, draining);
    // One reference count, so a failure can still be logged with its addresses.
    let record = connection.clone();
    let served = serve_http(stream, service, config, connection, lifecycle, deadline);
    if let Err(error) = served.await {
        tracing::debug!(
            %error,
            local_addr = %Shown(record.local()),
            peer_addr = %Shown(record.peer()),
            "HTTP connection failed"
        );
    }
}

/// Serves one plaintext connection no listener accepted, outside any server's
/// lifecycle, reporting its failure rather than logging it.
pub(in crate::server) async fn serve_io<C, I>(
    io: I,
    connection: Connection,
    service: Arc<Service<C>>,
    config: TransportConfig,
) -> std::io::Result<()>
where
    C: 'static,
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let deadline = first_head_deadline_from_now(&config);
    // Held until the connection ends: a dropped sender reads as `Forced`.
    let (_running, lifecycle) = watch::channel(Lifecycle::Running);
    serve_http(io, service, config, connection, lifecycle, deadline)
        .await
        .map_err(std::io::Error::other)
}

/// The client half of [`TestClient::through_server`](crate::test::TestClient::through_server)
/// and [`TestClient::connect`](crate::test::TestClient::connect), here because
/// hyper and the runtime are named nowhere else.
#[cfg(feature = "test-util")]
pub(crate) mod test_client {
    use std::{future::Future, net::SocketAddr, pin::Pin, sync::Arc};

    #[cfg(not(feature = "http1"))]
    use hyper_util::rt::TokioExecutor;
    use hyper_util::rt::TokioIo;
    use tokio::io::{AsyncRead, AsyncWrite};
    #[cfg(feature = "http1")]
    use {bytes::Bytes, tokio::time::Instant};

    #[cfg(feature = "http1")]
    use crate::test::TestClosed;
    use crate::{
        extract::connection::Connection,
        http::{Request, Response, body::Body},
        router::service::Service,
        server::{Running, Server},
    };

    /// Room for a head and a few frames each way, as a socket buffer has.
    const DUPLEX_CAPACITY: usize = 65_536;

    impl<C> Server<C> {
        /// The service every connection shares, for its description.
        pub(crate) fn served(&self) -> &Service<C> {
            &self.service
        }
    }

    impl<C> Running<C> {
        /// The service every connection shares, for a client to hold past
        /// the handle's borrow.
        pub(crate) fn shared_service(&self) -> Arc<Service<C>> {
            Arc::clone(&self.service)
        }

        /// Whether its TCP listeners speak TLS, which a plaintext client
        /// cannot.
        pub(crate) fn serves_tls(&self) -> bool {
            #[cfg(feature = "tls")]
            return self.tls;
            #[cfg(not(feature = "tls"))]
            false
        }
    }

    impl<C: 'static> Server<C> {
        /// Refuses what [`serve_io`](Server::serve_io) would.
        pub(crate) fn check_servable(&self) -> crate::Result<()> {
            self.servable()
        }

        /// Sends `request` over a duplex [`serve_io`](Server::serve_io) serves
        /// as `connection`, as [`send_on`] writes it. The response body is
        /// read off the same connection, which closes once that body ends.
        pub(crate) fn exchange(
            &self,
            request: Request,
            connection: Connection,
        ) -> Pin<Box<dyn Future<Output = std::io::Result<Response>> + Send>> {
            let (client, io) = tokio::io::duplex(DUPLEX_CAPACITY);
            let serving = self.serve_io(io, connection);
            Box::pin(async move {
                let driver = tokio::spawn(serving.map_err(std::io::Error::other)?);
                match send_on(client, request).await? {
                    Ok(response) => Ok(response),
                    // Why the server ended the connection, where it already has.
                    Err(error) if driver.is_finished() => {
                        Err(std::io::Error::other(match driver.await {
                            Ok(Err(ended)) => format!("{error}; the server ended it: {ended}"),
                            _ => error.to_string(),
                        }))
                    }
                    Err(error) => {
                        driver.abort();
                        Err(std::io::Error::other(error))
                    }
                }
            })
        }

        /// Writes `head` over a duplex [`serve_io`](Server::serve_io) serves
        /// as `connection`, as [`stall_on`] does.
        #[cfg(feature = "http1")]
        pub(crate) fn stall(&self, head: Bytes, connection: Connection) -> Stalled {
            let started = Instant::now();
            let (client, io) = tokio::io::duplex(DUPLEX_CAPACITY);
            let serving = self.serve_io(io, connection);
            Box::pin(async move {
                // Detached: once the client half reads the close, the server
                // half has ended.
                tokio::spawn(serving.map_err(std::io::Error::other)?);
                stall_on(client, &head, started).await
            })
        }
    }

    /// What a stalled head resolves to: how the server closed the
    /// connection.
    #[cfg(feature = "http1")]
    pub(crate) type Stalled = Pin<Box<dyn Future<Output = std::io::Result<TestClosed>> + Send>>;

    /// Writes `head` over a fresh TCP connection to `address`, as
    /// [`stall_on`] does.
    #[cfg(feature = "http1")]
    pub(crate) async fn stall_at(address: SocketAddr, head: Bytes) -> std::io::Result<TestClosed> {
        let started = Instant::now();
        let stream = tokio::net::TcpStream::connect(address).await?;
        // The head leaves in one segment rather than waiting on an
        // acknowledgement that a quiet server delays.
        stream.set_nodelay(true)?;
        stall_on(stream, &head, started).await
    }

    /// Writes `head` on `io` and nothing after it, then reads what the server
    /// writes until it closes the connection, timed from `started`.
    ///
    /// A reset or a refused write is a close too, and one marked as
    /// [`reset`](TestClosed::is_reset): a server that answers an oversized
    /// head and hangs up may do either before the client is done.
    #[cfg(feature = "http1")]
    pub(in crate::server) async fn stall_on<I>(
        mut io: I,
        head: &[u8],
        started: Instant,
    ) -> std::io::Result<TestClosed>
    where
        I: AsyncRead + AsyncWrite + Unpin,
    {
        use std::io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let closing = |error: &std::io::Error| {
            matches!(
                error.kind(),
                BrokenPipe | ConnectionAborted | ConnectionReset
            )
        };
        let mut reset = match io.write_all(head).await {
            Ok(()) => false,
            Err(error) if closing(&error) => true,
            Err(error) => return Err(error),
        };
        let mut received = Vec::new();
        match io.read_to_end(&mut received).await {
            Ok(_) => {}
            Err(error) if closing(&error) => reset = true,
            Err(error) => return Err(error),
        }
        Ok(TestClosed {
            after: started.elapsed(),
            received: Bytes::from(received),
            reset,
        })
    }

    /// Sends `request` over a fresh TCP connection to `address`, as
    /// [`send_on`] writes it. The response body is read off the same
    /// connection, which closes once that body ends.
    pub(crate) async fn exchange_at(
        address: SocketAddr,
        request: Request,
    ) -> std::io::Result<Response> {
        let stream = tokio::net::TcpStream::connect(address).await?;
        // As a client writing its head and then its body does, so neither
        // write waits on the other's acknowledgement.
        stream.set_nodelay(true)?;
        send_on(stream, request)
            .await?
            .map_err(std::io::Error::other)
    }

    /// Sends `request` on `io`: HTTP/1.1 where it is compiled, prior-knowledge
    /// HTTP/2 otherwise. A failed handshake is the outer error; the inner one
    /// is a connection that ended without a response.
    async fn send_on<I>(io: I, request: Request) -> std::io::Result<Result<Response, hyper::Error>>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let io = TokioIo::new(io);

        #[cfg(feature = "http1")]
        let sent = {
            let (mut sender, connection) = hyper::client::conn::http1::handshake(io)
                .await
                .map_err(std::io::Error::other)?;
            tokio::spawn(connection);
            sender.send_request(request).await
        };
        #[cfg(not(feature = "http1"))]
        let sent = {
            let mut request = request;
            *request.uri_mut() = http2_target(&request)?;
            let (mut sender, connection) =
                hyper::client::conn::http2::handshake(TokioExecutor::new(), io)
                    .await
                    .map_err(std::io::Error::other)?;
            tokio::spawn(connection);
            sender.send_request(request).await
        };

        Ok(sent.map(|response| response.map(Body::from_incoming)))
    }

    /// The absolute target a prior-knowledge HTTP/2 request is sent with,
    /// since HTTP/2 carries the scheme and authority as pseudo-headers: an
    /// absolute-form target as it is, otherwise `http` and the `Host` header,
    /// then `localhost`.
    #[cfg(any(test, not(feature = "http1")))]
    pub(in crate::server) fn http2_target(request: &Request) -> std::io::Result<crate::http::Uri> {
        let uri = request.uri();
        if uri.scheme().is_some() && uri.authority().is_some() {
            return Ok(uri.clone());
        }
        let authority = match request.headers().get(crate::http::header::HOST) {
            Some(host) => host.as_bytes(),
            None => b"localhost",
        };
        crate::http::Uri::builder()
            .scheme("http")
            .authority(authority)
            .path_and_query(uri.path_and_query().map_or("/", |target| target.as_str()))
            .build()
            .map_err(std::io::Error::other)
    }
}

/// When a connection accepted at `accepted` must have sent its first request
/// head: the earlier of HTTP/1's header-read deadline and HTTP/2's idle
/// deadline, since no stream is in flight before that head under either
/// protocol. `None` when every compiled timeout is disabled.
///
/// On tokio's clock, the one [`unheard`] sleeps on: a paused clock runs ahead
/// of the real one, so a deadline from the real clock would read as past.
pub(in crate::server) fn first_head_deadline(
    config: &TransportConfig,
    accepted: Instant,
) -> Option<Instant> {
    let deadlines: &[Option<Instant>] = &[
        #[cfg(feature = "http1")]
        (config.http1).first_head_deadline(accepted),
        #[cfg(feature = "http2")]
        (config.http2).first_head_deadline(accepted),
    ];
    deadlines.iter().flatten().copied().min()
}

/// [`first_head_deadline`] for a connection accepted now.
fn first_head_deadline_from_now(config: &TransportConfig) -> Option<Instant> {
    first_head_deadline(config, Instant::now())
}

/// What a connection's requests tell its first-head deadline and its close.
#[derive(Default)]
struct Progress {
    /// Whether the first request head has arrived.
    seen: AtomicBool,
    /// The wake-up [`unheard`] races its deadline against.
    arrived: Notify,
    #[cfg(feature = "http1")]
    exchange: linger::Exchange,
}

impl Progress {
    /// Records a request head. Loaded before stored, so a busy connection
    /// does not write a shared line on every request; only the first head
    /// notifies.
    fn record(&self) {
        if !self.seen.load(Ordering::Relaxed) {
            self.seen.store(true, Ordering::Relaxed);
            // A permit, so a head recorded before `arrived` is polled is
            // still seen.
            self.arrived.notify_one();
        }
    }

    /// Resolves once [`record`](Self::record) has run.
    async fn arrived(&self) {
        self.arrived.notified().await;
    }
}

/// Resolves once `deadline` passes unless `head` says a request head arrived
/// first, and never otherwise: past its first head, a connection is governed
/// by hyper's own timers. The deadline's timer is dropped as the head
/// arrives, so it is not left registered for a paused clock to advance to.
async fn unheard(deadline: Option<Instant>, head: Option<&Progress>) {
    if let Some(deadline) = deadline {
        let arrived = async {
            match head {
                Some(head) => head.arrived().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            () = arrived => {}
            () = tokio::time::sleep_until(deadline) => return,
        }
    }
    std::future::pending::<()>().await;
}

/// Tunes an HTTP/1 builder as `config` says: hyper-util's, which sniffs the
/// protocol, and hyper's own, which serves a connection ALPN pinned to it.
/// Their methods share names but no trait, so one list keeps them alike.
#[cfg(feature = "http1")]
macro_rules! tune_http1 {
    ($http1:expr, $config:expr, $progress:expr) => {{
        let http1 = $http1;
        let config = &$config.http1;
        // Always a timeout, so that every head is waited for on the timer;
        // without one configured, the timer's never fires.
        let timeout = config.header_read_timeout;
        http1
            .keep_alive(config.keep_alive)
            .header_read_timeout(timeout.unwrap_or_default())
            .max_buf_size(config.max_buffer_size)
            .timer(linger::Heads::new($progress, timeout.is_some()));
        http1.max_headers(config.max_headers);
    }};
}

/// hyper's HTTP/1 driver alone, tuned as `config` says.
#[cfg(feature = "http1")]
fn http1(
    config: &TransportConfig,
    progress: &Arc<Progress>,
) -> hyper::server::conn::http1::Builder {
    let mut http1 = hyper::server::conn::http1::Builder::new();
    tune_http1!(&mut http1, config, progress);
    http1
}

/// hyper-util's driver for either protocol, tuned as `config` says.
fn builder(config: &TransportConfig, progress: &Arc<Progress>) -> auto::Builder<TokioExecutor> {
    let mut builder = auto::Builder::new(TokioExecutor::new());
    #[cfg(feature = "http1")]
    tune_http1!(&mut builder.http1(), config, progress);
    #[cfg(not(feature = "http1"))]
    let _ = progress;
    #[cfg(feature = "http2")]
    {
        let mut http2 = builder.http2();
        http2
            .max_concurrent_streams(config.http2.max_concurrent_streams)
            .max_header_list_size(config.http2.max_header_list_size)
            .max_send_buf_size(config.http2.max_send_buffer_size)
            .max_pending_accept_reset_streams(config.http2.max_pending_accept_reset_streams)
            .max_local_error_reset_streams(config.http2.max_local_error_reset_streams)
            .timer(hyper_util::rt::TokioTimer::new());
        match config.http2.flow_control {
            Http2FlowControl::Fixed {
                initial_stream_window_size,
                initial_connection_window_size,
            } => {
                http2
                    .initial_stream_window_size(initial_stream_window_size)
                    .initial_connection_window_size(initial_connection_window_size);
            }
            Http2FlowControl::Adaptive => {
                http2.adaptive_window(true);
            }
        }
        if let Some(keep_alive) = config.http2.keep_alive {
            http2
                .keep_alive_interval(keep_alive.interval)
                .keep_alive_timeout(keep_alive.timeout);
        }
    }
    builder
}

async fn serve_http<C, I>(
    io: I,
    service: Arc<Service<C>>,
    config: TransportConfig,
    connection_info: Connection,
    mut lifecycle: watch::Receiver<Lifecycle>,
    deadline: Option<Instant>,
) -> Result<(), BoxError>
where
    C: 'static,
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    // Pin the protocol ALPN settled rather than sniffing it again from the
    // wire; a connection without ALPN (every plaintext one) is sniffed.
    let pinned = Protocol::negotiated(&connection_info);

    let progress = Arc::new(Progress::default());
    let handler_progress = Arc::clone(&progress);
    #[cfg(feature = "http2")]
    let streams = Arc::new(Streams::default());
    #[cfg(feature = "http2")]
    let handler_streams = Arc::clone(&streams);
    let handler = service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
        handler_progress.record();
        // Taken before the handler runs and released with the response body,
        // so a stream is in flight for as long as hyper serves it.
        #[cfg(feature = "http2")]
        let in_flight =
            (request.version() == hyper::Version::HTTP_2).then(|| handler_streams.open());
        let service = Arc::clone(&service);
        // A reference count, not a copy of what the handshake produced.
        let connection_info = connection_info.clone();
        // Outside the future, which would hold a second copy of each piece.
        let (mut parts, body) = request.into_parts();
        parts.extensions.insert(connection_info);
        #[cfg(feature = "http1")]
        let (body, upgrade) = linger::track(body, &parts, &handler_progress);
        #[cfg(feature = "http1")]
        let erase = linger::Tracked::erased;
        #[cfg(not(feature = "http1"))]
        let erase = crate::http::body::Body::from_incoming;
        let limit = config.request_body_idle_timeout;
        let (body, stall) = request_body::bounded(body, limit, parts.version, erase);
        let request = crate::http::Request::from_parts(parts, body);
        async move {
            let response = request_body::answer(service.call(request).await, stall);
            #[cfg(feature = "http1")]
            linger::settle(upgrade, response.status());
            #[cfg(feature = "http2")]
            let response = response.map(|body| Counted {
                body,
                _in_flight: in_flight,
            });
            Ok::<_, Infallible>(response)
        }
    });

    // Wait for the first byte before building a pinned codec: hyper's HTTP/2
    // server cannot shut down gracefully before the preface, so a silent
    // connection would hold a drain open for the whole shutdown timeout.
    let io = match pinned {
        Some(_) => {
            let Some(io) = first_byte(io, &mut lifecycle, deadline).await else {
                return Ok(());
            };
            io
        }
        None => FirstByte { first: None, io },
    };
    #[cfg(feature = "http1")]
    let io = linger::Lingering::new(io, Arc::clone(&progress));
    let io = TokioIo::new(io);

    // A connection with no request head is closed by dropping the codec, even
    // mid-drain: nothing is in flight, and hyper's HTTP/2 server cannot finish
    // a graceful shutdown before the preface arrives.
    let unheard = unheard(deadline, Some(&progress));
    #[cfg(feature = "http2")]
    let idle = || streams.idle(config.http2.idle_timeout);
    #[cfg(not(feature = "http2"))]
    let idle = std::future::pending::<()>;

    // hyper-util's upgradeable driver always sniffs the protocol, ignoring
    // `http1_only`, so a pin to HTTP/1 is hyper's own driver instead. HTTP/2
    // has no `Upgrade` (RFC 9113 §8.6), so a pin to it needs no upgrades.
    match pinned {
        #[cfg(feature = "http1")]
        Some(Protocol::Http1) => {
            let connection = http1(&config, &progress)
                .serve_connection(io, handler)
                .with_upgrades();
            drive(
                connection,
                hyper::server::conn::http1::UpgradeableConnection::graceful_shutdown,
                lifecycle,
                unheard,
                idle,
            )
            .await
        }
        #[cfg(feature = "http2")]
        Some(Protocol::Http2) => {
            let builder = builder(&config, &progress).http2_only();
            let connection = builder.serve_connection(io, handler);
            drive(
                connection,
                auto::Connection::graceful_shutdown,
                lifecycle,
                unheard,
                idle,
            )
            .await
        }
        None => {
            let builder = builder(&config, &progress);
            let connection = builder.serve_connection_with_upgrades(io, handler);
            drive(
                connection,
                auto::UpgradeableConnection::graceful_shutdown,
                lifecycle,
                unheard,
                idle,
            )
            .await
        }
    }
}

/// Drives `connection` to its end: `drain` asks it to stop gracefully once
/// `lifecycle` reaches `Draining` or it stays quiet for a whole idle period, and it
/// is dropped once `unheard` resolves or the stop is forced.
async fn drive<D, E, R>(
    connection: D,
    drain: impl Fn(Pin<&mut D>),
    mut lifecycle: watch::Receiver<Lifecycle>,
    unheard: impl Future<Output = ()>,
    idle: impl Fn() -> R,
) -> Result<(), BoxError>
where
    D: Future<Output = Result<(), E>>,
    E: Into<BoxError>,
    R: Future<Output = ()>,
{
    tokio::pin!(connection);
    tokio::pin!(unheard);
    let quiet = idle();
    tokio::pin!(quiet);
    let mut draining = false;
    let stop = lifecycle.clone();
    loop {
        tokio::select! {
            biased;
            // First on every poll, and read rather than waited on: a read
            // spends no cooperative budget, so none can hide the stop.
            state = std::future::poll_fn(|_| match begun_stop(&stop) {
                Some(state) if !draining => Poll::Ready(state),
                _ => Poll::Pending,
            }) => {
                if state == Lifecycle::Forced {
                    return Ok(());
                }
                drain(connection.as_mut());
                draining = true;
                // A drain gets a whole idle period of its own.
                quiet.set(idle());
            }
            result = &mut connection => return result.map_err(Into::into),
            // Only the wake-up, which the read above acts on. Registered once
            // the connection is waiting, so one that ends at once never is.
            _ = wait_until_stopping(&mut lifecycle), if !draining => {}
            () = &mut unheard => return Err(NO_REQUEST_HEAD.into()),
            // GOAWAY first, still serving streams opened before it was read; a
            // further idle period in the drain means the close never came.
            () = &mut quiet => {
                if draining {
                    return Err(IDLE.into());
                }
                drain(connection.as_mut());
                draining = true;
                quiet.set(idle());
            }
        }
    }
}

/// What [`wait_until_stopping`] would resolve to at once, if it would.
fn begun_stop(lifecycle: &watch::Receiver<Lifecycle>) -> Option<Lifecycle> {
    let state = *lifecycle.borrow();
    if state.is_stopping() {
        Some(state)
    } else if lifecycle.has_changed().is_err() {
        Some(Lifecycle::Forced)
    } else {
        None
    }
}

/// What the connection's log line reports when the deadline closed it.
const NO_REQUEST_HEAD: &str = "no request head before the first-head deadline";

/// What it reports when a drain held no stream for a whole idle timeout.
const IDLE: &str = "no stream in flight for the idle timeout while draining";

/// A response body holding its stream in flight until hyper drops it, which
/// is once the body ends or the stream is reset.
///
/// Holds nothing for an HTTP/1 request, whose connection hyper's own timers
/// bound instead.
#[cfg(feature = "http2")]
pub(in crate::server) struct Counted {
    pub(in crate::server) body: crate::http::body::Body,
    pub(in crate::server) _in_flight: Option<InFlight>,
}

#[cfg(feature = "http2")]
impl hyper::body::Body for Counted {
    type Data = bytes::Bytes;
    type Error = crate::http::body::BoxError;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        std::pin::Pin::new(&mut self.get_mut().body).poll_frame(context)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        self.body.size_hint()
    }
}

/// The protocol a handshake settled on, held across the wait for the first
/// byte so ALPN is read only once.
#[derive(Clone, Copy, Debug)]
enum Protocol {
    #[cfg(feature = "http1")]
    Http1,
    #[cfg(feature = "http2")]
    Http2,
}

impl Protocol {
    /// The protocol ALPN settled on `connection`, if it settled one.
    fn negotiated(connection: &Connection) -> Option<Self> {
        match connection.alpn_protocol() {
            #[cfg(feature = "http2")]
            Some(alpn) if alpn == crate::server::protocol::ALPN_HTTP2 => Some(Self::Http2),
            #[cfg(feature = "http1")]
            Some(alpn) if alpn == crate::server::protocol::ALPN_HTTP1_1 => Some(Self::Http1),
            _ => None,
        }
    }
}

/// The staged close of an HTTP/1 connection that ends with request body
/// unread (RFC 9112 §9.6).
///
/// A close over octets nobody read is answered with a reset, which erases the
/// response from the client's receive buffer where it was not yet read, as
/// Windows does. So such a connection is half-closed, and what still arrives
/// is discarded until the client closes too or a bound is reached.
#[cfg(feature = "http1")]
pub(in crate::server) mod linger {
    use std::{
        future::Future,
        io::{IoSlice, Result},
        pin::Pin,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        task::{Context, Poll, ready},
        time::{Duration, Instant},
    };

    use hyper::{
        body::{Body, Frame, Incoming, SizeHint},
        rt::Timer,
    };
    use hyper_util::rt::TokioTimer;
    use tokio::{
        io::{AsyncRead, AsyncWrite, ReadBuf},
        time::Sleep,
    };

    use super::Progress;
    use crate::http::{Method, StatusCode, Version, body::BoxError};

    /// How long a connection lingers, and so how much longer it holds its
    /// permit.
    pub(in crate::server) const LINGER: Duration = Duration::from_secs(2);

    /// How many octets a lingering connection discards. Past them it stops
    /// reading but does not close, so the client still has the rest of
    /// [`LINGER`] to read the response before a reset could erase it.
    pub(in crate::server) const DISCARDED: usize = 8 * 1024 * 1024;

    /// How many octets one read discards at most.
    const CHUNK: usize = 16 * 1024;

    /// Which exchange an HTTP/1 connection is in, and whether that one's body
    /// was dropped unread: the number doubled, and one more once it was.
    ///
    /// A body marks its own exchange or nothing. One that outlives it, held
    /// by a handler past its response or past an upgrade, names a number the
    /// connection no longer has.
    #[derive(Default)]
    pub(in crate::server) struct Exchange(AtomicUsize);

    impl Exchange {
        /// The exchange a request just read belongs to.
        pub(in crate::server) fn current(&self) -> usize {
            self.0.load(Ordering::Relaxed)
        }

        /// Leaves the exchange, and its mark, behind. Called only on the
        /// connection's task; a mark set between the load and the store is
        /// one the store means to discard.
        fn leave(&self) {
            let next = (self.0.load(Ordering::Relaxed) | 1).wrapping_add(1);
            self.0.store(next, Ordering::Relaxed);
        }

        /// Marks `exchange` unread, where the connection is still in it.
        pub(in crate::server) fn mark(&self, exchange: usize) {
            let _ = self.0.compare_exchange(
                exchange,
                exchange | 1,
                Ordering::Release,
                Ordering::Relaxed,
            );
        }

        pub(in crate::server) fn is_unread(&self) -> bool {
            self.0.load(Ordering::Acquire) & 1 == 1
        }
    }

    /// The timer hyper waits for each request head on, which is how the end
    /// of an exchange is seen: hyper asks for the next head only once it has
    /// read the last body to its end, itself where no handler did.
    pub(super) struct Heads {
        progress: Arc<Progress>,
        /// Whether a head that does not arrive in time ends the connection.
        timed: bool,
    }

    impl Heads {
        pub(super) fn new(progress: &Arc<Progress>, timed: bool) -> Self {
            Self {
                progress: Arc::clone(progress),
                timed,
            }
        }
    }

    impl Timer for Heads {
        fn sleep(&self, duration: Duration) -> Pin<Box<dyn hyper::rt::Sleep>> {
            TokioTimer::new().sleep(duration)
        }

        fn sleep_until(&self, deadline: Instant) -> Pin<Box<dyn hyper::rt::Sleep>> {
            self.progress.exchange.leave();
            if self.timed {
                TokioTimer::new().sleep_until(deadline)
            } else {
                Box::pin(Never)
            }
        }

        fn reset(&self, sleep: &mut Pin<Box<dyn hyper::rt::Sleep>>, deadline: Instant) {
            *sleep = self.sleep_until(deadline);
        }

        fn now(&self) -> Instant {
            TokioTimer::new().now()
        }
    }

    /// The wait for a head that has no timeout.
    struct Never;

    impl Future for Never {
        type Output = ();

        fn poll(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<()> {
            Poll::Pending
        }
    }

    impl hyper::rt::Sleep for Never {}

    /// Marks its exchange when dropped, unless the body ended first. Empty
    /// for a request without a body, and for HTTP/2, where a body left unread
    /// ends only its own stream.
    ///
    /// hyper may still read a small body to its end after this drops. The
    /// mark then lasts until hyper asks for the next head, so only a
    /// connection that closes on this very response lingers for it.
    struct Unread(Option<(Arc<Progress>, usize)>);

    /// `body`, tracked, and what leaves its exchange where the answer upgrades
    /// the connection. Empty for CONNECT, whose success makes every later
    /// octet the tunnel's and whose content has no meaning (RFC 9110 §9.3.6).
    pub(super) fn track(
        body: Incoming,
        head: &hyper::http::request::Parts,
        progress: &Arc<Progress>,
    ) -> (Tracked, Option<Upgrade>) {
        if body.is_end_stream() || head.version >= Version::HTTP_2 || head.method == Method::CONNECT
        {
            let unread = Unread(None);
            return (Tracked { unread, body }, None);
        }
        let unread = Unread(Some((Arc::clone(progress), progress.exchange.current())));
        (
            Tracked { unread, body },
            Some(Upgrade(Arc::clone(progress))),
        )
    }

    impl Drop for Unread {
        fn drop(&mut self) {
            if let Some((progress, exchange)) = &self.0 {
                progress.exchange.mark(*exchange);
            }
        }
    }

    /// The connection whose exchange [`settle`] leaves where the answer to a
    /// request with a body upgrades it. A request without one marks nothing,
    /// and neither do the bodies of the exchanges before it.
    pub(super) struct Upgrade(Arc<Progress>);

    /// Takes an answer's `status` before hyper has it, and so before hyper
    /// hands over the stream that status upgrades.
    pub(super) fn settle(upgrade: Option<Upgrade>, status: StatusCode) {
        if let Some(Upgrade(progress)) = upgrade {
            if status == StatusCode::SWITCHING_PROTOCOLS {
                progress.exchange.leave();
            }
        }
    }

    /// A request body that says whether it was read to its end.
    pub(super) struct Tracked {
        /// First, and so dropped first: dropping the body wakes hyper, which
        /// may close the connection on another thread before this one goes on.
        unread: Unread,
        body: Incoming,
    }

    impl Tracked {
        /// Erased, and unwrapped where there is nothing to track.
        pub(super) fn erased(self) -> crate::http::body::Body {
            match self.unread.0 {
                None => crate::http::body::Body::from_incoming(self.body),
                Some(_) => crate::http::body::Body::from_body(self),
            }
        }
    }

    impl Body for Tracked {
        type Data = bytes::Bytes;
        type Error = BoxError;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
        ) -> Poll<Option<std::result::Result<Frame<Self::Data>, BoxError>>> {
            let polled = ready!(Pin::new(&mut self.body).poll_frame(context));
            // A reader of a declared length stops at its last octet, without
            // the poll that reports the end.
            if polled.is_none() || self.body.is_end_stream() {
                self.unread.0 = None;
            }
            Poll::Ready(polled.map(|frame| frame.map_err(Into::into)))
        }

        fn is_end_stream(&self) -> bool {
            self.body.is_end_stream()
        }

        fn size_hint(&self) -> SizeHint {
            self.body.size_hint()
        }
    }

    /// A stream whose shutdown lingers where its connection leaves request
    /// body unread.
    pub(super) struct Lingering<I> {
        io: I,
        progress: Arc<Progress>,
        /// Present once the write side is shut down, so that is done once
        /// however often the shutdown is polled.
        linger: Option<Box<Linger>>,
    }

    impl<I> Lingering<I> {
        pub(super) fn new(io: I, progress: Arc<Progress>) -> Self {
            Self {
                io,
                progress,
                linger: None,
            }
        }
    }

    impl<I: AsyncRead + Unpin> AsyncRead for Lingering<I> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<Result<()>> {
            Pin::new(&mut self.io).poll_read(context, buf)
        }
    }

    impl<I: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Lingering<I> {
        fn poll_write(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<Result<usize>> {
            Pin::new(&mut self.io).poll_write(context, buf)
        }

        fn poll_write_vectored(
            mut self: Pin<&mut Self>,
            context: &mut Context<'_>,
            buffers: &[IoSlice<'_>],
        ) -> Poll<Result<usize>> {
            Pin::new(&mut self.io).poll_write_vectored(context, buffers)
        }

        fn is_write_vectored(&self) -> bool {
            self.io.is_write_vectored()
        }

        fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Result<()>> {
            Pin::new(&mut self.io).poll_flush(context)
        }

        fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Result<()>> {
            let this = self.get_mut();
            if this.linger.is_none() {
                ready!(Pin::new(&mut this.io).poll_shutdown(context))?;
                if !this.progress.exchange.is_unread() {
                    return Poll::Ready(Ok(()));
                }
            }
            let linger = this.linger.get_or_insert_with(|| Box::new(Linger::begin()));
            linger.poll(&mut this.io, context).map(Ok)
        }
    }

    /// A close waiting for its client's.
    struct Linger {
        deadline: Pin<Box<Sleep>>,
        /// How many more octets it reads.
        left: usize,
        discarded: Vec<u8>,
    }

    impl Linger {
        fn begin() -> Self {
            Self {
                deadline: Box::pin(tokio::time::sleep(LINGER)),
                left: DISCARDED,
                discarded: vec![0; CHUNK],
            }
        }

        /// Ready once the client closed, a read failed, or the deadline
        /// passed.
        fn poll<I>(&mut self, io: &mut I, context: &mut Context<'_>) -> Poll<()>
        where
            I: AsyncRead + Unpin,
        {
            if self.deadline.as_mut().poll(context).is_ready() {
                return Poll::Ready(());
            }
            while self.left > 0 {
                let room = self.left.min(CHUNK);
                let mut buf = ReadBuf::new(&mut self.discarded[..room]);
                match ready!(Pin::new(&mut *io).poll_read(context, &mut buf)) {
                    Ok(()) if !buf.filled().is_empty() => self.left -= buf.filled().len(),
                    _ => return Poll::Ready(()),
                }
            }
            Poll::Pending
        }
    }
}

/// Waits for the client to send one byte, or for the drain to begin or
/// `deadline` to pass first. The deregistration delay is no drain: a
/// connection accepted through it is served.
///
/// `None` when the drain began, the deadline passed, the peer closed, or the
/// read failed: a socket to drop rather than a codec to build.
async fn first_byte<I>(
    mut io: I,
    lifecycle: &mut watch::Receiver<Lifecycle>,
    deadline: Option<Instant>,
) -> Option<FirstByte<I>>
where
    I: AsyncRead + Unpin,
{
    let mut byte = [0_u8; 1];
    let mut buf = ReadBuf::new(&mut byte);
    // `poll_read`, since `AsyncReadExt` needs tokio's `io-util`, which the
    // server does not enable. Losing the race loses no byte: an unfilled poll
    // has read nothing.
    let read = tokio::select! {
        biased;
        _ = wait_until_stopping(lifecycle) => return None,
        // No byte has arrived, so no head can have.
        () = unheard(deadline, None) => return None,
        read = std::future::poll_fn(|context| {
            std::pin::Pin::new(&mut io).poll_read(context, &mut buf)
        }) => read,
    };

    match read {
        Ok(()) if buf.filled().len() == 1 => {
            let first = buf.filled()[0];
            Some(FirstByte {
                first: Some(first),
                io,
            })
        }
        // The peer closed, or the read failed.
        _ => None,
    }
}

/// A stream whose first byte has already been read, handed back before the rest.
///
/// An unpinned connection carries one with nothing held back, so both paths
/// build the codec on the same type.
struct FirstByte<I> {
    first: Option<u8>,
    io: I,
}

impl<I: AsyncRead + Unpin> AsyncRead for FirstByte<I> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        if let Some(first) = self.first.take() {
            if buf.remaining() == 0 {
                self.first = Some(first);
            } else {
                buf.put_slice(&[first]);
            }
            return std::task::Poll::Ready(Ok(()));
        }

        std::pin::Pin::new(&mut self.io).poll_read(context, buf)
    }
}

impl<I: AsyncWrite + Unpin> AsyncWrite for FirstByte<I> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.io).poll_write(context, buf)
    }

    fn poll_write_vectored(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        buffers: &[std::io::IoSlice<'_>],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.io).poll_write_vectored(context, buffers)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_shutdown(context)
    }
}
