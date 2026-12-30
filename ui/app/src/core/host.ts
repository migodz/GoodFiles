import type { Transport } from "./bridge";

interface SharedBufferEvent extends Event {
  getBuffer(): ArrayBuffer;
}

interface WebView extends EventTarget {
  postMessage(message: unknown): void;
  releaseBuffer(buffer: ArrayBuffer): void;
}

const webview = (globalThis as { chrome?: { webview?: WebView } }).chrome?.webview;

export const inHost = webview !== undefined;

export const hostTransport: Transport = {
  send(message) {
    webview?.postMessage(message);
  },
  start(receive) {
    webview?.addEventListener("message", (event) => receive.message((event as MessageEvent).data));
    webview?.addEventListener("sharedbufferreceived", (event) => {
      const shared = (event as SharedBufferEvent).getBuffer();
      // Copied, so that the host can reuse the shared memory at once.
      const bytes = shared.slice(0);
      webview.releaseBuffer(shared);
      receive.frame(bytes);
    });
  },
};
