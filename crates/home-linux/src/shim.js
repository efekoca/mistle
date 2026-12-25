// The page speaks to a WebView2 host; this gives it one.
(() => {
  const host = new EventTarget();
  const waiting = [];
  let say = (text) => waiting.push(text);
  host.postMessage = (message) => say(JSON.stringify(message));
  window.chrome = window.chrome || {};
  Object.defineProperty(window.chrome, "webview", { value: host });
  new QWebChannel(qt.webChannelTransport, ({ objects }) => {
    say = (text) => objects.bridge.say(text);
    waiting.splice(0).forEach(say);
  });
})();
