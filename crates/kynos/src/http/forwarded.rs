//! Who sent a request that reached the service through a proxy.
//!
//! Forwarding fields are client-forgeable (RFC 7239 section 8.1), so nothing
//! here reads one unless [`TrustedProxies`] names the hops trusted and the
//! field they write. The default trusts nobody and resolves every request to
//! the socket peer.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::str::FromStr;

use crate::http::{HeaderMap, HeaderName};

/// The `Forwarded` field, per RFC 7239.
const FORWARDED: HeaderName = HeaderName::from_static("forwarded");

/// The de-facto field `Forwarded` replaced, still what most proxies send.
const X_FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");

/// The de-facto scheme field, likewise.
const X_FORWARDED_PROTO: HeaderName = HeaderName::from_static("x-forwarded-proto");

/// The field a trusted proxy writes, and so the only one read.
///
/// A proxy appends to one field and passes the other through from the client
/// (an AWS ALB or typical nginx appends to `X-Forwarded-For`), so reading the
/// wrong one lets the client choose its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProxyHeader {
    /// `Forwarded`, per RFC 7239, which carries each hop's address and scheme
    /// in one element.
    Forwarded,
    /// The de-facto `X-Forwarded-For` and `X-Forwarded-Proto` pair, which RFC
    /// 7239 section 7.1 describes and no specification defines.
    XForwarded,
}

impl ProxyHeader {
    /// The field the client address is read from, as RFC 7239 and the de-facto
    /// pair spell it.
    fn name(self) -> &'static str {
        match self {
            Self::Forwarded => "Forwarded",
            Self::XForwarded => "X-Forwarded-For",
        }
    }
}

/// Reads the field's name, `Forwarded` or `X-Forwarded-For`, in any case
/// (RFC 9110 section 5.1), and with no surrounding whitespace.
///
/// ```
/// use kynos::http::forwarded::ProxyHeader;
///
/// assert_eq!("x-forwarded-for".parse(), Ok(ProxyHeader::XForwarded));
/// assert_eq!(ProxyHeader::Forwarded.to_string().parse(), Ok(ProxyHeader::Forwarded));
///
/// let refused = "X-Forwarded-Proto".parse::<ProxyHeader>().unwrap_err();
/// assert_eq!(refused.text(), "X-Forwarded-Proto");
/// ```
impl FromStr for ProxyHeader {
    type Err = InvalidProxyHeader;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        [Self::Forwarded, Self::XForwarded]
            .into_iter()
            .find(|header| header.name().eq_ignore_ascii_case(text))
            .ok_or_else(|| InvalidProxyHeader {
                text: text.to_owned(),
            })
    }
}

/// The field's name, `Forwarded` or `X-Forwarded-For`, which
/// [`FromStr`] reads back.
impl fmt::Display for ProxyHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Text [`ProxyHeader`]'s [`FromStr`] refused: neither field's name.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{text:?} is not a forwarding field: write `Forwarded` or `X-Forwarded-For`")]
pub struct InvalidProxyHeader {
    /// The text as given.
    text: String,
}

