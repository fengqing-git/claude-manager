(async (configuration) => {
  if (!isSecureContext || typeof RTCPeerConnection !== 'function') {
    throw new Error('A real secure browser context with WebRTC is required');
  }
  const peer = new RTCPeerConnection({
    iceServers: [configuration],
    iceTransportPolicy: 'relay',
    iceCandidatePoolSize: 0,
  });
  const codes = new Set();
  let timer;
  let finish;
  const completed = new Promise((resolve) => { finish = resolve; });
  peer.addEventListener('icecandidateerror', (event) => {
    if (Number.isInteger(event.errorCode) && codes.size < 16) codes.add(event.errorCode);
  });
  peer.addEventListener('icegatheringstatechange', () => {
    if (peer.iceGatheringState === 'complete') finish();
  });
  try {
    peer.createDataChannel('cm-loopback-canary');
    await peer.setLocalDescription(await peer.createOffer());
    if (peer.iceGatheringState !== 'complete') {
      await Promise.race([completed, new Promise((resolve) => { timer = setTimeout(resolve, 8000); })]);
    }
    return { secure_context: true, gathering_state: peer.iceGatheringState, error_codes: [...codes].sort() };
  } finally {
    clearTimeout(timer);
    peer.close();
  }
})(__CM_TURN_CONFIGURATION__)
