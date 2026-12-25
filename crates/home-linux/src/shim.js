// The page speaks to a WebView2 host; this gives it one.
(() => {
  const host = new EventTarget();
  const waiting = [];
  let say = (text) => waiting.push(text);
  const send = (message) => say(JSON.stringify(message));
  const clip = clipEncoder(host, send, (data) =>
    host.dispatchEvent(new MessageEvent("message", { data }))
  );
  host.postMessage = (message) => clip(message) || send(message);
  window.chrome = window.chrome || {};
  Object.defineProperty(window.chrome, "webview", { value: host });
  new QWebChannel(qt.webChannelTransport, ({ objects }) => {
    say = (text) => objects.bridge.say(text);
    waiting.splice(0).forEach(say);
  });
})();
