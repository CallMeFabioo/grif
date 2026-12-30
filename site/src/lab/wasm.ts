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