impl InvalidProxyHeader {
    /// The text as given.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Which hops may be believed when they describe the client, and through which
/// field.
///
/// Empty by default, which means "believe nobody": the socket peer is the
/// client, and every forwarding field is ignored.
///
/// Every constructor that believes anyone names the [`ProxyHeader`] those hops
/// write, and only that field is read.
///
/// # Which constructor
///
/// [`hops`](Self::hops) is right when the number of proxies is fixed and their
/// addresses are not — a managed load balancer whose pool changes under you.
/// [`addresses`](Self::addresses) and [`networks`](Self::networks) are right
/// when you know where the proxies are, and
/// [`parse_networks`](Self::parse_networks) reads the networks from
/// configuration. They compose: a hop is only counted from an element whose
/// immediate sender was trusted. [`everyone`](Self::everyone) is right only
/// where nothing but your proxies can reach the service.
///
/// # IPv4-mapped addresses
///
/// An IPv4-mapped IPv6 address (`::ffff:10.0.0.1`, RFC 4291 section 2.5.5.2)
/// is the IPv4 host it embeds: a dual-stack `[::]` listener reports an IPv4
/// proxy's peer in that form, and a log may print it so. Every address is
/// therefore read as its IPv4 form wherever it comes from — the socket peer, a
/// forwarding field, a trusted address, a trusted network — so `10.0.0.0/8`
/// trusts that proxy on either listener, and [`Forwarded::client`] names an
/// IPv4 client in its IPv4 form.
///
/// ```
/// use kynos::http::forwarded::{ProxyHeader, TrustedProxies};
///
/// // One managed load balancer in front of the service, appending to
/// // `X-Forwarded-For`.
/// let trusted = TrustedProxies::hops(ProxyHeader::XForwarded, 1);
///
/// // Or a known private range writing `Forwarded`.
/// let trusted = TrustedProxies::networks(ProxyHeader::Forwarded, ["10.0.0.0/8".parse()?]);
/// # let _ = trusted;
/// # Ok::<(), kynos::http::forwarded::InvalidNetwork>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct TrustedProxies {
    /// The field the trusted hops write; `None` reads none.
    header: Option<ProxyHeader>,
    /// How many rightmost elements may be believed.
    hops: usize,
    /// Exact addresses that may be believed, whatever their position.
    addresses: Vec<IpAddr>,
    /// Networks that may be believed.
    networks: Vec<Network>,
}

impl TrustedProxies {
    /// Trusts nobody. The default.
    ///
    /// It names no [`ProxyHeader`], so nothing [`and_addresses`] or
    /// [`and_networks`] adds to it is ever read from: start from a constructor
    /// that names one.
    ///
    /// [`and_addresses`]: Self::and_addresses
    /// [`and_networks`]: Self::and_networks
    // The derived `Default` is this body, so the `Default::default()` mutant is
    // the same call and no test can tell them apart.
    #[cfg_attr(test, mutants::skip)]
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Trusts the `count` hops nearest the service, which write `header`.
    ///
    /// Counted from the right: the rightmost element was written by the hop
    /// closest to the service.
    #[must_use]
    pub fn hops(header: ProxyHeader, count: usize) -> Self {
        Self {
            header: Some(header),
            hops: count,
            ..Self::default()
        }
    }

    /// Trusts these exact addresses, which write `header`.
    #[must_use]
    pub fn addresses(header: ProxyHeader, addresses: impl IntoIterator<Item = IpAddr>) -> Self {
        Self {
            header: Some(header),
            addresses: addresses.into_iter().map(|a| a.to_canonical()).collect(),
            ..Self::default()
        }
    }

