//! A fake guest: a second smoltcp stack for real TCP, plus raw frame access and a
//! log of every frame the gateway sent.

use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use bytes::BytesMut;
use cm_netstack::{Frame, FrameLink};
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{self, DeviceCapabilities, Medium};
use smoltcp::socket::tcp;
use smoltcp::wire::{EthernetAddress, HardwareAddress, IpCidr};
use tokio::time::{Instant, timeout};

pub struct Guest {
    link: FrameLink,
    iface: Interface,
    sockets: SocketSet<'static>,
    device: QueueDevice,
    /// Every frame received from the gateway, in order.
    pub received: Vec<Frame>,
    /// Every frame sent to the gateway, in order.
    pub sent: Vec<Frame>,
    next_port: u16,
    started: Instant,
}

impl Guest {
    pub fn new(link: FrameLink, mac: EthernetAddress, ip: Ipv4Addr, gw: Ipv4Addr) -> Self {
        let mut device = QueueDevice::default();
        let mut config = Config::new(HardwareAddress::Ethernet(mac));
        config.random_seed = 0x5EED;
        let mut iface = Interface::new(config, &mut device, smoltcp::time::Instant::ZERO);
        iface.update_ip_addrs(|addrs| {
            addrs
                .push(IpCidr::new(ip.into(), 24))
                .expect("room for the guest address");
        });
        iface
            .routes_mut()
            .add_default_ipv4_route(gw)
            .expect("room for the default route");
        Self {
            link,
            iface,
            sockets: SocketSet::new(Vec::new()),
            device,
            received: Vec::new(),
            sent: Vec::new(),
            next_port: 40000,
            started: Instant::now(),
        }
    }

    fn now(&self) -> smoltcp::time::Instant {
        smoltcp::time::Instant::from_micros(self.started.elapsed().as_micros() as i64)
    }

    pub fn connect(&mut self, dst: SocketAddrV4) -> SocketHandle {
        self.connect_with(dst, 64 * 1024)
    }

    pub fn connect_with(&mut self, dst: SocketAddrV4, rx_buffer: usize) -> SocketHandle {
        let mut socket = tcp::Socket::new(
            tcp::SocketBuffer::new(vec![0; rx_buffer]),
            tcp::SocketBuffer::new(vec![0; 64 * 1024]),
        );
        socket.set_nagle_enabled(false);
        let port = self.next_port;
        self.next_port += 1;
        socket
            .connect(self.iface.context(), dst, port)
            .expect("guest connect");
        self.sockets.add(socket)
    }

