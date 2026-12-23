// The only JavaScript of the web app: it loads the WebAssembly the engine serves and lends it the
// browser. Everything here moves values across that border. What the app does is in Blood.
const decoder = new TextDecoder();
const encoder = new TextEncoder();
/** The values Blood has handles to. The first five never change. */
const held = [undefined, null, false, true, globalThis];
const free = [];
/** Handles that end with the callback that made them. */
const passing = new Set();
let app;
/** Where Blood keeps the app between callbacks. */
let state;
let thrown;
let copy = new Uint8Array();
let running = false;

const bytes = (at, length) => new Uint8Array(app.memory.buffer, at >>> 0, length >>> 0);
const text = (at, length) => decoder.decode(bytes(at, length));
const list = (at, length) => Array.from(new Uint32Array(app.memory.buffer, at >>> 0, length >>> 0), (h) => held[h]);

function hold(value) {
  if (value == null || value === false || value === true) return value === undefined ? 0 : value === null ? 1 : value ? 3 : 2;
  const handle = free.pop() ?? held.length;
  held[handle] = value;
  passing.add(handle);
  return handle;
}

function drop(handle) {
  held[handle] = undefined;
  free.push(handle);
}

function attempt(make) {
  try {
    return hold(make());
  } catch (error) {
    thrown = error;
    return -1;
  }
}

/** Runs a Blood callback. One that the browser starts inside another waits for it to end. */
function run(id, args) {
  if (running) return void queueMicrotask(() => run(id, args));
  return enter(() => held[app.web_call(state, id, hold(args)) >>> 0]);
}

function enter(blood) {
  running = true;
  try {
    return blood();
  } finally {
    running = false;
    passing.forEach(drop);
    passing.clear();
  }
}

const js = {
  js_text: (at, length) => hold(text(at, length)),
  js_bytes: (at, length) => hold(bytes(at, length).slice()),
  js_number: hold,
  js_callback: (id) => hold((...args) => run(id, args)),
  js_get: (of, at, length) => attempt(() => held[of >>> 0]?.[text(at, length)]),
  js_set: (of, at, length, value) => void (held[of >>> 0][text(at, length)] = held[value >>> 0]),
  js_call: (of, at, length, args, count) => attempt(() => held[of >>> 0][text(at, length)](...list(args, count))),
  js_make: (of, args, count) => attempt(() => new held[of >>> 0](...list(args, count))),
  js_thrown: () => hold(thrown),
  js_to_number: (of) => Number(held[of >>> 0]),
  js_same: (a, b) => Number(held[a >>> 0] === held[b >>> 0]),
  js_truthy: (of) => Number(Boolean(held[of >>> 0])),
  js_measure(of) {
    const value = held[of >>> 0];
    if (value instanceof ArrayBuffer) copy = new Uint8Array(value);
    else if (ArrayBuffer.isView(value)) copy = new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    else copy = encoder.encode(String(value));
    return copy.length;
  },
  js_read: (at, length) => bytes(at, length).set(copy),
  // One that is kept already gets a handle of its own, so each `keep` has its `release`.
  js_keep(of) {
    const handle = passing.has(of >>> 0) ? of >>> 0 : hold(held[of >>> 0]);
    passing.delete(handle);
    return handle;
  },
  js_release: (of) => void (of >>> 0 > 4 && drop(of >>> 0)),
};

const { instance } = await WebAssembly.instantiateStreaming(fetch(new URL("app.wasm", import.meta.url)), { env: js });
app = instance.exports;
app.__wasm_call_ctors?.();
state = enter(() => app.web_start());