    /// Trusts every address in these networks, which write `header`.
    #[must_use]
    pub fn networks(header: ProxyHeader, networks: impl IntoIterator<Item = Network>) -> Self {
        Self {
            header: Some(header),
            networks: networks.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Trusts every address in the networks `entries` write as
    /// `address/prefix`, or as an address alone for one host, which write
    /// `header`.
    ///
    /// For a list read from configuration. Each entry is read as [`Network`]
    /// reads it, so `/0` is refused here too: say
    /// [`everyone`](Self::everyone) instead.
    ///
    /// ```
    /// use kynos::http::forwarded::{ProxyHeader, TrustedProxies};
    ///
    /// let configured = "10.0.0.0/8,192.0.2.7,2001:db8::/32";
    /// let header = "x-forwarded-for".parse()?;
    /// let trusted = TrustedProxies::parse_networks(header, configured.split(','))?;
    /// assert_eq!(
    ///     trusted.to_string(),
    ///     "X-Forwarded-For from 10.0.0.0/8, 192.0.2.7/32, 2001:db8::/32",
    /// );
    ///
    /// let refused = TrustedProxies::parse_networks(ProxyHeader::XForwarded, ["0.0.0.0/0"]);
    /// assert_eq!(refused.unwrap_err().entry(), "0.0.0.0/0");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// The first entry that is not a [`Network`], and why.
    pub fn parse_networks<I>(header: ProxyHeader, entries: I) -> Result<Self, InvalidNetworkEntry>
    where
        I: IntoIterator,
        I::Item: AsRef<str>,
    {
        let networks = entries
            .into_iter()
            .map(|entry| {
                let entry = entry.as_ref();
                entry.parse().map_err(|reason| InvalidNetworkEntry {
                    entry: entry.to_owned(),
                    reason,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::networks(header, networks))
    }

    /// Trusts every peer, IPv4 and IPv6, which writes `header`.
    ///
    /// Every element of the field is then believed, the leftmost one included,
    /// and the client writes that one: only right where nothing but trusted
    /// proxies can reach the service. [`Network`] refuses `/0` so that this is
    /// never said by accident.
    #[must_use]
    pub fn everyone(header: ProxyHeader) -> Self {
        let every = [Ipv4Addr::UNSPECIFIED.into(), Ipv6Addr::UNSPECIFIED.into()];
        Self {
            header: Some(header),
            networks: every.map(Network::every).into(),
            ..Self::default()
        }
    }

    /// Also trusts these exact addresses.
    ///
    /// Adds nothing to a policy that names no [`ProxyHeader`], such as
    /// [`none`](Self::none): that policy still trusts nobody.
    #[must_use]
    pub fn and_addresses(mut self, addresses: impl IntoIterator<Item = IpAddr>) -> Self {
        self.addresses
            .extend(addresses.into_iter().map(|a| a.to_canonical()));
        self
    }

    /// Also trusts every address in these networks.
    ///
    /// Adds nothing to a policy that names no [`ProxyHeader`], such as
    /// [`none`](Self::none): that policy still trusts nobody.
    #[must_use]
    pub fn and_networks(mut self, networks: impl IntoIterator<Item = Network>) -> Self {
        self.networks.extend(networks);
        self
    }

    /// The field the trusted hops write, or `None` where nobody is trusted.
    fn header(&self) -> Option<ProxyHeader> {
        self.header.filter(|_| !self.trusts_nobody())
    }

    /// Whether this configuration believes anything at all.
    #[must_use]
    pub fn trusts_nobody(&self) -> bool {
        self.header.is_none()
            || (self.hops == 0 && self.addresses.is_empty() && self.networks.is_empty())
    }

    /// Whether a socket peer at `address` is a hop this configuration
    /// believes: one it names, or any peer where it counts a hop. The field
    /// it names plays no part, so a policy that names none still trusts
    /// nobody.
    #[cfg(feature = "server")]
    pub(crate) fn trusts_peer(&self, address: IpAddr) -> bool {
        self.header().is_some() && (self.hops > 0 || self.names(address.to_canonical()))
    }

    /// Whether `address` is one of the hops this configuration names.
    fn names(&self, address: IpAddr) -> bool {
        self.addresses.contains(&address)
            || self
                .networks
                .iter()
                .any(|network| network.contains(address))
    }
}

/// What a startup log needs: whom the policy believes, and through which
/// field.
///
/// `nobody` where it believes nobody; otherwise the field, then the nearest
/// hops it counts, the exact addresses and the networks, in that order.
/// [`everyone`](TrustedProxies::everyone) prints as its two `/0` networks.
///
/// ```
/// use kynos::http::forwarded::{ProxyHeader, TrustedProxies};
///
/// let trusted = TrustedProxies::hops(ProxyHeader::Forwarded, 2)
///     .and_addresses(["192.0.2.1".parse()?])
///     .and_networks(["10.0.0.0/8".parse()?]);
/// assert_eq!(
///     trusted.to_string(),
///     "Forwarded from the 2 nearest hops, 192.0.2.1, 10.0.0.0/8",
/// );
/// assert_eq!(TrustedProxies::none().to_string(), "nobody");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
impl fmt::Display for TrustedProxies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(header) = self.header() else {
            return f.write_str("nobody");
        };
        write!(f, "{header} from ")?;

        match self.hops {
            0 => {}
            1 => f.write_str("the nearest hop")?,
            hops => write!(f, "the {hops} nearest hops")?,
        }

        let addresses = self
            .addresses
            .iter()
            .map(|address| address as &dyn fmt::Display);
        let networks = self
            .networks
            .iter()
            .map(|network| network as &dyn fmt::Display);
        let mut separator = if self.hops == 0 { "" } else { ", " };
        for named in addresses.chain(networks) {
            write!(f, "{separator}{named}")?;
            separator = ", ";
        }
        Ok(())
    }
}

/// Two policies are equal when they were configured alike: the same field,
/// the same count of nearest hops, and the same exact addresses and networks,
/// in any order and however often each was named. Every policy that believes
/// nobody equals every other, whatever field it names or was widened by, as
/// [`Display`](fmt::Display) prints each as `nobody`.
///
/// An address and the network holding only it are not compared as one, nor
/// are networks that together cover another: equality is of the policy as
/// written, not of every peer it would believe.
///
/// ```
/// use kynos::http::forwarded::{ProxyHeader, TrustedProxies};
///
/// let configured = TrustedProxies::parse_networks(ProxyHeader::Forwarded, ["10.0.0.0/8", "::1"])?;
/// let reordered = TrustedProxies::parse_networks(ProxyHeader::Forwarded, ["::1", "10.0.0.0/8"])?;
/// assert_eq!(configured, reordered);
/// assert_eq!(TrustedProxies::hops(ProxyHeader::Forwarded, 0), TrustedProxies::none());
/// # Ok::<(), kynos::http::forwarded::InvalidNetworkEntry>(())
/// ```
impl PartialEq for TrustedProxies {
    fn eq(&self, other: &Self) -> bool {
        /// Whether `a` and `b` hold the same items, repeats aside.
        fn same<T: PartialEq>(a: &[T], b: &[T]) -> bool {
            a.iter().all(|item| b.contains(item)) && b.iter().all(|item| a.contains(item))
        }

        match (self.header(), other.header()) {
            (None, None) => true,
            (Some(header), Some(other_header)) => {
                header == other_header
                    && self.hops == other.hops
                    && same(&self.addresses, &other.addresses)
                    && same(&self.networks, &other.networks)
            }
            _ => false,
        }
    }
}

impl Eq for TrustedProxies {}

/// A block of addresses sharing their leading `prefix` bits, written
/// `address/prefix` (RFC 4632 section 3.1, RFC 4291 section 2.3), or the
/// address alone for its one host, `/32` or `/128`.
///
/// Never `/0`, and never a prefix longer than its address: the first trusts
/// every peer there is, which [`TrustedProxies::everyone`] says outright, and
/// the second matches nothing. Written text sets no bit past its prefix:
/// `192.0.2.7/24` is how an interface is written, and could mean the host or
/// its block, so it is refused as [`InvalidNetwork::HostBits`], naming
/// `192.0.2.0/24`. [`new`](Self::new) clears those bits instead, since it is
/// asked for the block holding an address.
///
/// An IPv4-mapped address is its IPv4 form, on either side: `::ffff:10.0.0.1`
/// is in `10.0.0.0/8`, and `::ffff:10.0.0.0/104` *is* `10.0.0.0/8`, so
/// `::ffff:0.0.0.0/96` is refused as the `/0` it amounts to. Otherwise a
/// network matches addresses of its own family only, so an IPv6 network
/// shorter than `/96` that spans the mapped block matches no IPv4 address.
///
/// ```
/// use kynos::http::forwarded::{InvalidNetwork, Network};
///
/// let network: Network = "10.0.0.0/8".parse()?;
/// assert!(network.contains("10.200.0.1".parse()?));
///
/// let host: Network = "192.0.2.7".parse()?;
/// assert_eq!(host.to_string(), "192.0.2.7/32");
///
/// assert_eq!("0.0.0.0/0".parse::<Network>(), Err(InvalidNetwork::EveryAddress));
/// let refused = "10.1.2.3/8".parse::<Network>().unwrap_err();
/// assert_eq!(refused, InvalidNetwork::HostBits { network });
/// assert_eq!(Network::new("10.1.2.3".parse()?, 8)?, network);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Network {
    /// The first address of the block, its host bits cleared.
    address: IpAddr,
    /// How many leading bits every member shares; never `0` once public.
    prefix: u8,
}

impl Network {
    /// The block of addresses sharing `address`'s leading `prefix` bits.
    ///
    /// Any address in the block names it: the bits past `prefix` are cleared,
    /// so `10.1.2.3` with `8` is `10.0.0.0/8`.
    ///
    /// An IPv4-mapped `address` with a `prefix` of at least `96` is the IPv4
    /// block its last `prefix - 96` bits name.
    ///
    /// # Errors
    ///
    /// [`InvalidNetwork::EveryAddress`] for a `prefix` of `0`, or one of `96`
    /// on an IPv4-mapped address, and [`InvalidNetwork::PrefixTooLong`] for one
    /// past the address's 32 or 128 bits.
    pub fn new(address: IpAddr, prefix: u8) -> Result<Self, InvalidNetwork> {
        let bits = if address.is_ipv4() { 32 } else { 128 };
        if prefix > bits {
            return Err(InvalidNetwork::PrefixTooLong { bits });
        }
        // The mapped bits sit inside a prefix of 96 or more, so the IPv4 form
        // is exact.
        let (address, prefix) = match address {
            IpAddr::V6(v6) if prefix >= 96 => v6
                .to_ipv4_mapped()
                .map_or((address, prefix), |v4| (IpAddr::V4(v4), prefix - 96)),
            _ => (address, prefix),
        };
        if prefix == 0 {
            return Err(InvalidNetwork::EveryAddress);
        }
        Ok(Self::masked(address, prefix))
    }

    /// The block holding `address` alone: `/32` for IPv4 and `/128` for IPv6.
    ///
    /// An IPv4-mapped `address` is its IPv4 host, so this is that host's
    /// `/32`.
    ///
    /// ```
    /// use kynos::http::forwarded::Network;
    ///
    /// let host = Network::host("192.0.2.7".parse()?);
    /// assert_eq!(host.to_string(), "192.0.2.7/32");
    /// assert_eq!(Network::host("::ffff:192.0.2.7".parse()?), host);
    /// # Ok::<(), std::net::AddrParseError>(())
    /// ```
    #[must_use]
    pub fn host(address: IpAddr) -> Self {
        let address = address.to_canonical();
        let bits = if address.is_ipv4() { 32 } else { 128 };
        Self::masked(address, bits)
    }

    /// Every address of `address`'s family, which only
    /// [`TrustedProxies::everyone`] holds.
    fn every(address: IpAddr) -> Self {
        Self::masked(address, 0)
    }

    /// `address`/`prefix` with the bits past `prefix` cleared; `prefix` is at
    /// most `address`'s width.
    fn masked(address: IpAddr, prefix: u8) -> Self {
        let address = match address {
            IpAddr::V4(address) => {
                let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
                IpAddr::V4((address.to_bits() & mask).into())
            }
            IpAddr::V6(address) => {
                let mask = u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0);
                IpAddr::V6((address.to_bits() & mask).into())
            }
        };
        Self { address, prefix }
    }

    /// The first address of the block.
    #[must_use]
    pub fn address(&self) -> IpAddr {
        self.address
    }

    /// How many leading bits every address in the block shares.
    #[must_use]
    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    /// Whether `address`, read as its IPv4 form where it is IPv4-mapped, is in
    /// this block.
    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        let address = address.to_canonical();
        // A v6 prefix is no mask for a v4 address, nor the reverse.
        address.is_ipv4() == self.address.is_ipv4()
            && Self::masked(address, self.prefix).address == self.address
    }
}

