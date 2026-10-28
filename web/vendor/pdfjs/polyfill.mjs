// Built-ins that PDF.js 6 uses but slightly older browsers lack. Loaded
// before PDF.js in the page and in its worker. Not part of PDF.js.

for (const C of [Map, WeakMap]) {
  if (!C.prototype.getOrInsertComputed) {
    Object.defineProperty(C.prototype, "getOrInsertComputed", {
      configurable: true,
      writable: true,
      value(key, make) {
        if (!this.has(key)) this.set(key, make(key));
        return this.get(key);
      },
    });
  }
  if (!C.prototype.getOrInsert) {
    Object.defineProperty(C.prototype, "getOrInsert", {
      configurable: true,
      writable: true,
      value(key, value) {
        if (!this.has(key)) this.set(key, value);
        return this.get(key);
      },
    });
  }
}

if (!Promise.withResolvers) {
  Promise.withResolvers = function () {
    let resolve, reject;
    const promise = new Promise((a, b) => {
      resolve = a;
      reject = b;
    });
    return { promise, resolve, reject };
  };
}

if (!Math.sumPrecise) {
  Math.sumPrecise = function (items) {
    let sum = 0;
    for (const x of items) sum += x;
    return sum;
  };
}

if (!Uint8Array.fromBase64) {
  Uint8Array.fromBase64 = function (s) {
    const bin = atob(s);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  };
}
