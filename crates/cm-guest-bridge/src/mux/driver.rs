use super::{
    Handshake, HostHelloOrder, Incoming, Open, Role, Service, Stream, VERSION,
    stream::{self, Channel, Local},
    wire::{self, Frame},
};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::Ordering;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot, watch};
struct Pending {
    reply: oneshot::Sender<io::Result<Stream>>,
    stream: Stream,
}
struct Tasks(Vec<tokio::task::JoinHandle<()>>);
impl Drop for Tasks {
    fn drop(&mut self) {
        for task in &self.0 {
            task.abort();
        }
    }
}

pub(super) async fn run(
    io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    handshake: Handshake,
    mut commands: mpsc::Receiver<Open>,
    incoming: mpsc::Sender<Incoming>,
    ready: watch::Sender<bool>,
    closed: watch::Sender<Option<String>>,
) {
    let result = drive(io, handshake, &mut commands, incoming, ready).await;
    let _ = closed.send(Some(
        result
            .err()
            .map_or_else(|| "management closed".into(), |error| error.to_string()),
    ));
}
async fn drive(
    io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    handshake: Handshake,
    commands: &mut mpsc::Receiver<Open>,
    incoming: mpsc::Sender<Incoming>,
    ready: watch::Sender<bool>,
) -> io::Result<()> {
    let role = handshake.role;
    let (mut read, mut write) = tokio::io::split(io);
    let (frames, mut outgoing) = mpsc::channel::<Frame>(64);
    let (input, mut received) = mpsc::channel(64);
    let (events, mut local) = mpsc::channel(128);
    let writer = tokio::spawn(async move {
        let mut carry = None;
        loop {
            let first = match carry.take() {
                Some(frame) => frame,
                None => match outgoing.recv().await {
                    Some(frame) => frame,
                    None => break,
                },
            };
            if wire::write_batch(&mut write, first, &mut carry, || outgoing.try_recv().ok())
                .await
                .is_err()
            {
                break;
            }
        }
    });
    let reader = tokio::spawn(async move {
        loop {
            let frame = wire::read(&mut read).await;
            let failed = frame.is_err();
            if input.send(frame).await.is_err() || failed {
                break;
            }
        }
    });
    let _tasks = Tasks(vec![reader, writer]);
    let after_peer =
        role == Role::Host && matches!(handshake.host_order, HostHelloOrder::AfterPeer);
    if !after_peer {
        send_hello(&frames, &handshake).await?;
    }
    let hello = received
        .recv()
        .await
        .ok_or_else(|| wire::protocol("missing management hello"))??;
    if hello.kind != wire::HELLO
        || hello.id != 0
        || hello.data.len() < 6
        || hello.data[..4] != VERSION.to_be_bytes()
        || hello.data[4] != if role == Role::Host { 2 } else { 1 }
        || hello.data[5..] != *handshake.identity.as_bytes()
    {
        return Err(wire::protocol(
            "management peer identity or version mismatch",
        ));
    }
    if after_peer {
        send_hello(&frames, &handshake).await?;
    }
    let _ = ready.send(true);
    let mut channels = HashMap::<u32, Channel>::new();
    let mut pending = HashMap::<u32, Pending>::new();
    let mut next = 1u32;
    loop {
        tokio::select! {
                            request=commands.recv()=>{
                                let Some(request)=request else {return Ok(());};
                                if role!=Role::Host || channels.len()>=wire::CHANNELS || next>u32::MAX-2 { let _=request.reply.send(Err(wire::protocol("management channel limit")));continue; }
                                let id=next;next+=2;let(stream,channel)=stream::channel(id,frames.clone(),events.clone());channels.insert(id,channel);pending.insert(id,Pending {reply:request.reply,stream});
                                send(&frames,Frame{kind:wire::OPEN,id,data:vec![request.service.byte()]}).await?;
                            },
                            event=local.recv()=>match event {
                                Some(Local::Close(id))=>{if channels.remove(&id).is_some(){pending.remove(&id);send(&frames,Frame::empty(wire::CLOSE,id)).await?;}},
                                Some(Local::Eof(id))=>{if let Some(channel)=channels.get_mut(&id){channel.local_eof=true;send(&frames,Frame::empty(wire::EOF,id)).await?;
                if channel.incoming_done{channels.remove(&id);}}},
                                Some(Local::Drained(id))=>{if let Some(channel)=channels.get_mut(&id){channel.incoming_done=true;
                if channel.local_eof{channels.remove(&id);}}},
                                None=>return Ok(()),
                            },
                            frame=received.recv()=>{
                                let frame=frame.ok_or_else(||wire::protocol("management reader closed"))??;
                                match frame.kind {
                                    wire::OPEN=>{
                                        if role!=Role::Guest || frame.id%2!=1 || frame.data.len()!=1 || channels.contains_key(&frame.id) || channels.len()>=wire::CHANNELS {return Err(wire::protocol("invalid management open"));}
                                        let service=Service::parse(frame.data[0])?;let(stream,channel)=stream::channel(frame.id,frames.clone(),events.clone());channels.insert(frame.id,channel);
                                        if incoming.try_send(Incoming{service,stream}).is_err(){channels.remove(&frame.id);send(&frames,Frame::empty(wire::CLOSE,frame.id)).await?;}else{send(&frames,Frame::empty(wire::ACCEPT,frame.id)).await?;}
                                    },
                                    wire::ACCEPT=>{if !frame.data.is_empty(){return Err(wire::protocol("invalid management accept"));}let pending=pending.remove(&frame.id).ok_or_else(||wire::protocol("unexpected management accept"))?;let _=pending.reply.send(Ok(pending.stream));},
                                    wire::CLOSE=>{if !frame.data.is_empty(){return Err(wire::protocol("invalid management close"));}channels.remove(&frame.id);pending.remove(&frame.id);},
                                    wire::DATA=>{
                                        let Some(channel)=channels.get_mut(&frame.id) else {continue;};
                                        if frame.data.is_empty()||channel.remote_eof||channel.receive_credit.try_update(Ordering::SeqCst,Ordering::SeqCst,|credit|credit.checked_sub(frame.data.len())).is_err(){return Err(wire::protocol("management receive window exceeded"));}
                                        if channel.input.as_ref().is_none_or(|input|input.try_send(frame.data).is_err()){channels.remove(&frame.id);send(&frames,Frame::empty(wire::CLOSE,frame.id)).await?;}
                                    },
                                    wire::CREDIT=>{
                                        let Some(channel)=channels.get_mut(&frame.id) else {continue;};
                                        let count=u32::from_be_bytes(frame.data.try_into().map_err(|_|wire::protocol("invalid management credit"))?) as usize;
                                        if count==0 || count>wire::WINDOW || channel.credit.available_permits()+count>wire::WINDOW{return Err(wire::protocol("management send window exceeded"));}channel.credit.add_permits(count);
                                    },
                                    wire::EOF=>{if !frame.data.is_empty(){return Err(wire::protocol("invalid management EOF"));}
        if let Some(channel)=channels.get_mut(&frame.id){channel.remote_eof=true;channel.input.take();}},
                                    _=>return Err(wire::protocol("unexpected management frame")),
                                }
                            },
                        }
    }
}
async fn send_hello(frames: &mpsc::Sender<Frame>, handshake: &Handshake) -> io::Result<()> {
    let mut data = VERSION.to_be_bytes().to_vec();
    data.push(if handshake.role == Role::Host { 1 } else { 2 });
    data.extend_from_slice(handshake.identity.as_bytes());
    send(
        frames,
        Frame {
            kind: wire::HELLO,
            id: 0,
            data,
        },
    )
    .await
}
async fn send(frames: &mpsc::Sender<Frame>, frame: Frame) -> io::Result<()> {
    frames
        .send(frame)
        .await
        .map_err(|_| wire::protocol("management writer closed"))
}