impl FromStr for Network {
    type Err = InvalidNetwork;

    /// Reads `address/prefix`, with no surrounding whitespace, the prefix in
    /// decimal digits and no leading zero, or an address alone as its
    /// [`host`](Self::host) network.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (address, prefix) = text
            .split_once('/')
            .map_or((text, None), |(address, prefix)| (address, Some(prefix)));
        let address = address
            .parse::<IpAddr>()
            .map_err(|_| InvalidNetwork::Address)?;
        let Some(prefix) = prefix else {
            return Ok(Self::host(address));
        };

        let digits = prefix.bytes().all(|byte| byte.is_ascii_digit());
        if prefix.is_empty() || !digits || (prefix.len() > 1 && prefix.starts_with('0')) {
            return Err(InvalidNetwork::Prefix);
        }
        let prefix = prefix.parse::<u8>().unwrap_or(u8::MAX);

        let network = Self::new(address, prefix)?;
        // `new` folds only a mapped address, so the written one is compared in
        // the family it was folded to.
        let written = match (network.address, address) {
            (IpAddr::V4(_), IpAddr::V6(v6)) => v6.to_ipv4_mapped().map(IpAddr::V4),
            (_, address) => Some(address),
        };
        if written != Some(network.address) {
            return Err(InvalidNetwork::HostBits { network });
        }
        Ok(network)
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.address, self.prefix)
    }
}

