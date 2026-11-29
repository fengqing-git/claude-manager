//! End-to-end tests: a fake guest talks to a `NetStack` over an in-memory link, and
//! the proxy and resolvers are local mocks. No test reaches the internet.

mod harness;

mod arp_icmp;
mod dns;
mod health;
mod lan;
mod lan_browser;
mod lifecycle;
mod links;
mod native;
mod no_proxy;
mod relay;
mod socks5;
mod tcp;
mod udp;
