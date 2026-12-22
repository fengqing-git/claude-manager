//! End-to-end tests: a fake guest talks to a `NetStack` over an in-memory link, and
//! the proxy and resolvers are local mocks. No test reaches the internet.

mod harness;

mod arp_icmp;
mod dns;
mod dns_upstream;
mod health;
mod lan;
mod lifecycle;
mod links;
mod lookup;
mod no_proxy;
mod relay;
mod socks5;
mod tcp;
mod udp;