/// Why a [`Network`] was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InvalidNetwork {
    /// The address, alone or before `/`, is not an IPv4 or IPv6 address.
    #[error("the address is not an IPv4 or IPv6 address")]
    Address,
    /// The text after `/` is not a decimal number without a leading zero.
    #[error("the text after `/` is not a decimal number without a leading zero")]
    Prefix,
    /// The prefix is longer than the address, so the block holds nothing.
    #[error("the prefix is longer than the address's {bits} bits")]
    PrefixTooLong {
        /// How many bits the address has: 32 or 128.
        bits: u8,
    },
    /// The prefix is `0`, so the block holds every address of its family.
    #[error(
        "a `/0` network holds every address of its family; `TrustedProxies::everyone` trusts \
         every peer explicitly"
    )]
    EveryAddress,
    /// The address has bits set past the prefix, as an interface's
    /// `address/prefix` does, so whether one host or its whole block is meant
    /// is unsaid.
    #[error(
        "the address has bits set past the prefix: write `{network}` for the network, or the \
         address alone for one host"
    )]
    HostBits {
        /// The block the address falls in.
        network: Network,
    },
}

/// An entry [`TrustedProxies::parse_networks`] refused, and why.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{entry:?} is not a network to trust: {reason}")]
pub struct InvalidNetworkEntry {
    /// The entry as given.
    entry: String,
    /// Why it is not a [`Network`].
    reason: InvalidNetwork,
}

