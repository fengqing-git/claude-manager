// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

(async () => {
  const sample = __CM_SAMPLE_SOURCE__;

  const main = await sample();
  const iframe = document.createElement("iframe");
  iframe.src = "about:blank";
  document.body.append(iframe);
  const frameSample = iframe.contentWindow.eval("(" + sample.toString() + ")()");
  const frame = await frameSample;
  iframe.remove();
  const workerSource = "(" + sample.toString() + ")().then(value => postMessage({value}), " +
    "() => postMessage({error: true}));";
  const workerUrl = URL.createObjectURL(new Blob([workerSource], {type: "text/javascript"}));
  let worker;
  try {
    worker = await new Promise((resolve, reject) => {
      const task = new Worker(workerUrl);
      const timeout = setTimeout(() => {
        task.terminate();
        reject(new Error("Worker timeout"));
      }, 10000);
      task.onmessage = event => {
        clearTimeout(timeout);
        task.terminate();
        if (event.data.error) reject(new Error("Worker probe failed"));
        else resolve(event.data.value);
      };
      task.onerror = () => {
        clearTimeout(timeout);
        task.terminate();
        reject(new Error("Worker execution failed"));
      };
    });
  } finally {
    URL.revokeObjectURL(workerUrl);
  }
  const sharedUrl = URL.createObjectURL(new Blob([
    "const sample = " + sample.toString() + "; onconnect = event => {" +
    "const port = event.ports[0]; sample().then(value => port.postMessage({value}), " +
    "() => port.postMessage({error:true})); };"
  ], {type: "text/javascript"}));
  let shared;
  try {
    shared = await new Promise((resolve, reject) => {
      const task = new SharedWorker(sharedUrl);
      const timer = setTimeout(() => {
        task.port.close(); reject(new Error("SharedWorker timeout"));
      }, 10000);
      task.port.onmessage = event => {
        clearTimeout(timer);
        task.port.close();
        if (event.data.error) reject(new Error("SharedWorker probe failed"));
        else resolve(event.data.value);
      };
      task.onerror = () => {
        clearTimeout(timer); task.port.close();
        reject(new Error("SharedWorker execution failed"));
      };
      task.port.start();
    });
  } finally {
    URL.revokeObjectURL(sharedUrl);
  }

  await navigator.serviceWorker.register("/gate/service-worker.js", {scope: "/gate/"});
  const registration = await navigator.serviceWorker.ready;
  const service = await new Promise((resolve, reject) => {
    const channel = new MessageChannel();
    const timer = setTimeout(() => {
      channel.port1.close(); reject(new Error("ServiceWorker timeout"));
    }, 10000);
    channel.port1.onmessage = event => {
      clearTimeout(timer);
      channel.port1.close();
      if (event.data.error) reject(new Error("ServiceWorker probe failed"));
      else resolve(event.data.value);
    };
    registration.active.postMessage({op: "sample"}, [channel.port2]);
  });
  return {main, frame, worker, shared, service};
})()
