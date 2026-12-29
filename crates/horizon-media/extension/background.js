const HOST = "com.perforizon.captions";
const WAIT = 10000;

let host = null;
let idle = 0;
let retryAt = 0;



function connect() {
  const port = chrome.runtime.connectNative(HOST);
  port.onDisconnect.addListener(() => {
    void chrome.runtime.lastError;
    if (host === port) host = null;
    retryAt = Date.now() + WAIT;
  });
  return port;
}



function close() {
  host?.disconnect();
  host = null;
}



chrome.runtime.onMessage.addListener((message) => {
  const text = message?.text;
  if (typeof text !== "string" || Date.now() < retryAt) return;
  host ??= connect();
  host.postMessage({ text });
  clearTimeout(idle);
  idle = setTimeout(close, WAIT);
});