impl InvalidNetworkEntry {
    /// The entry as given.
    #[must_use]
    pub fn entry(&self) -> &str {
        &self.entry
    }

    /// Why it is not a [`Network`].
    #[must_use]
    pub fn reason(&self) -> InvalidNetwork {
        self.reason
    }
}

/// What a request's forwarding fields say, once the trust policy has been
/// applied.
///
/// Built once per request; read by the rate limiter's [`ByClientAddress`] key,
/// or by a handler taking it as an argument.
///
/// [`ByClientAddress`]: crate::middleware::rate_limit::key::ByClientAddress
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forwarded {
    /// The client address, resolved as far as trust allows.
    client: Option<IpAddr>,
    /// The scheme the client used, where a trusted hop stated one.
    proto: Option<String>,
}

impl Forwarded {
    /// What the router resolved for `request`, borrowed.
    ///
    /// For code handed a `&Request` rather than an argument list: an
    /// [`Observer`](crate::middleware::Observer), a
    /// [`RateLimitKey`](crate::middleware::rate_limit::key::RateLimitKey), an
    /// interceptor. A handler takes `Forwarded` as an argument instead.
    ///
    /// `None` until the request has been routed — the router resolves it once,
    /// under [`Router::trusted_proxies`](crate::Router::trusted_proxies), before
    /// any interceptor runs. A fallback is resolved too where the router has
    /// interceptors to run around it, and is otherwise `None`.
    #[must_use]
    pub fn of(request: &crate::http::Request) -> Option<&Self> {
        Self::in_extensions(request.extensions())
    }

    /// What the router resolved for the request `parts` is the head of,
    /// borrowed.
    ///
    /// [`of`](Self::of) for code handed a request head rather than a whole
    /// request: a hand-written [`Carries`](crate::security::carrier::Carries),
    /// or anything else reading `&Parts`. `None` exactly where `of` is.
    #[must_use]
    pub fn of_parts(parts: &crate::http::Parts) -> Option<&Self> {
        Self::in_extensions(&parts.extensions)
    }

    /// The resolution the router recorded in `extensions`.
    fn in_extensions(extensions: &crate::http::Extensions) -> Option<&Self> {
        extensions
            .get::<crate::router::dispatch::Routed>()
            .map(|routed| &routed.forwarded)
    }

