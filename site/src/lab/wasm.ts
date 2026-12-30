/** The Blood slice ABI passes a byte address and an element count for each slice. */
interface Lab {
  memory: WebAssembly.Memory;
  __wasm_call_ctors(): void;
  blood_alloc(bytes: number, align: number): number;
  journey(
    dst: number,
    count: number,
    width: number,
    scene: number,
    clock: number,
    shift: number,
    age: number,
    theme: number,
    previous: number,
    previousLength: number,
    transition: number,
  ): void;
  glitter(dst: number, count: number, theme: number, samples: number, size: number): void;
  paint(
    dst: number,
    count: number,
    width: number,
    height: number,
    clock: number,
    theme: number,
    x: number,
    y: number,
    age: number,
    rect: number,
    size: number,
    previous: number,
    previousSize: number,
    transition: number,
    trail: number,
    trailSize: number,
  ): void;
  crop(
    dst: number,
    count: number,
    width: number,
    rect: number,
    size: number,
    frames: number,
    length: number,
    index: number,
  ): void;
  gif(
    frames: number,
    length: number,
    width: number,
    height: number,
    out: number,
    capacity: number,
  ): number;
}

export function open(module: WebAssembly.Module) {
  const lab = new WebAssembly.Instance(module).exports as unknown as Lab;
  lab.__wasm_call_ctors();
  function alloc(bytes: number) {
    const ptr = lab.blood_alloc(bytes, 16);
    if (!ptr) throw new Error("Insufficient Wasm memory");
    return ptr;
  }
  return { lab, alloc };
}

export interface Recording {
  module: WebAssembly.Module;
  frames: Uint32Array;
  width: number;
  height: number;
}