    pub fn tcp(&mut self, handle: SocketHandle) -> &mut tcp::Socket<'static> {
        self.sockets.get_mut(handle)
    }

    pub fn state(&self, handle: SocketHandle) -> tcp::State {
        self.sockets.get::<tcp::Socket>(handle).state()
    }

    pub fn local_port(&self, handle: SocketHandle) -> Option<u16> {
        self.sockets
            .get::<tcp::Socket>(handle)
            .local_endpoint()
            .map(|endpoint| endpoint.port)
    }

    pub async fn send_raw(&mut self, frame: Frame) {
        self.sent.push(frame.clone());
        self.link
            .sink
            .send(frame)
            .await
            .expect("gateway accepts frames");
    }

    /// One round: let smoltcp work, send its frames, then take what arrives within `wait`.
    pub async fn pump(&mut self, wait: Duration) -> bool {
        let now = self.now();
        self.iface.poll(now, &mut self.device, &mut self.sockets);
        for frame in std::mem::take(&mut self.device.tx) {
            self.send_raw(frame).await;
        }
        let wait = self
            .iface
            .poll_delay(self.now(), &self.sockets)
            .map_or(wait, |delay| {
                Duration::from_micros(delay.total_micros()).min(wait)
            });
        let first = match timeout(wait, self.link.source.recv()).await {
            Ok(Ok(frame)) => frame,
            Ok(Err(_)) => return false,
            Err(_) => return true,
        };
        self.accept(first);
        while let Ok(Ok(frame)) = timeout(Duration::ZERO, self.link.source.recv()).await {
            self.accept(frame);
        }
        true
    }

    fn accept(&mut self, frame: Frame) {
        self.received.push(frame.clone());
        self.device.rx.push_back(frame);
    }

    /// Runs the guest until `done` holds or `limit` passes; returns whether it held.
    pub async fn run_until(
        &mut self,
        limit: Duration,
        mut done: impl FnMut(&mut Self) -> bool,
    ) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if done(self) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let wait = (deadline - now).min(Duration::from_millis(20));
            if !self.pump(wait).await {
                return done(self);
            }
        }
    }

    /// Keeps the guest alive for a while without waiting on anything in particular.
    pub async fn idle(&mut self, duration: Duration) {
        self.run_until(duration, |_| false).await;
    }

    pub async fn wait_state(&mut self, handle: SocketHandle, state: tcp::State) -> bool {
        self.run_until(Duration::from_secs(5), |guest| guest.state(handle) == state)
            .await
    }

    pub async fn write_all(&mut self, handle: SocketHandle, data: &[u8]) {
        let mut sent = 0;
        let ok = self
            .run_until(Duration::from_secs(10), |guest| {
                let socket = guest.tcp(handle);
                if socket.can_send() {
                    sent += socket.send_slice(&data[sent..]).expect("socket open");
                }
                sent == data.len()
            })
            .await;
        assert!(ok, "guest could not send {} bytes", data.len());
    }

    pub async fn read_exact(&mut self, handle: SocketHandle, len: usize) -> Vec<u8> {
        let mut data = Vec::with_capacity(len);
        let ok = self
            .run_until(Duration::from_secs(10), |guest| {
                let socket = guest.tcp(handle);
                if socket.can_recv() {
                    let mut chunk = vec![0; len - data.len()];
                    let read = socket.recv_slice(&mut chunk).expect("socket open");
                    data.extend_from_slice(&chunk[..read]);
                }
                data.len() == len
            })
            .await;
        assert!(ok, "guest received {} of {len} bytes", data.len());
        data
    }

    /// Opens a connection and waits until it is established.
    pub async fn open(&mut self, dst: SocketAddrV4) -> SocketHandle {
        let handle = self.connect(dst);
        assert!(
            self.wait_state(handle, tcp::State::Established).await,
            "connection to {dst} was not established"
        );
        handle
    }

    pub async fn echo_round_trip(&mut self, handle: SocketHandle, payload: &[u8]) {
        self.write_all(handle, payload).await;
        assert_eq!(self.read_exact(handle, payload.len()).await, payload);
    }
}

#[derive(Default)]
struct QueueDevice {
    rx: VecDeque<Frame>,
    tx: Vec<Frame>,
}

impl phy::Device for QueueDevice {
    type RxToken<'a> = RxToken;
    type TxToken<'a> = TxToken<'a>;

    fn receive(
        &mut self,
        _timestamp: smoltcp::time::Instant,
    ) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        let frame = self.rx.pop_front()?;
        Some((RxToken(frame), TxToken(&mut self.tx)))
    }

    fn transmit(&mut self, _timestamp: smoltcp::time::Instant) -> Option<Self::TxToken<'_>> {
        Some(TxToken(&mut self.tx))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut capabilities = DeviceCapabilities::default();
        capabilities.medium = Medium::Ethernet;
        capabilities.max_transmission_unit = 1514;
        capabilities
    }
}

struct RxToken(Frame);

impl phy::RxToken for RxToken {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}

struct TxToken<'a>(&'a mut Vec<Frame>);

impl phy::TxToken for TxToken<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut buffer = BytesMut::zeroed(len);
        let result = f(&mut buffer);
        self.0.push(buffer.freeze());
        result
    }
}