    /// Resolves what `headers` claim, as far as `trusted` permits.
    ///
    /// `peer` is the socket the request actually arrived on, and it is the
    /// answer whenever the fields cannot be believed. An element naming no
    /// address is still a hop: see [`client`](Self::client).
    #[must_use]
    pub fn resolve(
        headers: &HeaderMap,
        peer: Option<SocketAddr>,
        trusted: &TrustedProxies,
    ) -> Self {
        let peer_ip = peer.map(|peer| peer.ip().to_canonical());

        let Some(header) = trusted.header() else {
            return Self {
                client: peer_ip,
                proto: None,
            };
        };

        let (chain, peer_proto) = elements(headers, header);

        // `peer_proto` names no hop, so only the socket peer's trust backs it.
        let peer_is_trusted =
            trusted.hops > 0 || peer_ip.is_some_and(|address| trusted.names(address));

        // Walk right to left from the socket peer, stopping at the first
        // untrusted sender (RFC 7239 section 8.1).
        let mut client = peer_ip;
        let mut sender = peer_ip;
        let mut stop = None;

        // An element naming no address still spends a hop, or the client's own
        // element would slide into the trusted budget.
        for (believed, hop) in chain.iter().rev().enumerate() {
            let trusted_sender =
                sender.is_some_and(|sender| trusted.names(sender)) || (believed < trusted.hops);
            if !trusted_sender {
                break;
            }

            client = hop.address;
            sender = hop.address;
            stop = Some(hop);
        }

        // Only the stop element's `proto=` describes the client's connection;
        // nearer ones name inter-proxy hops, further ones are untrusted.
        let proto = stop
            .and_then(|hop| hop.proto)
            .or(peer_proto.filter(|_| peer_is_trusted));

        Self {
            client,
            proto: proto.map(str::to_ascii_lowercase),
        }
    }

    /// The client address, as far as the trust policy could resolve it.
    ///
    /// An IPv4 client is named in its IPv4 form, even where the socket or a
    /// field named it IPv4-mapped (`::ffff:203.0.113.7`), so one host is one
    /// address whichever listener it reached.
    ///
    /// `None` where no socket and no trusted hop named one — a directly
    /// driven `Service::call` — or where trust ends on an element naming no
    /// address: `for=unknown`, an obfuscated or unparseable `for=`, one that
    /// is not text, or no `for=` at all, as in a proxy sending only
    /// `Forwarded: proto=https`.
    #[must_use]
    pub fn client(&self) -> Option<IpAddr> {
        self.client
    }

    /// The scheme a trusted hop said the client used, lowercased.
    #[must_use]
    pub fn proto(&self) -> Option<&str> {
        self.proto.as_deref()
    }

    /// Whether the client's own connection was secure.
    ///
    /// `Some(false)` is a trusted hop saying it was not; `None` is nobody
    /// having said (a distinction RFC 6797 section 7.2 turns on).
    #[must_use]
    pub fn client_is_secure(&self) -> Option<bool> {
        self.proto.as_deref().map(|proto| proto == "https")
    }
}

/// One element of a forwarding field: the hop a proxy wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hop<'a> {
    /// The `for=` address, or `None` where the element names none (`unknown`,
    /// an `obfnode`, no `for=`).
    address: Option<IpAddr>,
    /// The `proto=` the same element states, as written.
    proto: Option<&'a str>,
}

/// Every non-empty element in `header`, left to right, and the scheme the
/// immediate sender stated outside any element (`X-Forwarded-Proto` only).
///
/// Never falls back to the other field: that one is the client's.
fn elements(headers: &HeaderMap, header: ProxyHeader) -> (Vec<Hop<'_>>, Option<&str>) {
    match header {
        ProxyHeader::Forwarded => (forwarded_elements(headers), None),
        ProxyHeader::XForwarded => x_forwarded_elements(headers),
    }
}

