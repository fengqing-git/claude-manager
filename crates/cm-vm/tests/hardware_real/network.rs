use std::io;

use cm_vm::NicTransport;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const GATEWAY_MAC: [u8; 6] = [0x02, 0xca, 0xfe, 0, 0, 1];
const GATEWAY_IP: [u8; 4] = [10, 98, 0, 1];

pub async fn serve(transport: NicTransport) -> io::Result<()> {
    let NicTransport::Stream(mut stream) = transport else {
        return Err(io::Error::other("QEMU must use a framed Ethernet stream"));
    };
    loop {
        let length = stream.read_u32().await? as usize;
        if !(14..=65535).contains(&length) {
            return Err(io::Error::other("invalid Ethernet frame size"));
        }
        let mut frame = vec![0; length];
        stream.read_exact(&mut frame).await?;
        if let Some(reply) = reply(&frame) {
            stream.write_u32(reply.len() as u32).await?;
            stream.write_all(&reply).await?;
        }
    }
}

fn reply(frame: &[u8]) -> Option<Vec<u8>> {
    if frame.len() >= 42 && frame[12..14] == [0x08, 0x06] {
        if frame[20..22] != [0, 1] || frame[38..42] != GATEWAY_IP {
            return None;
        }
        let mut reply = frame[..42].to_vec();
        reply[..6].copy_from_slice(&frame[6..12]);
        reply[6..12].copy_from_slice(&GATEWAY_MAC);
        reply[20..22].copy_from_slice(&[0, 2]);
        reply[22..28].copy_from_slice(&GATEWAY_MAC);
        reply[28..32].copy_from_slice(&GATEWAY_IP);
        reply[32..38].copy_from_slice(&frame[22..28]);
        reply[38..42].copy_from_slice(&frame[28..32]);
        return Some(reply);
    }
    if frame.len() < 42 || frame[12..14] != [0x08, 0x00] || frame[23] != 1 {
        return None;
    }
    let header = usize::from(frame[14] & 0xf) * 4;
    let total = usize::from(u16::from_be_bytes([frame[16], frame[17]]));
    if header < 20
        || total < header + 8
        || frame.len() < 14 + total
        || frame[30..34] != GATEWAY_IP
        || frame[14 + header] != 8
    {
        return None;
    }
    let mut reply = frame[..14 + total].to_vec();
    reply[..6].copy_from_slice(&frame[6..12]);
    reply[6..12].copy_from_slice(&GATEWAY_MAC);
    reply[26..30].copy_from_slice(&GATEWAY_IP);
    reply[30..34].copy_from_slice(&frame[26..30]);
    reply[24..26].fill(0);
    let sum = checksum(&reply[14..14 + header]);
    reply[24..26].copy_from_slice(&sum.to_be_bytes());
    let icmp = &mut reply[14 + header..];
    icmp[0] = 0;
    icmp[2..4].fill(0);
    let sum = checksum(icmp);
    icmp[2..4].copy_from_slice(&sum.to_be_bytes());
    Some(reply)
}

fn checksum(bytes: &[u8]) -> u16 {
    let mut sum = 0u32;
    for pair in bytes.chunks(2) {
        sum += u32::from(u16::from_be_bytes([pair[0], *pair.get(1).unwrap_or(&0)]));
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}
