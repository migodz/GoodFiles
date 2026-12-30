// The only way to reach the host. Features call `call` and `on`, never the WebView2 API.
import type { Commands, Empty, ErrorInfo, Events, Frame } from "@goodfiles/contracts";
import { decodeFrame } from "@goodfiles/contracts";

export class HostError extends Error {
  readonly info: ErrorInfo;

  constructor(info: ErrorInfo) {
    super(info.code);
    this.name = "HostError";
    this.info = info;
  }
}

/** Moves messages in both directions. */
export interface Transport {
  send(message: { id: number; method: string; params: unknown }): void;
  start(receive: { message(data: unknown): void; frame(bytes: ArrayBuffer): void }): void;
}

type Handler = (data: unknown) => void;

const waiting = new Map<number, { resolve: Handler; reject: (error: Error) => void }>();
const listeners = new Map<string, Set<Handler>>();
const frameListeners = new Set<(frame: Frame) => void>();
let transport: Transport | null = null;
let lastId = 0;

export function connect(to: Transport): void {
  transport = to;
  to.start({ message: receive, frame: receiveFrame });
}

/** Rejects with `HostError`. */
export function call<C extends keyof Commands>(
  method: C,
  ...[params]: Empty extends Commands[C]["params"]
    ? [params?: Commands[C]["params"]]
    : [params: Commands[C]["params"]]
): Promise<Commands[C]["result"]> {
  return new Promise((resolve, reject) => {
    if (!transport) {
      reject(new HostError({ code: "unavailable" }));
      return;
    }
    const id = ++lastId;
    waiting.set(id, { resolve: resolve as Handler, reject });
    transport.send({ id, method, params: params ?? {} });
  });
}

/** Returns a function that stops listening. */
export function on<E extends keyof Events>(event: E, handler: (data: Events[E]) => void) {
  let set = listeners.get(event);
  if (!set) {
    set = new Set();
    listeners.set(event, set);
  }
  const stored = set;
  stored.add(handler as Handler);
  return () => {
    stored.delete(handler as Handler);
  };
}

export function onFrame(handler: (frame: Frame) => void) {
  frameListeners.add(handler);
  return () => {
    frameListeners.delete(handler);
  };
}

function receive(data: unknown): void {
  const message = data as {
    id?: number;
    result?: unknown;
    error?: ErrorInfo;
    event?: string;
    data?: unknown;
  };
  if (message.event !== undefined) {
    for (const handler of listeners.get(message.event) ?? []) handler(message.data);
    return;
  }
  const request = message.id === undefined ? undefined : waiting.get(message.id);
  if (!request || message.id === undefined) return;
  waiting.delete(message.id);
  if (message.error) request.reject(new HostError(message.error));
  else request.resolve(message.result);
}

function receiveFrame(bytes: ArrayBuffer): void {
  const frame = decodeFrame(bytes);
  for (const handler of frameListeners) handler(frame);
}
