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
  // Qt before 6.6 lets no page fetch from a scheme of its own, but answers this.
  const { fetch } = window;
  window.fetch = (what, ...more) => {
    if (!String(what).startsWith("mistle:")) return fetch(what, ...more);
    return new Promise((done, fail) => {
      const request = new XMLHttpRequest();
      request.open("GET", what);
      request.responseType = "arraybuffer";
      request.onload = () => done(new Response(request.response));
      request.onerror = () => fail(new TypeError("Failed to fetch"));
      request.send();
    });
  };
  new QWebChannel(qt.webChannelTransport, ({ objects }) => {
    say = (text) => objects.bridge.say(text);
    waiting.splice(0).forEach(say);
  });
})();
