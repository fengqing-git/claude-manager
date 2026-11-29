// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

async function sample() {
  const canvas = typeof document === "object"
    ? document.createElement("canvas") : new OffscreenCanvas(128, 64);
  canvas.width = 128;
  canvas.height = 64;
  const context = canvas.getContext("2d");
  if (!context) throw new Error("Canvas unavailable");
  context.fillStyle = "#ccddee";
  context.fillRect(0, 0, 128, 64);
  context.fillStyle = "#de3487";
  context.fillRect(17, 31, 71, 19);
  const pixels = Array.from(context.getImageData(0, 0, 128, 64).data);
  const repeated = Array.from(context.getImageData(0, 0, 128, 64).data);
  const crop = Array.from(context.getImageData(8, 32, 32, 16).data);
  const textCanvas = typeof document === "object"
    ? document.createElement("canvas") : new OffscreenCanvas(128, 64);
  textCanvas.width = 128;
  textCanvas.height = 64;
  const textContext = textCanvas.getContext("2d");
  textContext.drawImage(canvas, 0, 0);
  textContext.fillStyle = "#123456";
  textContext.font = "15px sans-serif";
  textContext.fillText("Account browser 012345", 3, 22);
  const textPixels = Array.from(textContext.getImageData(0, 0, 128, 64).data);
  let blob;
  if (typeof canvas.convertToBlob === "function") {
    blob = await canvas.convertToBlob({type: "image/png"});
  } else {
    blob = await new Promise(resolve => canvas.toBlob(resolve, "image/png"));
  }
  if (!blob) throw new Error("Canvas encoding failed");
  const encoded = Array.from(new Uint8Array(await blob.arrayBuffer()));
  let decoded;
  const bitmap = await createImageBitmap(blob);
  const copy = typeof document === "object"
    ? document.createElement("canvas") : new OffscreenCanvas(128, 64);
  copy.width = 128;
  copy.height = 64;
  const target = copy.getContext("2d");
  target.drawImage(bitmap, 0, 0);
  decoded = Array.from(target.getImageData(0, 0, 128, 64).data);
  bitmap.close();
  let audio = null;
  if (typeof OfflineAudioContext === "function") {
    const offline = new OfflineAudioContext(1, 2048, 44100);
    const oscillator = offline.createOscillator();
    oscillator.type = "triangle";
    oscillator.frequency.value = 997;
    oscillator.connect(offline.destination);
    oscillator.start();
    const rendered = await offline.startRendering();
    const channel = rendered.getChannelData(0);
    audio = Array.from(new Uint32Array(channel.buffer, channel.byteOffset, channel.length));
  }
  return {pixels, repeated, crop, encoded, decoded, textPixels, audio};
}