/// [`elements`] from `Forwarded`, whose scheme sits in the element it belongs
/// to.
///
/// A line is split on its raw bytes, since its delimiters are ASCII: a value
/// that is not text names nothing, but its element is still a hop.
fn forwarded_elements(headers: &HeaderMap) -> Vec<Hop<'_>> {
    let mut hops = Vec::new();
    for value in headers.get_all(FORWARDED) {
        let start = hops.len();
        for element in unquoted_rsplit(value.as_bytes(), b',') {
            let (mut address, mut proto) = (None, None);
            let pairs = unquoted_rsplit(element, b';').filter_map(|pair| {
                let at = pair.iter().position(|&b| b == b'=')?;
                let value = std::str::from_utf8(&pair[at + 1..]).ok();
                Some((
                    pair[..at].trim_ascii(),
                    value.map(|raw| super::unquoted_str(raw.trim())),
                ))
            });
            for (name, raw) in pairs {
                if name.eq_ignore_ascii_case(b"for") {
                    address = address.or(Some(raw.and_then(node_address)));
                } else if name.eq_ignore_ascii_case(b"proto") {
                    proto = proto.or(Some(raw));
                }
            }
            hops.push(Hop {
                address: address.flatten(),
                proto: proto.flatten(),
            });
        }
        hops[start..].reverse();
    }

    hops
}

/// [`elements`] from the `X-Forwarded-For` and `X-Forwarded-Proto` pair.
///
/// An `X-Forwarded-For` line is split on its raw bytes, so an entry that is not
/// text is a hop naming no address. The scheme is `X-Forwarded-Proto`'s
/// rightmost non-empty list element (RFC 9110 sections 5.3, 5.6.1); a non-text
/// rightmost line yields none rather than an earlier, further-out line's.
fn x_forwarded_elements(headers: &HeaderMap) -> (Vec<Hop<'_>>, Option<&str>) {
    let mut hops = Vec::new();
    for value in headers.get_all(X_FORWARDED_FOR) {
        let addresses = value
            .as_bytes()
            .split(|&b| b == b',')
            .map(<[u8]>::trim_ascii);
        hops.extend(
            addresses
                .filter(|address| !address.is_empty())
                .map(|address| Hop {
                    address: std::str::from_utf8(address).ok().and_then(node_address),
                    proto: None,
                }),
        );
    }

    let mut proto = None;
    for value in headers.get_all(X_FORWARDED_PROTO).iter().rev() {
        let Ok(value) = value.to_str() else { break };
        proto = value
            .rsplit(',')
            .map(str::trim)
            .find(|value| !value.is_empty());
        if proto.is_some() {
            break;
        }
    }

    (hops, proto)
}

/// `bytes`'s non-blank pieces between `delimiter`s outside any `quoted-string`
/// (an odd run of `\` escapes its `"`), last first, so a client's unclosed
/// quote cannot swallow a hop's. Allocation-free: it runs behind every proxy.
fn unquoted_rsplit(bytes: &[u8], delimiter: u8) -> impl Iterator<Item = &[u8]> {
    let mut end = Some(bytes.len());
    let pieces = std::iter::from_fn(move || {
        let (stop, mut quoted) = (end?, false);
        end = (0..stop).rev().find(|&at| {
            if bytes[at] == b'"' {
                let escapes = bytes[..at].iter().rev().take_while(|&&b| b == b'\\');
                quoted ^= !quoted || escapes.count() % 2 == 0;
            }
            !quoted && bytes[at] == delimiter
        });
        Some(&bytes[end.map_or(0, |at| at + 1)..stop])
    });
    pieces.filter(|piece| !piece.trim_ascii().is_empty())
}

/// The address a `node` identifier names, where it names one.
///
/// RFC 7239 section 6; `unknown` and an `obfnode` yield `None`. An
/// IPv4-mapped address yields its IPv4 form.
fn node_address(node: &str) -> Option<IpAddr> {
    let node = node.trim();

    if let Some(rest) = node.strip_prefix('[') {
        let (address, _) = rest.split_once(']')?;
        return address
            .parse()
            .ok()
            .map(|address: IpAddr| address.to_canonical());
    }

    // Bare IPv6 is ungrammatical but `X-Forwarded-For` proxies send it, so try
    // it before splitting off a port. Only an IPv6 address can be mapped, and
    // only these two paths read one.
    if let Ok(address) = node.parse::<IpAddr>() {
        return Some(address.to_canonical());
    }

    node.split_once(':')
        .map_or(node, |(address, _)| address)
        .parse()
        .ok()
}

#[cfg(test)]
#[path = "forwarded/tests.rs"]
mod tests;
