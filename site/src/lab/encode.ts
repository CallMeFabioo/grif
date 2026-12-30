import { open, type Recording } from "./wasm";

// The browser shares the compiled module. The encoder gets its own memory and
// the worker exits after one recording, including on traps or allocation failure.
self.onmessage = ({ data }: MessageEvent<Recording>) => {
  try {
    const { module, frames, width, height } = data;
    const { lab, alloc } = open(module);
    const capacity = 8 * 1024 * 1024;
    const src = alloc(frames.byteLength);
    const dst = alloc(capacity);
    new Uint32Array(lab.memory.buffer, src, frames.length).set(frames);
    const bytes = lab.gif(src, frames.length, width, height, dst, capacity);
    if (!bytes || bytes > capacity) throw new Error("GIF encoding failed");
    self.postMessage(
      new Blob([new Uint8Array(lab.memory.buffer, dst, bytes)], { type: "image/gif" }),
    );
  } catch {
    self.postMessage(null);
  }
};
