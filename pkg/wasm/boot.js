// The only JavaScript of the web app: it loads the WebAssembly the engine serves and lends it the
// browser. Everything here moves values across that border. What the app does is in Blood.
const decoder = new TextDecoder();
const encoder = new TextEncoder();
/** The values Blood has handles to. The first five never change. */
const held = [undefined, null, false, true, globalThis];
const free = [];
/** Handles that end with the callback that made them. */
let passing = [];
/** The names of members Blood has asked for, by a hash of their bytes. */
const names = new Map();
let app;
/** Where Blood keeps the app between callbacks. */
let state;
let thrown;
let copy = new Uint8Array();
/** Blood's memory. A view of it ends when the memory grows. */
let memory = new Uint8Array();
let words = new Uint32Array();
let running = false;

function look() {
  if (memory.length) return;
  memory = new Uint8Array(app.memory.buffer);
  words = new Uint32Array(app.memory.buffer);
}

function bytes(at, length) {
  look();
  return memory.subarray(at >>> 0, (at >>> 0) + (length >>> 0));
}

const text = (at, length) => decoder.decode(bytes(at, length));

/** The name of a member. Each is decoded once. */
function name(at, length) {
  look();
  at >>>= 0;
  let hash = length;
  for (let i = 0; i < length; i++) hash = (Math.imul(hash, 31) + memory[at + i]) | 0;
  const known = names.get(hash);
  let i = known?.length === length ? 0 : -1;
  while (i >= 0 && i < length) i = known.charCodeAt(i) === memory[at + i] ? i + 1 : -1;
  if (i === length) return known;
  const made = text(at, length);
  names.set(hash, made);
  return made;
}

function list(at, length) {
  look();
  const all = [];
  for (let i = at >>> 2, end = i + length; i < end; i++) all.push(held[words[i]]);
  return all;
}

function hold(value) {
  if (value == null || value === false || value === true) return value === undefined ? 0 : value === null ? 1 : value ? 3 : 2;
  const handle = free.pop() ?? held.length;
  held[handle] = value;
  passing.push(handle);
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
function run(id, value) {
  if (running) return void queueMicrotask(() => run(id, value));
  enter(() => app.web_call(state, id, hold(value)));
}

function enter(blood) {
  running = true;
  try {
    return blood();
  } finally {
    running = false;
    for (const handle of passing) drop(handle);
    passing = [];
  }
}

const js = {
  js_text: (at, length) => hold(text(at, length)),
  js_bytes: (at, length) => hold(bytes(at, length).slice()),
  js_number: hold,
  js_callback: (id) => hold((value) => run(id, value)),
  js_get: (of, at, length) => attempt(() => held[of >>> 0]?.[name(at, length)]),
  js_set: (of, at, length, value) => void (held[of >>> 0][name(at, length)] = held[value >>> 0]),
  js_get_number: (of, at, length) => Number(held[of >>> 0]?.[name(at, length)]),
  js_set_text: (of, at, length, value, size) => void (held[of >>> 0][name(at, length)] = text(value, size)),
  js_set_number: (of, at, length, value, unit, size) => void (held[of >>> 0][name(at, length)] = value + name(unit, size)),
  js_set_attribute: (of, at, length, value, size) => held[of >>> 0].setAttribute(name(at, length), text(value, size)),
  js_call: (of, at, length, args, count) => attempt(() => held[of >>> 0][name(at, length)](...list(args, count))),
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
  js_measures(of, each, at, length, keysAt, keysLength, into, count) {
    const [method, keys] = [name(at, length), name(keysAt, keysLength).split(" ")];
    const out = new Float64Array(app.memory.buffer, into >>> 0, count >>> 0);
    let i = 0;
    for (const item of each ? held[of >>> 0] : [held[of >>> 0]]) {
      const answer = item[method]();
      for (const key of keys) out[i++] = answer[key];
    }
  },
  js_ranges(of, into, count) {
    const ranges = held[of >>> 0];
    const n = Math.min(ranges?.length ?? 0, count >>> 1);
    const out = new Float64Array(app.memory.buffer, into >>> 0, count >>> 0);
    for (let i = 0; i < n; i++) [out[2 * i], out[2 * i + 1]] = [ranges.start(i), ranges.end(i)];
    return n;
  },
  // One that is kept already gets a handle of its own, so each `keep` has its `release`.
  js_keep(of) {
    const handle = passing.includes(of >>> 0) ? of >>> 0 : hold(held[of >>> 0]);
    const i = passing.lastIndexOf(handle);
    if (i >= 0) passing.splice(i, 1);
    return handle;
  },
  js_release: (of) => void (of >>> 0 > 4 && drop(of >>> 0)),
};

// Never start the player with the previous account's in-memory state.
const changes = new BroadcastChannel("drewh-account");
function leave() {
  document.documentElement.hidden = true;
  location.replace("/");
}
changes.onmessage = leave;
addEventListener("pageshow", event => { if (event.persisted) leave(); });
addEventListener("pagehide", () => { document.documentElement.hidden = true; });
const identity = await fetch("/api/auth/me", {cache: "no-store"});
if (!identity.ok) {
  location.replace("/login");
  throw Error("Account unavailable");
}
const user = await identity.json();
globalThis.drewhOwner = user.id;
globalThis.drewhRole = user.role;
async function checkAccount() {
  const response = await fetch("/api/auth/me", {cache: "no-store"});
  if (response.status === 401) return leave();
  if (response.ok && (await response.json()).id !== user.id) leave();
}
addEventListener("focus", checkAccount);
setInterval(checkAccount, 30000);
const { instance } = await WebAssembly.instantiateStreaming(fetch(new URL("app.wasm", import.meta.url)), { env: js });
app = instance.exports;
app.__wasm_call_ctors?.();
state = enter(() => app.web_start());
